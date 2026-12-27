//! Освещение: ночное затемнение мира и «свет» костра.
//!
//! Тьма — один оверлей поверх мира. Фрагментный шейдер затемняет каждый пиксель
//! чёрным с альфой, поэтому фактура и оттенки мира сохраняются. Он вычисляет
//! ослабление тьмы от каждого костра напрямую, без дискретизации сеткой.
//!
//! UI рисуется отдельным проходом поверх мира и не затемняется.

use bevy::platform::collections::HashSet;

use bevy::asset::RenderAssetUsages;
use bevy::camera::{Camera2d, Projection};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::{render_resource::AsBindGroup, storage::ShaderBuffer};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d};

use crate::app::settings::Settings;
use crate::app::state::{ClockRes, GameState};
use crate::rendering::isometric::{WORLD_TILE_SIZE, world_position};
use crate::simulation::moon;
use crate::simulation::time::{DAWN_END_HOUR, DAWN_START_HOUR, DUSK_END_HOUR, DUSK_START_HOUR};
use crate::simulation::mine;
use crate::simulation::{BuildingKind, ChunkPos, ItemKind, ObjectKind, TilePos, World, WorldPos, CHUNK_SIZE};

/// Радиус света костра в тайлах.
pub(crate) const LIGHT_RADIUS_TILES: f32 = 5.0;

/// Радиус света в мировых пикселях.
const LIGHT_RADIUS_PX: f32 = LIGHT_RADIUS_TILES * WORLD_TILE_SIZE;
const LIGHT_INV_RADIUS_SQ: f32 = 1.0 / (LIGHT_RADIUS_PX * LIGHT_RADIUS_PX);
/// Радиус света факела в тайлах.
const TORCH_LIGHT_RADIUS_TILES: f32 = 2.5;
const TORCH_LIGHT_RADIUS_PX: f32 = TORCH_LIGHT_RADIUS_TILES * WORLD_TILE_SIZE;
const TORCH_LIGHT_INV_RADIUS_SQ: f32 = 1.0 / (TORCH_LIGHT_RADIUS_PX * TORCH_LIGHT_RADIUS_PX);
/// Сила света костра; сила источника в CPU-буфере нормализуется к этому значению.
const CAMPFIRE_LIGHT_STRENGTH: f32 = 5.0;
/// Период обновления позиций факелов, секунд. 25 Гц.
const TORCH_POSITION_INTERVAL_SECS: f32 = 0.04;

/// Затемнение мира внутри шахты: яркость мира -N%, без учёта времени суток.
const MINE_DARKNESS: f32 = 0.80;

/// Контролируемое существо находится внутри шахты.
fn controlled_inside_mine(state: &GameState, world: &World) -> bool {
    state
        .controlled
        .is_some_and(|actor| mine::inside_mine(world, actor).is_some())
}

const DARKNESS_SHADER_PATH: &str = "shaders/darkness.wesl";

/// Светлота мира по доле суток [0, 1): 1.0 днём (7:00–18:00),
/// `night_daylight` глухой ночью (20:00–5:00), между ними — плавные рассвет
/// и закат (smoothstep). Ночной уровень задаёт фаза луны (0.03–0.24).
/// Затенение равно `1 − daylight`.
pub(crate) fn daylight_factor(day_fraction: f32, night_daylight: f32) -> f32 {
    let hour = day_fraction.fract() * 24.0;
    let t = if hour >= DUSK_END_HOUR || hour < DAWN_START_HOUR {
        0.0
    } else if hour < DAWN_END_HOUR {
        smoothstep((hour - DAWN_START_HOUR) / (DAWN_END_HOUR - DAWN_START_HOUR))
    } else if hour < DUSK_START_HOUR {
        1.0
    } else {
        1.0 - smoothstep((hour - DUSK_START_HOUR) / (DUSK_END_HOUR - DUSK_START_HOUR))
    };
    night_daylight + (1.0 - night_daylight) * t
}

