//! Линзы карты: битовая маска чанков в `R8Unorm`-текстуре, которую читает
//! шейдер ландшафта. Линза не меняет геометрию, материал и сцену, поэтому
//! её включение и обновление не пересобирает terrain-меши и не перекрывает
//! декор.

use bevy::prelude::*;

use crate::app::state::GameState;
use crate::simulation::objects::ObjectKind;
use crate::simulation::{CHUNK_SIZE, ChunkPos, World as SimWorld};
use super::terrain::{
    TerrainMaterial, TerrainRender, ensure_ground_material, lens_texture_image, render_world,
};

/// Период обновления разумных, секунд. Постройки обновляются по dirty-событиям
/// и не требуют периодического полного сканирования мира.
const SCAN_INTERVAL_SECS: f32 = 1.5;

/// Биты категорий в маске чанка (они же маска включённых линз).
pub(crate) const LENS_SENTIENT: u8 = 1 << 0;
pub(crate) const LENS_BUILDING: u8 = 1 << 1;

/// Служебный бит «в чанке менялись объекты»: живёт только в CPU-массиве
/// между сканированиями и обязательно снимается перед загрузкой в текстуру.
const BUILDING_SCAN_DIRTY: u8 = 1 << 7;

#[derive(Resource, Default)]
struct LensRender {
    /// Один байт на чанк: биты линз + служебный бит ожидающей проверки.
    scratch: Vec<u8>,
    /// Размер текущего мира в чанках по стороне.
    side: u32,
    /// Текстура масок; создаётся лениво при первом включении линзы.
    texture: Option<Handle<Image>>,
    /// Комбинация линз, для которой сейчас актуальны данные и материал.
    enabled_mask: u8,
    scan_cooldown: f32,
    /// Эпоха мира, для которой построена маска.
    world_epoch: Option<u64>,
    /// Нужно перестроить маску с нуля (новый мир/размер).
    needs_full_scan: bool,
    /// В `dirty_tiles.decor` были изменения при включённой линзе построек.
    building_changes_pending: bool,
}

pub struct LensPlugin;

impl Plugin for LensPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LensRender>()
            // Линза читает dirty-декор до `render_world`, который забирает его
            // из состояния, и обновляет материал после его создания.
            .add_systems(
                Update,
                update_map_lenses
                    .after(crate::app::plugin::apply_commands)
                    .after(ensure_ground_material)
                    .before(render_world),
            );
    }
}

fn update_map_lenses(
    time: Res<Time>,
    state: Res<GameState>,
    terrain: Res<TerrainRender>,
    mut lenses: ResMut<LensRender>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<TerrainMaterial>>,
) {
    let Some(world) = state.world.as_ref() else {
        // Во время фонового сохранения мир временно в потоке, а сцена
        // остаётся замороженным кадром: линзу не сбрасываем.
        if state.saving {
            return;
        }
        if lenses.world_epoch.is_some() || lenses.texture.is_some() {
            let old = lenses.texture.take();
            sync_lens_material(&terrain, &mut materials, None, 0);
            lenses.scratch.clear();
            lenses.side = 0;
            lenses.enabled_mask = 0;
            lenses.scan_cooldown = 0.0;
            lenses.world_epoch = None;
            lenses.needs_full_scan = false;
            lenses.building_changes_pending = false;
            if let Some(old) = old {
                images.remove(&old);
            }
        }
        return;
    };
    let enabled_mask = u8::from(state.lenses.sentients) | (u8::from(state.lenses.buildings) << 1);
    let side = world.chunks_per_side;
    if side == 0 {
        return;
    }

    // Новый мир или загруженное сохранение: старые маски недействительны.
    if lenses.world_epoch != Some(state.world_epoch) {
        lenses.world_epoch = Some(state.world_epoch);
        lenses.enabled_mask = 0;
        lenses.needs_full_scan = true;
        lenses.scan_cooldown = 0.0;
        lenses.building_changes_pending = false;
    }
    if enabled_mask == 0 {
        lenses.enabled_mask = 0;
        sync_lens_material(&terrain, &mut materials, None, 0);
        return;
    }

    let count = side as usize * side as usize;
    let texture_missing = lenses
        .texture
        .as_ref()
        .is_none_or(|handle| images.get(handle).is_none());
    let mut replaced_texture = None;
    if lenses.side != side || texture_missing || lenses.scratch.len() != count {
        replaced_texture = lenses.texture.take();
        lenses.side = side;
        lenses.scratch = vec![0; count];
        lenses.texture = Some(images.add(lens_texture_image(side, &lenses.scratch)));
        lenses.enabled_mask = 0;
        lenses.needs_full_scan = true;
        lenses.scan_cooldown = 0.0;
        lenses.building_changes_pending = false;
    }
    let sentients_enabled = enabled_mask & LENS_SENTIENT != 0;
    let buildings_enabled = enabled_mask & LENS_BUILDING != 0;

    // Изменившиеся объекты отмечают свои чанки до раннего выхода по таймеру:
    // флаг переживёт окно ожидания и будет обработан ближайшим сканированием.
    if buildings_enabled && !state.dirty_tiles.decor.is_empty() {
        mark_dirty_building_chunks(
            &mut lenses.scratch,
            side as usize,
            &state.dirty_tiles.decor,
        );
        lenses.building_changes_pending = true;
    }

    lenses.scan_cooldown -= time.delta_secs();
    let flags_changed = lenses.enabled_mask != enabled_mask;
    let scan_due = flags_changed
        || lenses.needs_full_scan || (lenses.scan_cooldown <= 0.0
        && (sentients_enabled || (buildings_enabled && lenses.building_changes_pending)));

    if scan_due {
        let old_mask = lenses.enabled_mask;
        let full_scan = lenses.needs_full_scan;
        let full_building_scan = full_scan || (buildings_enabled && old_mask & LENS_BUILDING == 0);

        if full_scan {
            lenses.scratch.fill(0);
        }
        // Разумные пересчитываются каждым сканированием; биты построек сохраняются и обновляются только в отмеченных чанках.
        for bits in &mut lenses.scratch {
            *bits &= !LENS_SENTIENT;
        }
        if sentients_enabled {
            mark_sentient_chunks(world, &mut lenses.scratch);
        }
        if buildings_enabled {
            refresh_building_mask(world, &mut lenses.scratch, full_building_scan);
        } else {
            for bits in &mut lenses.scratch {
                *bits &= !(LENS_BUILDING | BUILDING_SCAN_DIRTY);
            }
        }
        debug_assert!(
            lenses
                .scratch
                .iter()
                .all(|bits| bits & BUILDING_SCAN_DIRTY == 0),
            "служебный бит не должен попасть в GPU-текстуру"
        );
        if let Some(texture) = lenses.texture.as_ref() {
            upload_lens_if_changed(&mut images, texture, &lenses.scratch);
        }
        lenses.scan_cooldown = SCAN_INTERVAL_SECS;
        lenses.enabled_mask = enabled_mask;
        lenses.needs_full_scan = false;
        lenses.building_changes_pending = false;
    }

    sync_lens_material(
        &terrain,
        &mut materials,
        lenses.texture.as_ref(),
        enabled_mask,
    );
    if let Some(old) = replaced_texture {
        images.remove(&old);
    }
}

