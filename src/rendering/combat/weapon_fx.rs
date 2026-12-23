//! Эффекты оружия: след взмаха лезвия, выпад копья и лук после выстрела.

use super::*;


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
pub(super) struct WeaponFxEffect {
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
pub(super) struct SwingFx {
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
pub(super) fn spawn_weapon_fx(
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
pub(super) fn update_weapon_fx(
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