/// Классический smoothstep на [0, 1].
fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Текущее затемнение мира [0, 1]; 0 — максимальное дневное освещение.
fn darkness_at(clock: &ClockRes) -> f32 {
    let daylight = daylight_factor(
        clock.0.time_of_day_fraction(),
        moon::night_daylight(clock.0.tick),
    );
    (1.0 - daylight).clamp(0.0, 1.0)
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(crate) struct DarknessMaterial {
    #[uniform(0)]
    params: Vec4,
    #[storage(1, read_only)]
    fire_positions: Handle<ShaderBuffer>,
}

impl Material2d for DarknessMaterial {
    fn fragment_shader() -> ShaderRef {
        DARKNESS_SHADER_PATH.into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

/// Реестр горящих костров мира (тайлы). Изменения объектов проходят 
/// через команды и оставляют dirty-тайлы — реестр сверяется по ним.
#[derive(Resource, Default)]
pub(crate) struct CampfireLights {
    positions: HashSet<TilePos>,
    /// Позиции факелов в руках людей (мировые координаты).
    torch_positions: Vec<WorldPos>,
    /// Был ли факел в руке захваченного существа на прошлом кадре: смена
    /// слота форсирует пересканирование, не дожидаясь периода.
    controlled_torch: bool,
    torch_refresh_secs: f32,
    /// Нужен полный перескан при следующем активном обновлении: после дня
    /// или выключенного в настройках освещения dirty-тайлы уже изъяты.
    full_rescan_pending: bool,
    /// Счётчик изменений реестра: оверлей тьмы по нему понимает, что набор огней изменился.
    version: u64,
}

/// Одна Bevy-сущность с мешем и материалом, пересобираемая под видимую область.
#[derive(Resource, Default)]
pub(crate) struct DarknessOverlay {
    entity: Option<Entity>,
    mesh: Option<Handle<Mesh>>,
    material: Option<Handle<DarknessMaterial>>,
    fire_positions: Option<Handle<ShaderBuffer>>,
    /// Для какого прямоугольника камеры собран меш оверлея.
    last_view: Option<(Vec2, Vec2)>,
    /// Состояние, от которого зависит содержимое буфера огней.
    last_fires: Option<FiresKey>,
    /// Последние параметры, записанные в материал.
    last_params: Option<Vec4>,
    /// Переиспользуемый CPU-вектор в GPU-формате:
    /// `[x, y, inverse_radius_squared, normalized_strength]`.
    fire_scratch: Vec<[f32; 4]>,
}

/// Маркер сущности оверлея тьмы: отделяет её от камеры в запросах.
#[derive(Component)]
pub(crate) struct DarknessOverlayMarker;

/// Ключ содержимого буфера огней: набор огней, камера и видимая область.
#[derive(Clone, Copy, PartialEq)]
struct FiresKey {
    version: u64,
    camera_translation: Vec3,
    view_min: Vec2,
    view_max: Vec2,
}

/// Держит реестр костров в соответствии с миром. Полный пересбор — после
/// перегенерации мира или загрузки сохранения (`pending_rerender`), иначе
/// точечная сверка по изменённым тайлам обоих каналов (рельеф и декор:
/// костёр — объект, но заодно проверяется и рельеф под ним). Запускается
/// до `render_world`, который изымает dirty-тайлы.
pub(crate) fn update_campfire_positions(
    time: Res<Time>,
    state: Res<GameState>,
    settings: Res<Settings>,
    clock: Res<ClockRes>,
    mut lights: ResMut<CampfireLights>,
) {
    let Some(world) = state.world.as_ref() else {
        if state.saving {
            // Реестр огней сохраняется, пока мир временно в потоке сохранения.
            return;
        }
        // Мир выгружен — освобождаем память реестра.
        *lights = CampfireLights::default();
        return;
    };
    // Днём (когда затемнение нулевое) и при выключенном освещении оверлей
    // скрыт. Dirty-тайлы за это время изымает render_world, поэтому при
    // следующем активном кадре нужен полный рескан.
    if !settings.lighting
        || controlled_inside_mine(&state, world)
        || darkness_at(&clock) <= 0.0
    {
        lights.torch_refresh_secs = 0.0;
        lights.full_rescan_pending = true;
        return;
    }
    let full_rescan = lights.full_rescan_pending || state.pending_rerender;
    lights.full_rescan_pending = false;
    let mut changed = false;

    let controlled_torch = state
        .controlled_mind()
        .is_some_and(|mind| mind.selected_item() == Some(ItemKind::Torch));
    let force_torches = full_rescan || controlled_torch != lights.controlled_torch;
    lights.controlled_torch = controlled_torch;
    lights.torch_refresh_secs -= time.delta_secs();
    if lights.torch_refresh_secs <= 0.0 || force_torches {
        lights.torch_refresh_secs = TORCH_POSITION_INTERVAL_SECS;
        changed |= refresh_torches(world, &mut lights.torch_positions);
    }

    if full_rescan {
        scan_campfires(world, &mut lights.positions);
        // После смены мира/дня пересобираем буфер: позиции зависят и от высоты рельефа.
        changed = true;
    } else {
        // Рельеф приходит тайлами: проверяем, не появился ли костёр на тайле.
        for tile in state.dirty_tiles.terrain.iter() {
            let has_fire = matches!(
                world.object_at(*tile),
                Some(obj) if matches!(obj.kind, ObjectKind::Building(BuildingKind::Campfire))
            );
            if has_fire {
                lights.positions.insert(*tile);
                // Рельеф изменился — могла измениться высота под костром.
                changed = true;
            } else if lights.positions.remove(tile) {
                changed = true;
            }
            if lights.torch_positions.iter().any(|torch| torch.tile() == *tile) {
                changed = true;
            }
        }
        // Декор сгруппирован по чанкам: пересканируем объекты только этих
        // чанков, а старые огни в них заменяем актуальным набором.
        let chunk_side = CHUNK_SIZE as i32;
        for &chunk_pos in &state.dirty_tiles.decor {
            if chunk_pos.x >= world.chunks_per_side || chunk_pos.y >= world.chunks_per_side {
                continue;
            }
            let before = lights.positions.len();
            lights.positions.retain(|tile| {
                let tile_chunk = ChunkPos {
                    x: tile.x.div_euclid(chunk_side) as u32,
                    y: tile.y.div_euclid(chunk_side) as u32,
                };
                tile_chunk != chunk_pos
            });
            if lights.positions.len() != before {
                changed = true;
            }
            let chunk = world.chunk(chunk_pos);
            for (&idx, obj) in &chunk.objects {
                if matches!(obj.kind, ObjectKind::Building(BuildingKind::Campfire)) {
                    let tile = TilePos {
                        x: chunk_pos.x as i32 * chunk_side
                            + (idx % CHUNK_SIZE as u8) as i32,
                        y: chunk_pos.y as i32 * chunk_side
                            + (idx / CHUNK_SIZE as u8) as i32,
                    };
                    changed |= lights.positions.insert(tile);
                }
            }
        }
    }

    if changed {
        lights.version += 1;
    }
}

/// Пересканирует факелы в руках людей в один буфер и сообщает, изменился ли он.
fn refresh_torches(world: &World, positions: &mut Vec<WorldPos>) -> bool {
    let mut count = 0;
    let mut changed = false;
    for entity in world.entities.iter() {
        let has_torch = entity
            .mind
            .as_ref()
            .is_some_and(|mind| mind.selected_item() == Some(ItemKind::Torch));
        if !has_torch {
            continue;
        }
        let position = entity.pos;
        if let Some(current) = positions.get_mut(count) {
            if *current != position {
                *current = position;
                changed = true;
            }
        } else {
            positions.push(position);
            changed = true;
        }
        count += 1;
    }
    if positions.len() != count {
        positions.truncate(count);
        changed = true;
    }
    changed
}

/// Все костры мира. Порядок обхода не важен: результат — множество.
fn scan_campfires(world: &World, found: &mut HashSet<TilePos>) {
    found.clear();
    for cpy in 0..world.chunks_per_side {
        for cpx in 0..world.chunks_per_side {
            let chunk = world.chunk(ChunkPos { x: cpx, y: cpy });
            for (&idx, obj) in &chunk.objects {
                if matches!(obj.kind, ObjectKind::Building(BuildingKind::Campfire)) {
                    found.insert(TilePos {
                        x: (cpx * CHUNK_SIZE as u32) as i32 + (idx % CHUNK_SIZE as u8) as i32,
                        y: (cpy * CHUNK_SIZE as u32) as i32 + (idx / CHUNK_SIZE as u8) as i32,
                    });
                }
            }
        }
    }
}

/// Пересобирает оверлей тьмы под видимую область и время суток. Запускается
/// после `render_world` (камера и мир уже актуальны). Днём оверлей скрыт.
/// Отключённое в настройках освещение (`Settings::lighting`) работает как
/// вечный день: оверлей скрыт, меш и буфер огней не пересобираются вовсе.
pub(crate) fn update_darkness_overlay(
    mut commands: Commands,
    state: Res<GameState>,
    clock: Res<ClockRes>,
    settings: Res<Settings>,
    lights: Res<CampfireLights>,
    cameras: Query<
        (&Camera, &Transform, &Projection),
        (With<Camera2d>, Without<DarknessOverlayMarker>),
    >,
    mut overlay_entities: Query<(&mut Transform, &mut Visibility), With<DarknessOverlayMarker>>,
    mut overlay: ResMut<DarknessOverlay>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<DarknessMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let Some(world) = state.world.as_ref() else {
        if state.saving {
            if !settings.lighting {
                hide_overlay(&overlay, &mut overlay_entities);
            }
            return;
        }
        despawn_overlay(&mut commands, &mut overlay);
        return;
    };
    let inside_mine = controlled_inside_mine(&state, world);
    if !settings.lighting && !inside_mine {
        hide_overlay(&overlay, &mut overlay_entities);
        return;
    }
    let darkness = if inside_mine {
        MINE_DARKNESS
    } else {
        darkness_at(&clock)
    };
    if darkness <= 0.0 {
        hide_overlay(&overlay, &mut overlay_entities);
        return;
    }

    // Видимая область: оверлей ровно покрывает экран (ширина и высота окна
    // произвольные), огни отсекаются с запасом их радиуса от этой области.
    let Ok((camera, camera_transform, projection)) = cameras.single() else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let Some(viewport_size) = camera.logical_viewport_size() else {
        return;
    };
    let half_size = viewport_size * (ortho.scale * 0.5);
    let view_min = -half_size;
    let view_max = half_size;

    // Меш оверлея зависит только от видимого прямоугольника. Камера может
    // двигаться каждый кадр — вершины при этом не меняются.
    if overlay.last_view != Some((view_min, view_max)) {
        let handle = overlay.mesh.get_or_insert_with(|| {
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            );
            // Индексы не меняются: создаём их один раз.
            mesh.insert_indices(Indices::U16(vec![0, 1, 2, 0, 2, 3]));
            meshes.add(mesh)
        });
        let mut mesh = meshes
            .get_mut(&*handle)
            .expect("darkness overlay mesh asset must exist");
        rebuild_darkness_mesh(&mut mesh, view_min, view_max);
        overlay.last_view = Some((view_min, view_max));
    }

    // Буфер огней пересобирается только при изменении набора/позиций огней
    // или камеры: сортировка и построение списка не нужны каждый кадр.
    let fires_key = FiresKey {
        version: lights.version,
        camera_translation: camera_transform.translation,
        view_min,
        view_max,
    };
    if overlay.last_fires != Some(fires_key) {
        let world_to_camera = camera_transform.to_matrix().inverse();

        // Центры огней в координатах камеры; огни дальше своего радиуса от
        // видимой области не дают вклада — отсекаем их до построения сетки.
        // Сортировка по X: фрагментный шейдер ищёт окно огней бинарным
        // поиском, а не перебирает все огни на каждый пиксель экрана.
        {
            let fires = &mut overlay.fire_scratch;
            fires.clear();

            for tile in &lights.positions {
                let position = world_position(
                    world, Vec2::new(tile.x as f32 + 0.5, tile.y as f32 + 0.5),
                );
                let position = world_to_camera.transform_point3(position).truncate();

                push_visible_light(
                    fires,
                    position,
                    LIGHT_RADIUS_PX,
                    LIGHT_INV_RADIUS_SQ,
                    CAMPFIRE_LIGHT_STRENGTH,
                    view_min,
                    view_max,
                );
            }

            for position in &lights.torch_positions {
                let camera_position = world_position(world, Vec2::new(position.x, position.y));
                let position = world_to_camera
                    .transform_point3(camera_position)
                    .truncate();
                push_visible_light(
                    fires,
                    position,
                    TORCH_LIGHT_RADIUS_PX,
                    TORCH_LIGHT_INV_RADIUS_SQ,
                    CAMPFIRE_LIGHT_STRENGTH,
                    view_min,
                    view_max,
                );
            }
            fires.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        }

        if overlay.fire_positions.is_none() {
            overlay.fire_positions = Some(buffers.add(ShaderBuffer::from(vec![[0.0; 4]])));
        }
        let count = overlay.fire_scratch.len();
        if count != 0 {
            let handle = overlay
                .fire_positions
                .as_ref()
                .expect("fire position buffer was just initialized");
            let mut fire_buffer = buffers
                .get_mut(handle)
                .expect("darkness fire position buffer asset must exist");
            fire_buffer.clear();
            fire_buffer.extend(overlay.fire_scratch.iter().copied());
        }
        // Запоминать ключ после обновления буфера, иначе условие будет истинным на каждом кадре
        overlay.last_fires = Some(fires_key);
    }

    // Материал создаётся один раз, затем меняются только параметры:
    // затемнение (плавно в течение суток) и число видимых огней. В шахте
    // огни не учитываются: ровное затемнение до 25% яркости.
    let fire_count = if inside_mine {
        0
    } else {
        overlay.fire_scratch.len()
    };
    let params = Vec4::new(darkness, LIGHT_RADIUS_PX, fire_count as f32, 0.0);
    if overlay.last_params != Some(params) {
        if let Some(handle) = overlay.material.as_ref() {
            materials
                .get_mut(handle)
                .expect("darkness material asset must exist")
                .params = params;
        } else {
            let fire_positions = overlay
                .fire_positions
                .as_ref()
                .expect("fire position buffer exists after the first fire update")
                .clone();
            overlay.material = Some(materials.add(DarknessMaterial {
                params,
                fire_positions,
            }));
        }
        overlay.last_params = Some(params);
    }

    let transform = *camera_transform;
    if let Some(entity) = overlay.entity && let Ok((mut current_transform, mut visibility)) = overlay_entities.get_mut(entity) {
        current_transform.set_if_neq(transform);
        visibility.set_if_neq(Visibility::Visible);
        return;
    }

    let mesh = overlay
        .mesh
        .as_ref()
        .expect("darkness mesh exists after the view rebuild")
        .clone();
    let material = overlay
        .material
        .as_ref()
        .expect("darkness material was just initialized")
        .clone();
    overlay.entity = Some(
        commands
            .spawn((
                DarknessOverlayMarker,
                Mesh2d(mesh),
                MeshMaterial2d(material),
                transform,
                Visibility::Visible,
            ))
            .id(),
    );
}

/// Скрывает оверлей, не сбрасывая собранные меш, материал и буфер огней.
fn hide_overlay(
    overlay: &DarknessOverlay,
    entities: &mut Query<(&mut Transform, &mut Visibility), With<DarknessOverlayMarker>>,
) {
    let Some(entity) = overlay.entity else {
        return;
    };
    if let Ok((_, mut visibility)) = entities.get_mut(entity) {
        visibility.set_if_neq(Visibility::Hidden);
    }
}

/// Деспавнит оверлей и освобождает его ресурсы (мир отсутствует).
fn despawn_overlay(commands: &mut Commands, overlay: &mut DarknessOverlay) {
    if let Some(entity) = overlay.entity.take() {
        commands.entity(entity).despawn();
    }
    *overlay = DarknessOverlay::default();
}

/// Отсекает огонь, не попадающий в видимую область с запасом радиуса, и
/// кладёт его в GPU-формате: `[x, y, inverse_radius_squared, normalized_strength]`.
fn push_visible_light(
    fires: &mut Vec<[f32; 4]>,
    position: Vec2,
    radius: f32,
    inv_radius_sq: f32,
    strength: f32,
    view_min: Vec2,
    view_max: Vec2,
) {
    if position.x < view_min.x - radius
        || position.x > view_max.x + radius
        || position.y < view_min.y - radius
        || position.y > view_max.y + radius
    {
        return;
    }
    fires.push([
        position.x,
        position.y,
        inv_radius_sq,
        strength / CAMPFIRE_LIGHT_STRENGTH,
    ]);
}

/// Четыре вершины и два треугольника покрывают видимую область.
/// Локальные UV передают шейдеру точные координаты камеры для расчёта света.
fn rebuild_darkness_mesh(mesh: &mut Mesh, view_min: Vec2, view_max: Vec2) {
    let corners = [
        view_min,
        Vec2::new(view_max.x, view_min.y),
        view_max,
        Vec2::new(view_min.x, view_max.y),
    ];
    let positions = corners
        .iter()
        .map(|point| [point.x, point.y, -1.0])
        .collect::<Vec<_>>();
    let uvs = corners
        .iter()
        .map(|point| [point.x, point.y])
        .collect::<Vec<_>>();
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
}
