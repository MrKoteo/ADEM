//! Рендер боевой системы: эффекты оружия, снаряды в полёте, воткнутые копья.
//!
//! Бой считается в симуляции (`simulation/combat.rs`); здесь только
//! визуализация. Эффекты оружия — косметика по сообщению `WeaponFx`
//! (дуга лезвия и выпад уходят и на промахе). Снаряды и воткнутые копья
//! рисуются только для видимой области — как существа.

use bevy::platform::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::{Camera, Camera2d, Projection};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use bevy::prelude::*;
use bevy::sprite_render::{AlphaMode2d, ColorMaterial};

use crate::app::input::{WeaponFx, WeaponFxKind};
use crate::app::camera::update_camera_transforms;
use crate::app::state::{GameMode, GameState, SimTick, TickAccumulator, controlled_render_pos};
use crate::rendering::isometric::{WORLD_TILE_SIZE, world_position};
use crate::simulation::time::TICKS_PER_SEC;
use crate::simulation::{ItemKind, ProjectileKind, StuckSpear, TILE_SIZE};

use super::textures::{AtlasTexture, TextureAtlases};

// ---------- Эффекты оружия ----------

/// Длительность анимации взмаха лезвия.
const BLADE_DURATION_SECS: f32 = 0.15;
/// Угол, который проходит след за анимацию (радианы, 90°).
const BLADE_SWEEP: f32 = std::f32::consts::FRAC_PI_2;
/// Угловая ширина сектора следа: втрое уже базовой (45°).
const BLADE_SECTOR: f32 = std::f32::consts::PI / 4.0;
/// Радиусы сектора в мировых пикселях: от игрока наружу.
const SWING_INNER_PX: f32 = TILE_SIZE * 0.6;
const SWING_OUTER_PX: f32 = TILE_SIZE * 0.9;
/// Длительность выпада копья: вперёд и обратно.
const THRUST_DURATION_SECS: f32 = 0.25;
/// Насколько далеко копьё выносится вперёд от центра игрока, мировых px.
const THRUST_REACH_PX: f32 = TILE_SIZE * 1.2;
/// Сколько тиков держится текстура лука после выстрела: ровно кулдаун
/// выстрела (15 тиков = 0.75 с при x1), чтобы анимация не пережидала
/// готовность следующего выстрела.
const BOW_SHOT_FX_TICKS: f32 = 15.0;
/// Дополнительный поворот лука относительно направления выстрела:
/// +90° по часовой стрелке (в математической конвенции — минус 90°).
const BOW_EXTRA_ROTATION: f32 = -std::f32::consts::FRAC_PI_2;
/// Размер текстуры копья в анимации выпада, тайлов (вдвое меньше прежнего
/// показа — решение автора).
const THRUST_SPRITE_TILES: f32 = 0.75;
/// Размер текстуры брошенного копья в полёте, тайлов (в ~1.5 раза меньше
/// прежнего показа 1.4).
const THROWN_SPEAR_SPRITE_TILES: f32 = 0.8;
/// Размер текстуры лука относительно тайла (вдвое меньше прежнего показа).
const BOW_SPRITE_TILES: f32 = 0.55;

/// Подъём оружия «в руках» (копьё, лук) над центром игрока:
/// у центра спрайт рисуется в ногах.
pub(crate) const WEAPON_HAND_LIFT: f32 = 6.0;
/// Насколько эффект оружия сдвинут к камере, чтобы перекрыть спрайт игрока.
/// Цвет следа: серо-белый, полупрозрачный (альфа 0.5 в начале взмаха).
const SWING_COLOR: Color = Color::srgba(0.85, 0.85, 0.9, 0.5);
/// Число уровней затухания следа. Взмах длится ~0.15 с (около 9 кадров при
/// 60 FPS), поэтому 8 ступеней визуально почти не отличаются от покадрового
/// затухания, но позволяют не мутировать материал-ассет каждый кадр.
const SWING_FADE_STEPS: usize = 8;

