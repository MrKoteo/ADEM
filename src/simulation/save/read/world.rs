//! Чтение мира сохранения: чанки, слои, заявки жилья, снаряды, дроп.

use super::*;
use super::reader::{Reader, read_stack};

/// Читает слой высот чанка: Uniform (u8) или Full (256 байт).
pub(super) fn read_heightmap(r: &mut Reader<'_>) -> Result<Heightmap, SaveError> {
    let tag = r.read_u8()?;
    match tag {
        0 => Ok(Heightmap::uniform(r.read_u8()?)),
        1 => {
            let mut tiles = Box::new([0_u8; CHUNK_TILES]);
            for slot in tiles.iter_mut() {
                *slot = r.read_u8()?;
            }
            Ok(Heightmap::Full(tiles))
        }
        _ => Err(SaveError::BadData("тег высот")),
    }
}

/// Читает слои ресурсов чанка: count u8 + [kind u8, count u16, (index u8, amount u16)...].
pub(super) fn read_resource_layers(
    r: &mut Reader<'_>,
) -> Result<crate::simulation::chunk::ResourceLayers, SaveError> {
    let layers_count = r.read_u8()? as usize;
    if layers_count > ResourceKind::LAYERED.len() {
        return Err(SaveError::BadData("слишком много слоёв ресурсов"));
    }
    let mut resources = crate::simulation::chunk::ResourceLayers::default();
    let mut seen_kinds = [false; ResourceKind::LAYERED.len()];
    for _ in 0..layers_count {
        let raw_kind = r.read_u8()?;
        let kind = ResourceKind::from_discriminant(raw_kind)
            .filter(|kind| kind.layer_index().is_some())
            .ok_or(SaveError::BadData("вид ресурса"))?;
        let layer_index = kind.layer_index().unwrap();
        if std::mem::replace(&mut seen_kinds[layer_index], true) {
            return Err(SaveError::BadData("дубликат вида ресурса"));
        }
        let count = r.read_u16()? as usize;
        let mut entries = Vec::with_capacity(count);
        let mut seen = [false; 256];
        for _ in 0..count {
            let idx = r.read_u8()?;
            let amount = r.read_u16()?;
            if amount == 0 {
                return Err(SaveError::BadData("нулевой запас ресурса"));
            }
            if std::mem::replace(&mut seen[idx as usize], true) {
                return Err(SaveError::BadData("дубликат индекса ресурса"));
            }
            entries.push((idx, amount));
        }
        resources.set_layer(kind, SparseLayer::from_entries(entries));
    }
    Ok(resources)
}

/// Читает разреженный слой объектов.
pub(super) fn read_sparse_objects(
    r: &mut Reader<'_>,
) -> Result<SparseLayer<WorldObject>, SaveError> {
    let count = r.read_u16()? as usize;
    let mut entries = Vec::with_capacity(count);
    let mut seen = [false; 256];
    for _ in 0..count {
        let idx = r.read_u8()?;
        let kind = ObjectKind::from_discriminant(r.read_u8()?)
            .ok_or(SaveError::BadData("вид объекта"))?;
        let stage = ObjectStage::from_discriminant(r.read_u8()?)
            .ok_or(SaveError::BadData("стадия объекта"))?;
        let charge = r.read_u16()?;
        if std::mem::replace(&mut seen[idx as usize], true) {
            return Err(SaveError::BadData("дубликат индекса объекта"));
        }
        entries.push((idx, WorldObject { kind, stage, charge }));
    }
    Ok(SparseLayer::from_entries(entries))
}

/// Читает разреженный слой предметов на земле.
pub(super) fn read_sparse_items(
    r: &mut Reader<'_>,
) -> Result<SparseLayer<ItemStack>, SaveError> {
    let count = r.read_u16()? as usize;
    let mut entries = Vec::with_capacity(count);
    let mut seen = [false; 256];
    for _ in 0..count {
        let idx = r.read_u8()?;
        let stack = read_stack(r, "пустой стек предметов")?;
        if std::mem::replace(&mut seen[idx as usize], true) {
            return Err(SaveError::BadData("дубликат индекса предмета"));
        }
        entries.push((idx, stack));
    }
    Ok(SparseLayer::from_entries(entries))
}

