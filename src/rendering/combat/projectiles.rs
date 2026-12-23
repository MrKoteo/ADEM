//! Спрайты снарядов в полёте и воткнутых копий.

use super::*;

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
pub(super) struct ProjectileSprites {
    map: HashMap<u64, SpriteEntry>,
    /// Номер текущего кадра системы (для `sweep_stale`).
    frame: u64,
}

/// Размер текстуры стрелы в полёте, тайлов: та же текстура, что у предмета.
const ARROW_SPRITE_TILES: f32 = 0.5;
/// Размер текстуры брошенного копья в полёте, тайлов (в ~1.5 раза меньше
/// прежнего показа 1.4).
const THROWN_SPEAR_SPRITE_TILES: f32 = 0.8;
/// Какую долю высоты полёта показывать как мировую высоту снаряда.
const HEIGHT_LIFT: f32 = 0.75;

/// Оружейные текстуры (копьё, лук, стрела) нарисованы направленными
/// вверх-вправо (≈45°); поправка выравнивает рисунок вдоль направления
/// атаки/полёта.
pub(super) const SPRITE_ANGLE_OFFSET: f32 = std::f32::consts::FRAC_PI_4;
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
pub(super) struct StuckSpearSprites {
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
pub(super) fn update_projectile_sprites(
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
    let camera_rotation = camera_transform.rotation;
    // Инварианты кадра: одинаковы для всех снарядов.
    let inv_rotation = camera_rotation.inverse();
    let up = camera_rotation * Vec3::Y;
    let z_lift = camera_rotation * (Vec3::Z * FX_Z_LIFT);
    // Тот же ортографический отсекатель, что у спрайтов: без матрицы
    // world_to_viewport и с запасом в мировых единицах.
    let cull = crate::rendering::sprites::OrthoCull::new(camera_transform, ortho, viewport_size, 2.0 * TILE_SIZE);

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
        if !cull.contains(world_pos) {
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
pub(super) fn update_stuck_spear_sprites(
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
    let camera_rotation = camera_transform.rotation;
    let rotation_changed = camera_rotation != sprites.rotation;
    sprites.rotation = camera_rotation;
    let inv_rotation = camera_rotation.inverse();
    let z_lift = camera_rotation * (Vec3::Z * FX_Z_LIFT);
    // Тот же отсекатель, что у снарядов и спрайтов.
    let cull = crate::rendering::sprites::OrthoCull::new(camera_transform, ortho, viewport_size, 2.0 * TILE_SIZE);

    for spear in &world.stuck_spears {
        let world_pos = world_position(world, Vec2::new(spear.pos.x, spear.pos.y));
        if !cull.contains(world_pos) {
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
pub(super) fn atlas_sprite(atlases: &TextureAtlases, texture: AtlasTexture, size: Vec2) -> Sprite {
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