/// Отмечает чанки, в которых в этом кадре менялись объекты/предметы.
/// Один флаг на чанк, сколько бы тайлов в нём ни изменилось.
fn mark_dirty_building_chunks(mask: &mut [u8], side: usize, dirty: &[ChunkPos]) {
    for chunk in dirty {
        let (x, y) = (chunk.x as usize, chunk.y as usize);
        if x >= side || y >= side {
            continue;
        }
        mask[y * side + x] |= BUILDING_SCAN_DIRTY;
    }
}

/// Проставляет бит разумных во всех чанках, где есть существа с разумом.
fn mark_sentient_chunks(world: &SimWorld, mask: &mut [u8]) {
    let side = world.chunks_per_side as usize;
    let chunk_size = CHUNK_SIZE as f32;
    for entity in world.entities.iter() {
        if entity.mind.is_none() {
            continue;
        }
        let x = (entity.pos.x / chunk_size).floor();
        let y = (entity.pos.y / chunk_size).floor();
        if !(x >= 0.0 && y >= 0.0 && x < side as f32 && y < side as f32) {
            continue;
        }
        mask[y as usize * side + x as usize] |= LENS_SENTIENT;
    }
}

fn chunk_has_building(world: &SimWorld, chunk: ChunkPos) -> bool {
    world
        .chunk(chunk)
        .objects
        .values()
        .any(|object| matches!(object.kind, ObjectKind::Building(_)))
}

/// Обновляет биты построек: при полном скане — по всем чанкам, иначе только
/// по отмеченным `mark_dirty_building_chunks`. Служебный бит снимается.
fn refresh_building_mask(world: &SimWorld, mask: &mut [u8], full_scan: bool) {
    let side = world.chunks_per_side as usize;
    for (index, bits) in mask.iter_mut().enumerate() {
        if !full_scan && *bits & BUILDING_SCAN_DIRTY == 0 {
            continue;
        }
        let chunk = ChunkPos {
            x: (index % side) as u32,
            y: (index / side) as u32,
        };
        *bits &= !(LENS_BUILDING | BUILDING_SCAN_DIRTY);
        if chunk_has_building(world, chunk) {
            *bits |= LENS_BUILDING;
        }
    }
}

/// Копирует маску в `Image` только при фактическом изменении: запись в ассет
/// без изменений заставляла бы Bevy заново загружать текстуру в GPU.
fn upload_lens_if_changed(
    images: &mut Assets<Image>,
    texture: &Handle<Image>,
    mask: &[u8],
) -> bool {
    let Some(image) = images.get(texture) else {
        return false;
    };
    let Some(current) = image.data.as_deref() else {
        return false;
    };
    if current == mask {
        return false;
    }
    let Some(mut image) = images.get_mut(texture) else {
        return false;
    };
    let Some(data) = image.data.as_mut() else {
        return false;
    };
    if data.len() != mask.len() {
        return false;
    }
    data.copy_from_slice(mask);
    true
}

/// Обновляет у материала texture/mask только при изменении этих полей.
/// Текущее содержимое текстуры обновляется отдельно через `Assets<Image>`.
fn sync_lens_material(
    terrain: &TerrainRender,
    materials: &mut Assets<TerrainMaterial>,
    texture: Option<&Handle<Image>>,
    enabled_mask: u8,
) -> bool {
    let Some(handle) = terrain.material.as_ref() else {
        return false;
    };
    let Some(target) = texture.or(terrain.dummy_lens_texture.as_ref()) else {
        return false;
    };
    let Some(material) = materials.get(handle) else {
        return false;
    };
    let mask = enabled_mask as f32;
    if material.extension.lens_texture == *target && material.extension.lens_params.y == mask {
        return true;
    }
    let Some(mut material) = materials.get_mut(handle) else {
        return false;
    };
    material.extension.lens_texture = target.clone();
    material.extension.lens_params.y = mask;
    true
}

#[cfg(test)]
#[path = "../tests/lenses.rs"]
mod tests;