/// Читает разреженный слой культур; стадия не может превышать последнюю.
pub(super) fn read_sparse_crops(
    r: &mut Reader<'_>,
) -> Result<SparseLayer<crate::simulation::crops::Crop>, SaveError> {
    let count = r.read_u16()? as usize;
    let mut entries = Vec::with_capacity(count);
    let mut seen = [false; 256];
    for _ in 0..count {
        let idx = r.read_u8()?;
        let kind = crate::simulation::crops::CropKind::from_discriminant(r.read_u8()?)
            .ok_or(SaveError::BadData("вид культуры"))?;
        let stage = r.read_u8()?;
        if stage as usize >= kind.stage_count() {
            return Err(SaveError::BadData("стадия культуры"));
        }
        if std::mem::replace(&mut seen[idx as usize], true) {
            return Err(SaveError::BadData("дубликат индекса культуры"));
        }
        entries.push((idx, crate::simulation::crops::Crop { kind, stage }));
    }
    Ok(SparseLayer::from_entries(entries))
}

/// Читает разреженный слой контейнеров станций: ёмкость — по виду станции,
/// стеки — в пределах стаков, сроки — конечные неотрицательные.
pub(super) fn read_sparse_containers(
    r: &mut Reader<'_>,
) -> Result<SparseLayer<crate::simulation::containers::Container>, SaveError> {
    let count = r.read_u16()? as usize;
    let mut entries = Vec::with_capacity(count);
    let mut seen = [false; 256];
    for _ in 0..count {
        let idx = r.read_u8()?;
        let _reserved = r.read_u8()?;
        let cook_finish_tick = match r.read_u8()? {
            0 => None,
            1 => Some(r.read_u64()?),
            _ => return Err(SaveError::BadData("тег срока готовки")),
        };
        let burn_out_tick = match r.read_u8()? {
            0 => None,
            1 => Some(r.read_u64()?),
            _ => return Err(SaveError::BadData("тег срока топлива")),
        };
        let burning_fuel = match r.read_u8()? {
            0xFF => None,
            raw => Some(
                ItemKind::from_discriminant(raw)
                    .ok_or(SaveError::BadData("вид горящего топлива"))?,
            ),
        };
        let slots_len = r.read_u16()? as usize;
        if slots_len > 256 {
            return Err(SaveError::BadData("слишком много слотов контейнера"));
        }
        let mut slots: Vec<Option<ItemStack>> = Vec::with_capacity(slots_len);
        for _ in 0..slots_len {
            match r.read_u8()? {
                0 => slots.push(None),
                1 => slots.push(Some(read_stack(r, "размер стака контейнера")?)),
                _ => return Err(SaveError::BadData("тег слота контейнера")),
            }
        }
        if std::mem::replace(&mut seen[idx as usize], true) {
            return Err(SaveError::BadData("дубликат индекса контейнера"));
        }
        entries.push((
            idx,
            crate::simulation::containers::Container {
                slots,
                cook_finish_tick,
                burn_out_tick,
                burning_fuel,
            },
        ));
    }
    Ok(SparseLayer::from_entries(entries))
}

pub(super) fn read_mine_tunnels(
    r: &mut Reader<'_>,
    side: u32,
) -> Result<crate::simulation::mine::MineStore, SaveError> {
    let count = r.read_u32()?;
    if count > 10_000_000 {
        return Err(SaveError::BadData("слишком много туннелей"));
    }
    let mut mines = crate::simulation::mine::MineStore::default();
    for _ in 0..count {
        let pos = TilePos {
            x: r.read_u32()? as i32,
            y: r.read_u32()? as i32,
        };
        if pos.x < 0 || pos.y < 0 || pos.x >= side as i32 || pos.y >= side as i32 {
            return Err(SaveError::BadData("туннель вне мира"));
        }
        if !mines.insert_tunnel(pos) {
            return Err(SaveError::BadData("дубликат туннеля"));
        }
    }
    Ok(mines)
}