/// Уровень палитры затухания по прогрессу анимации [0, 1].
fn fade_level(progress: f32) -> usize {
    ((progress * SWING_FADE_STEPS as f32) as usize).min(SWING_FADE_STEPS - 1)
}

/// Эффект оружия: живёт по своему таймеру, форма анимации зависит от вида.
#[derive(Component)]
struct WeaponFxEffect {
    age: f32,
    duration: f32,
    kind: WeaponFxKind,
    /// Точка, откуда эффект (центр игрока при применении).
    origin: Vec3,
    /// Направление на прицел (радианы).
    aim_angle: f32,
    /// Для лезвия: угол в начале анимации (прицел минус полдуги).
    start_angle: f32,
    /// Текущий уровень затухания следа (для сплеша лезвия).
    fade: usize,
}

/// Общие ресурсы эффектов: меш сектора строится один раз, материалы затухания
/// создаются один раз и дальше только переключаются.
#[derive(Resource, Default)]
struct SwingFx {
    mesh: Option<Handle<Mesh>>,
    /// Палитра материалов затухания: индекс — уровень прозрачности.
    fade: Vec<Handle<ColorMaterial>>,
}

/// Меш сектора кольца, направленного вдоль +X (анимация поворачивает
/// сущность); вершины — в мировых пикселях относительно центра игрока.
fn build_swing_mesh() -> Mesh {
    const SEGMENTS: usize = 4;
    let half = BLADE_SECTOR * 0.5;
    let mut positions = Vec::with_capacity((SEGMENTS + 1) * 2);
    let mut indices = Vec::with_capacity(SEGMENTS * 6);
    for i in 0..=SEGMENTS {
        let angle = -half + BLADE_SECTOR * i as f32 / SEGMENTS as f32;
        let (sin, cos) = angle.sin_cos();
        positions.push([cos * SWING_INNER_PX, sin * SWING_INNER_PX, 0.0]);
        positions.push([cos * SWING_OUTER_PX, sin * SWING_OUTER_PX, 0.0]);
        if i < SEGMENTS {
            let base = (i * 2) as u32;
            indices.extend([base, base + 1, base + 3, base, base + 3, base + 2]);
        }
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Спавнит эффект по сообщению применения оружия.
fn spawn_weapon_fx(
    mut messages: MessageReader<WeaponFx>,
    state: Res<GameState>,
    mut fx: ResMut<SwingFx>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    atlases: Option<Res<TextureAtlases>>,
    cameras: Query<&Transform, With<Camera2d>>,
    overlay: Query<(Entity, &WeaponFxEffect)>,
    mut commands: Commands,
) {
    let Some(atlases) = atlases else {
        return;
    };
    let Ok(camera_transform) = cameras.single() else {
        return;
    };
    let camera_rotation = camera_transform.rotation;
    // Оверлей (копьё/лук) снимается один раз за кадр.
    let mut overlay_cleared = false;
    for fx_msg in messages.read() {
        let Some(world) = state.world.as_ref() else {
            continue;
        };
        let origin = world_position(world, fx_msg.origin / TILE_SIZE);
        let aim = world_position(world, fx_msg.aim / TILE_SIZE);
        let aim_local = camera_rotation.inverse() * (aim - origin);
        let aim_angle = aim_local.y.atan2(aim_local.x);
        // Предмет поверх игрока (копьё, лук) показывается одним эффектом:
        // новая анимация прерывает предыдущую, иначе при быстрых кликах
        // текстуры плодились бы поверх игрока.
        if !overlay_cleared && matches!(fx_msg.kind, WeaponFxKind::Thrust | WeaponFxKind::Bow) {
            for (entity, effect) in &overlay {
                if matches!(effect.kind, WeaponFxKind::Thrust | WeaponFxKind::Bow) {
                    commands.entity(entity).despawn();
                }
            }
            overlay_cleared = true;
        }
        match fx_msg.kind {
            WeaponFxKind::Blade => {
                // Палитра затухания строится один раз при первом взмахе:
                // дальше материал только переключается, без мутации ассета.
                if fx.fade.is_empty() {
                    fx.fade = (0..SWING_FADE_STEPS)
                        .map(|level| {
                            let remaining = 1.0 - level as f32 / SWING_FADE_STEPS as f32;
                            materials.add(ColorMaterial {
                                color: SWING_COLOR.with_alpha(SWING_COLOR.alpha() * remaining),
                                alpha_mode: AlphaMode2d::Blend,
                                ..default()
                            })
                        })
                        .collect();
                }
                // Меш клонируется только когда он реально нужен.
                let mesh = fx
                    .mesh
                    .get_or_insert_with(|| meshes.add(build_swing_mesh()))
                    .clone();
                let start_angle = aim_angle - BLADE_SWEEP * 0.5;
                commands.spawn((
                    Mesh2d(mesh),
                    MeshMaterial2d(fx.fade[0].clone()),
                    Transform::from_translation(origin + camera_rotation * Vec3::Z * FX_Z_LIFT)
                        .with_rotation(camera_rotation * Quat::from_rotation_z(start_angle)),
                    WeaponFxEffect {
                        age: 0.0,
                        duration: BLADE_DURATION_SECS,
                        kind: WeaponFxKind::Blade,
                        origin,
                        aim_angle,
                        start_angle,
                        fade: 0,
                    },
                ));
            }
            WeaponFxKind::Thrust | WeaponFxKind::Bow => {
                // Текстура оружия от центра игрока, повёрнутая к прицелу;
                // выпад двигается в анимации, лук стоит на месте (следует
                // за игроком). У лука — дополнительный поворот на +90° по
                // часовой и вдвое меньший размер.
                let (kind_texture, size, extra_rotation) = match fx_msg.kind {
                    WeaponFxKind::Thrust => (
                        atlases.item(ItemKind::SpearPrimal),
                        THRUST_SPRITE_TILES,
                        0.0,
                    ),
                    _ => (atlases.item(ItemKind::Bow), BOW_SPRITE_TILES, BOW_EXTRA_ROTATION),
                };
                let rotation = aim_angle - SPRITE_ANGLE_OFFSET + extra_rotation;
                // Оружие хранит поднятый origin: все дальнейшие кадры
                // анимации (выпад, удержание лука) идут от него же.
                let weapon_origin =
                    origin + camera_rotation * (Vec3::Z * FX_Z_LIFT + Vec3::Y * WEAPON_HAND_LIFT);
                commands.spawn((
                    atlas_sprite(&atlases, kind_texture, Vec2::splat(TILE_SIZE * size)),
                    Transform::from_translation(weapon_origin)
                        .with_rotation(camera_rotation * Quat::from_rotation_z(rotation)),
                    WeaponFxEffect {
                        age: 0.0,
                        duration: match fx_msg.kind {
                            WeaponFxKind::Thrust => THRUST_DURATION_SECS,
                            _ => BOW_SHOT_FX_TICKS / TICKS_PER_SEC as f32,
                        },
                        kind: fx_msg.kind,
                        origin: weapon_origin,
                        aim_angle,
                        start_angle: aim_angle,
                        fade: 0,
                    },
                ));
            }
        }
    }
}

/// Анимирует и убирает отжившие эффекты: лезвие — поворот по дуге
/// и растворение (переключением уровня палитры), выпад — вынос копья
/// вперёд (по синусоиде, плавно вперёд и назад); лук — статичная текстура,
/// привязанная к текущей позиции игрока. Трансформы пишутся напрямую, без очереди.
fn update_weapon_fx(
    time: Res<Time>,
    state: Res<GameState>,
    acc: Res<TickAccumulator>,
    fx: Res<SwingFx>,
    cameras: Query<&Transform, With<Camera2d>>,
    mut effects: Query<
        (
            Entity,
            &mut WeaponFxEffect,
            &mut Transform,
            Option<&mut MeshMaterial2d<ColorMaterial>>,
        ),
        Without<Camera2d>,
    >,
    mut commands: Commands,
) {
    if effects.is_empty() {
        return;
    }
    let Ok(camera_transform) = cameras.single() else {
        return;
    };
    let camera_rotation = camera_transform.rotation;
    // Инварианты кадра: одинаковы для всех эффектов.
    let z_lift = camera_rotation * (Vec3::Z * FX_Z_LIFT);
    let hand_lift = camera_rotation * (Vec3::Y * WEAPON_HAND_LIFT);
    // Интерполированная позиция захваченного существа для эффектов,
    // привязанных к нему (лук). Нет захвата — эффекту не к чему
    // привязываться.
    let player_pos = state
        .controlled_entity()
        .filter(|_| state.mode == GameMode::Player)
        .map(|e| controlled_render_pos(e, &acc));
    for (entity, mut effect, mut transform, material) in &mut effects {
        effect.age += time.delta_secs();
        let progress = (effect.age / effect.duration).clamp(0.0, 1.0);
        match effect.kind {
            WeaponFxKind::Blade => {
                let angle = effect.start_angle + BLADE_SWEEP * progress;
                *transform = Transform::from_translation(effect.origin + z_lift)
                    .with_rotation(camera_rotation * Quat::from_rotation_z(angle));
                // Затухание — переключение готового материала палитры, без мутации ассета.
                let level = fade_level(progress);
                if level != effect.fade {
                    effect.fade = level;
                    if let (Some(mut material), Some(handle)) = (material, fx.fade.get(level)) {
                        material.0 = handle.clone();
                    }
                }
            }
            WeaponFxKind::Thrust => {
                // Синусоида: плавный вынос вперёд и такой же возврат назад.
                let offset = (std::f32::consts::PI * progress).sin() * THRUST_REACH_PX;
                let (sin, cos) = effect.aim_angle.sin_cos();
                // origin уже поднят (см. WEAPON_HAND_LIFT при спавне).
                let position = effect.origin + camera_rotation * Vec3::new(cos * offset, sin * offset, 0.0);
                *transform = Transform::from_translation(position).with_rotation(
                    camera_rotation * Quat::from_rotation_z(effect.aim_angle - SPRITE_ANGLE_OFFSET),
                );
            }
            WeaponFxKind::Bow => {
                let Some(p) = player_pos else {
                    // Игрок покинул режим: лук не должен висеть в мире один.
                    commands.entity(entity).despawn();
                    continue;
                };
                let Some(world) = state.world.as_ref() else {
                    continue;
                };
                let position = world_position(world, Vec2::new(p.x, p.y)) + z_lift + hand_lift;
                *transform = Transform::from_translation(position).with_rotation(
                    camera_rotation * Quat::from_rotation_z(
                        effect.aim_angle - SPRITE_ANGLE_OFFSET + BOW_EXTRA_ROTATION,
                    ),
                );
            }
        }
        if progress >= 1.0 {
            commands.entity(entity).despawn();
        }
    }
}

// ---------- Снаряды и воткнутые копья ----------

/// Запись живого спрайта: сущность и номер кадра, в котором её видели.
/// Номер кадра заменяет отдельные `HashSet` видимых id и список отживших:
/// устаревшие записи удаляются одним проходом `sweep_stale`.
#[derive(Clone, Copy)]
struct SpriteEntry {
    entity: Entity,
    seen: u64,
}

/// Убирает записи, не отмеченные в текущем кадре, и деспавнит их сущности.
fn sweep_stale<K: std::hash::Hash + Eq>(
    map: &mut HashMap<K, SpriteEntry>,
    frame: u64,
    commands: &mut Commands,
) {
    map.retain(|_, entry| {
        if entry.seen == frame {
            true
        } else {
            commands.entity(entry.entity).despawn();
            false
        }
    });
}

/// Соответствие «id снаряда симуляции → Bevy-сущность».
#[derive(Resource, Default)]
struct ProjectileSprites {
    map: HashMap<u64, SpriteEntry>,
    /// Номер текущего кадра системы (для `sweep_stale`).
    frame: u64,
}

/// Размер текстуры стрелы в полёте, тайлов: та же текстура, что у предмета.
const ARROW_SPRITE_TILES: f32 = 0.5;
/// Какую долю высоты полёта показывать как мировую высоту снаряда.
const HEIGHT_LIFT: f32 = 0.75;

/// Оружейные текстуры (копьё, лук, стрела) нарисованы направленными
/// вверх-вправо (≈45°); поправка выравнивает рисунок вдоль направления
/// атаки/полёта.
const SPRITE_ANGLE_OFFSET: f32 = std::f32::consts::FRAC_PI_4;
/// Смещение к камере в мировом пространстве, чтобы эффект перекрывал спрайт.
pub(crate) const FX_Z_LIFT: f32 = 0.1;

/// Спрайты воткнутых копьёв: соответствие «копьё → Bevy-сущность». Ключ —
/// битовое представление параметров копья (позиция, угол, отвесность):
/// у `StuckSpear` в симуляции нет стабильного id (список пересобирается
/// `swap_remove` при подборе), а побитово одинаковые копья визуально
/// совпадают — один спрайт честно рисует их оба. Спрайт и трансформ
/// создаются один раз; трансформ переписывается только при смене вращения
/// камеры и при возвращении копья в кадр.
#[derive(Resource, Default)]
struct StuckSpearSprites {
    map: HashMap<StuckSpearKey, SpriteEntry>,
    /// Номер текущего кадра системы (для `sweep_stale`).
    frame: u64,
    /// Вращение камеры, для которого записаны трансформы спрайтов.
    rotation: Quat,
}

/// Ключ спрайта копья: биты позиции, курса, наклона и высоты поверхности.
type StuckSpearKey = [u32; 5];

/// Битовый ключ копья (позиция, угол падения, отвесность, высота поверхности).
fn spear_key(spear: &StuckSpear, surface_z: f32) -> StuckSpearKey {
    [
        spear.pos.x.to_bits(),
        spear.pos.y.to_bits(),
        spear.heading.to_bits(),
        spear.pitch.to_bits(),
        surface_z.to_bits(),
    ]
}

/// Трансформ копья: мир, экранный курс и сдвиг к камере.
fn spear_transform(
    spear: &StuckSpear,
    world_pos: Vec3,
    camera_rotation: Quat,
    inv_rotation: Quat,
    z_lift: Vec3,
) -> Transform {
    let heading_vector = inv_rotation * Vec3::new(spear.heading.cos(), spear.heading.sin(), 0.0);
    let screen_heading = heading_vector.y.atan2(heading_vector.x);
    Transform::from_translation(world_pos + z_lift)
        .with_rotation(camera_rotation * Quat::from_rotation_z(screen_heading - SPRITE_ANGLE_OFFSET))
}

/// Обновляет спрайты снарядов: создаёт для видимых, двигает по позиции
/// и высоте, убирает закончившие полёт. Стрела и копьё — спрайты из атласа,
/// повёрнутые по направлению полёта.
fn update_projectile_sprites(
    mut commands: Commands,
    state: Res<GameState>,
    cameras: Query<(&Camera, &Transform, &Projection), With<Camera2d>>,
    mut transforms: Query<&mut Transform, Without<Camera2d>>,
    atlases: Option<Res<TextureAtlases>>,
    mut sprites: ResMut<ProjectileSprites>,
) {
    sprites.frame = sprites.frame.wrapping_add(1);
    let frame = sprites.frame;
    let Some(world) = state.world.as_ref() else {
        for (_, entry) in sprites.map.drain() {
            commands.entity(entry.entity).despawn();
        }
        return;
    };
    let Some(atlases) = atlases else {
        return;
    };
    let Ok((camera, camera_transform, projection)) = cameras.single() else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let Some(viewport_size) = camera.logical_viewport_size() else {
        return;
    };
    let camera_global = GlobalTransform::from(*camera_transform);
    let camera_rotation = camera_transform.rotation;
    // Инварианты кадра: одинаковы для всех снарядов.
    let inv_rotation = camera_rotation.inverse();
    let up = camera_rotation * Vec3::Y;
    let z_lift = camera_rotation * (Vec3::Z * FX_Z_LIFT);
    let margin = 2.0 * TILE_SIZE / ortho.scale;

    for projectile in &world.projectiles {
        let pos = projectile.pos();
        let mut world_pos = world_position(world, Vec2::new(pos.x, pos.y));
        // Снаряды, выпускаемые «из рук» (стрела, брошенное копьё), стартуют
        // с высоты рук: подъём затухает к посадке, точка падения — земля.
        // Высота дуги измеряется в тайлах, а подъём из рук — в мировых
        // пикселях, поэтому он добавляется вдоль локального «вверх» камеры —
        // ровно так же, как позиционируется текстура оружия.
        let hand_lift = match projectile.kind {
            ProjectileKind::Arrow | ProjectileKind::ThrownSpear => {
                WEAPON_HAND_LIFT * (1.0 - projectile.t)
            }
        };
        world_pos.z += projectile.height() * WORLD_TILE_SIZE * HEIGHT_LIFT;
        world_pos += up * hand_lift;
        let Ok(viewport_pos) = camera.world_to_viewport(&camera_global, world_pos) else {
            continue;
        };
        if viewport_pos.x < -margin
            || viewport_pos.x > viewport_size.x + margin
            || viewport_pos.y < -margin
            || viewport_pos.y > viewport_size.y + margin
        {
            continue;
        }
        let heading = projectile.heading();
        let heading_vector = inv_rotation * Vec3::new(heading.cos(), heading.sin(), 0.0);
        let screen_heading = heading_vector.y.atan2(heading_vector.x);
        let transform = Transform::from_translation(world_pos + z_lift).with_rotation(
            camera_rotation * Quat::from_rotation_z(screen_heading - SPRITE_ANGLE_OFFSET),
        );
        // Существующему спрайту обновляется только трансформа: тип снаряда
        // у id не меняется, поэтому `Sprite` создаётся один раз при спавне.
        if let Some(entry) = sprites.map.get_mut(&projectile.id) {
            entry.seen = frame;
            if let Ok(mut existing) = transforms.get_mut(entry.entity) {
                *existing = transform;
                continue;
            }
            // Сущность потерялась — пересоздадим.
        }

        // Новый снаряд (или потерянная сущность): спрайт создаётся один раз.
        let (texture, size_tiles) = match projectile.kind {
            ProjectileKind::Arrow => (atlases.item(ItemKind::Arrow), ARROW_SPRITE_TILES),
            ProjectileKind::ThrownSpear => (
                atlases.item(ItemKind::SpearPrimal),
                THROWN_SPEAR_SPRITE_TILES,
            ),
        };
        let sprite = atlas_sprite(&atlases, texture, Vec2::splat(TILE_SIZE * size_tiles));
        let entity = commands.spawn((sprite, transform)).id();
        sprites
            .map
            .insert(projectile.id, SpriteEntry { entity, seen: frame });
    }

    sweep_stale(&mut sprites.map, frame, &mut commands);
}

/// Обновляет спрайты воткнутых копьёв инкрементально: копья стоят на месте
/// от падения до подбора, поэтому спрайт и трансформ создаются только для
/// новых копий, а существующие переписываются лишь при смене вращения камеры
/// (или возвращении копья в кадр). Исчезнувшие записи убираются один раз
/// за кадр без промежуточных коллекций.
fn update_stuck_spear_sprites(
    mut commands: Commands,
    state: Res<GameState>,
    cameras: Query<(&Camera, &Transform, &Projection), With<Camera2d>>,
    mut transforms: Query<&mut Transform, Without<Camera2d>>,
    atlases: Option<Res<TextureAtlases>>,
    mut sprites: ResMut<StuckSpearSprites>,
) {
    sprites.frame = sprites.frame.wrapping_add(1);
    let frame = sprites.frame;
    let Some(world) = state.world.as_ref() else {
        for (_, entry) in sprites.map.drain() {
            commands.entity(entry.entity).despawn();
        }
        return;
    };
    let Some(atlases) = atlases else {
        return;
    };
    let Ok((camera, camera_transform, projection)) = cameras.single() else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let Some(viewport_size) = camera.logical_viewport_size() else {
        return;
    };
    let camera_global = GlobalTransform::from(*camera_transform);
    let camera_rotation = camera_transform.rotation;
    let rotation_changed = camera_rotation != sprites.rotation;
    sprites.rotation = camera_rotation;
    let inv_rotation = camera_rotation.inverse();
    let z_lift = camera_rotation * (Vec3::Z * FX_Z_LIFT);
    // Тот же масштаб, что у снарядов: иначе культинг зависит от зума.
    let margin = 2.0 * TILE_SIZE / ortho.scale;

    for spear in &world.stuck_spears {
        let world_pos = world_position(world, Vec2::new(spear.pos.x, spear.pos.y));
        let Ok(viewport_pos) = camera.world_to_viewport(&camera_global, world_pos) else {
            continue;
        };
        if viewport_pos.x < -margin
            || viewport_pos.x > viewport_size.x + margin
            || viewport_pos.y < -margin
            || viewport_pos.y > viewport_size.y + margin
        {
            continue;
        }
        let key = spear_key(spear, world_pos.z);
        let mut respawn = false;
        if let Some(entry) = sprites.map.get_mut(&key) {
            // Побитовый дубль (второе копьё ровно на том же месте).
            if entry.seen == frame {
                continue;
            }
            // Копьё было вне кадра в прошлом кадре — его трансформ мог
            // устареть, если камера успела повернуться, пока оно было скрыто.
            let was_visible = entry.seen == frame.wrapping_sub(1);
            entry.seen = frame;
            if rotation_changed || !was_visible {
                match transforms.get_mut(entry.entity) {
                    Ok(mut existing) => {
                        *existing = spear_transform(spear, world_pos, camera_rotation, inv_rotation, z_lift);
                    }
                    Err(_) => respawn = true,
                }
            }
            if !respawn {
                continue;
            }
        }
        // Новое копьё (или потерянная сущность): спрайт создаётся один раз.
        // Воткнувшееся копьё смотрит туда, куда летело; наклон входа
        // показан лёгким «укорачиванием» спрайта: чем отвеснее падение,
        // тем короче видимая проекция.
        let steep = (spear.pitch / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
        let sprite = atlas_sprite(
            &atlases,
            atlases.item(ItemKind::SpearPrimal),
            Vec2::splat(TILE_SIZE * (1.0 - steep * 0.35)),
        );
        let transform = spear_transform(spear, world_pos, camera_rotation, inv_rotation, z_lift);
        let entity = commands.spawn((sprite, transform)).id();
        sprites
            .map
            .insert(key, SpriteEntry { entity, seen: frame });
    }

    sweep_stale(&mut sprites.map, frame, &mut commands);
}

/// 2D-спрайт из атласа: изображение атласа + его секция.
fn atlas_sprite(atlases: &TextureAtlases, texture: AtlasTexture, size: Vec2) -> Sprite {
    Sprite {
        image: atlases.image(texture).clone(),
        texture_atlas: Some(TextureAtlas {
            layout: atlases.layout(texture).clone(),
            index: texture.index as usize,
        }),
        custom_size: Some(size),
        ..default()
    }
}

/// Единичный квадрат с центром в нуле (для лески и прочих линий).
pub(crate) fn unit_quad_mesh() -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-0.5_f32, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
    );
    mesh.insert_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
    mesh
}

/// Плагин боевых визуализаций.
pub struct CombatFxPlugin;

impl Plugin for CombatFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SwingFx>()
            .init_resource::<ProjectileSprites>()
            .init_resource::<StuckSpearSprites>()
            .add_systems(
                Update,
                (spawn_weapon_fx, update_weapon_fx)
                    .chain()
                    .after(update_camera_transforms),
            )
            .add_systems(
                Update,
                (update_projectile_sprites, update_stuck_spear_sprites)
                    .after(SimTick)
                    .after(update_camera_transforms),
            );
    }
}