pub(super) fn read_hut_claims(
    r: &mut Reader<'_>,
    side: u32,
) -> Result<std::collections::HashMap<TilePos, HutClaim>, SaveError> {
    let count = r.read_u32()?;
    if count > 1_000_000 {
        return Err(SaveError::BadData("слишком много заявок шалашей"));
    }
    let mut claims = std::collections::HashMap::with_capacity(count as usize);
    let mut seen_residents = std::collections::HashSet::with_capacity(count as usize * 2);
    for _ in 0..count {
        let pos = TilePos {
            x: r.read_u32()? as i32,
            y: r.read_u32()? as i32,
        };
        if pos.x < 0 || pos.y < 0 || pos.x >= side as i32 || pos.y >= side as i32 {
            return Err(SaveError::BadData("шалаш вне мира"));
        }
        let mut residents = [0_u64; 2];
        for slot in &mut residents {
            let resident = r.read_u64()?;
            if resident != 0 && !seen_residents.insert(resident) {  
                return Err(SaveError::BadData("человек в двух домах"));
            }
            *slot = resident;
        }
        let claim = HutClaim { residents };
        if claim.is_empty() {
            return Err(SaveError::BadData("пустая заявка дома"));
        }
        if claims.insert(pos, claim).is_some() {
            return Err(SaveError::BadData("дубликат тайла дома"));
        }
    }
    Ok(claims)
}

/// Читает один снаряд; проверяет конечность координат и разумные диапазоны.
pub(super) fn read_projectile(r: &mut Reader<'_>) -> Result<crate::simulation::combat::Projectile, SaveError> {
    let id = r.read_u64()?;
    let kind = crate::simulation::combat::ProjectileKind::from_discriminant(r.read_u8()?)
        .ok_or(SaveError::BadData("вид снаряда"))?;
    let ox = r.read_f32()?;
    let oy = r.read_f32()?;
    let tx = r.read_f32()?;
    let ty = r.read_f32()?;
    let t = r.read_f32()?;
    let duration_ticks = r.read_u64()?;
    let arc_height = r.read_f32()?;
    let damage = r.read_f32()?;
    let shooter = r.read_u64()?;

    let coords = [ox, oy, tx, ty, t, arc_height, damage];
    if !coords.iter().all(|value| value.is_finite()) {
        return Err(SaveError::BadData("координаты снаряда"));
    }
    if !(0.0..=1.0).contains(&t) || duration_ticks == 0 || damage < 0.0 || arc_height < 0.0 {
        return Err(SaveError::BadData("параметры снаряда"));
    }

    Ok(crate::simulation::combat::Projectile {
        id,
        kind,
        origin: WorldPos { x: ox, y: oy },
        target: WorldPos { x: tx, y: ty },
        t,
        duration_ticks,
        arc_height,
        damage,
        shooter,
    })
}

/// Читает одно воткнутое копьё.
pub(super) fn read_stuck_spear(r: &mut Reader<'_>) -> Result<crate::simulation::combat::StuckSpear, SaveError> {
    let x = r.read_f32()?;
    let y = r.read_f32()?;
    let heading = r.read_f32()?;
    let pitch = r.read_f32()?;
    if ![x, y, heading, pitch].iter().all(|value| value.is_finite()) {
        return Err(SaveError::BadData("координаты воткнутого копья"));
    }
    Ok(crate::simulation::combat::StuckSpear {
        pos: WorldPos { x, y },
        heading,
        pitch,
    })
}

/// Читает item-сущности: id по возрастанию, координаты в мире, стеки
/// в пределах стаков, тики согласованы (подбор не раньше дропа).
pub(super) fn read_item_entities(r: &mut Reader<'_>, side: u32) -> Result<crate::simulation::item_entity::ItemEntities, SaveError> {
    let count = r.read_u32()?;
    if count > 1_000_000 {
        return Err(SaveError::BadData("слишком много item-сущностей"));
    }
    let mut store = crate::simulation::item_entity::ItemEntities::default();
    let mut previous_id = 0_u64;
    for _ in 0..count {
        let id = r.read_u64()?;
        let x = r.read_f32()?;
        let y = r.read_f32()?;
        if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 || x > side as f32 || y > side as f32
        {
            return Err(SaveError::BadData("координаты item-сущности"));
        }
        let stack = read_stack(r, "стак item-сущности")?;
        let spawn_tick = r.read_u64()?;
        let pickup_after_tick = r.read_u64()?;
        if pickup_after_tick < spawn_tick {
            return Err(SaveError::BadData("сроки подбора item-сущности"));
        }
        if id == 0 || id <= previous_id {
            return Err(SaveError::BadData("id item-сущности"));
        }
        previous_id = id;
        store.items.push(crate::simulation::item_entity::ItemEntity {
            id,
            pos: WorldPos { x, y },
            stack,
            spawn_tick,
            pickup_after_tick,
            // Полёт — транзиентное состояние: предмет сохраняется лежащим.
            fly: None,
        });
    }
    store.restore_next_id(previous_id + 1);
    Ok(store)
}
