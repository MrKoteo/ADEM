//! Спрайты существ и дропа, их трансформы и счётчики количеств.

use super::*;

/// Метка динамического спрайта существа (животного, человека).
#[derive(Component)]
pub(crate) struct EntitySprite;

/// Метка счётчика количества у лежащего предмета. Видимость пересчитывается
/// каждый кадр по зуму: на крупном LOD текста нет, а внутри LOD 0 он
/// скрывается, когда становится мельче `ITEM_COUNT_MIN_SCREEN_PX`.
#[derive(Component)]
pub(crate) struct ItemCountLabel;

/// Состояние спрайта одного видимого существа. Все поля живут и умирают
/// вместе: одна запись вместо согласованных `map`/`textures`/`transforms`
/// и отдельных карт `HurtFlashes` избавляет от шести хэш-поисков на
/// существо за кадр и держит данные рядом в памяти.
struct SpriteState {
    /// Bevy-сущность спрайта.
    entity: Entity,
    /// Текстура текущего материала: меняется только со сменой состояния/
    /// кадра анимации, поэтому `MeshMaterial3d` пере-инсертится лишь тогда.
    texture: AtlasTexture,
    /// Последний применённый к Bevy-сущности трансформ: стоящие/лежащие
    /// существа не двигаются, и не нужно выполнять лишнюю работу.
    transform: Transform,
    /// HP на прошлом кадре — для детекта удара.
    prev_hp: f32,
    /// Остаток подсветки урона; `<= 0.0` — вспышки нет.
    hurt_timer: f32,
    /// Существо было видно в текущем кадре (сбрасывается в `retain`).
    seen: bool,
}

/// Соответствие «id существа симуляции → состояние его спрайта».
/// Спрайты создаются только для видимых существ и удаляются, когда
/// существо уходит с экрана.
#[derive(Resource, Default)]
pub(crate) struct EntitySprites {
    map: HashMap<u64, SpriteState>,
}

/// Состояние спрайта одной item-сущности дропа: сама Bevy-сущность,
/// последняя позиция (тайл-координаты) для детекта движения и флаг
/// «предмет виден в текущем кадре».
struct ItemSpriteState {
    entity: Entity,
    last_pos: [f32; 2],
    last_height: f32,
    seen: bool,
}

/// Соответствие «id item-сущности дропа → состояние её спрайта».
/// Лежащий дроп статичен, брошенный летит — позиция спрайта обновляется
/// при изменении координат сущности.
#[derive(Resource, Default)]
pub(crate) struct ItemEntitySprites {
    map: HashMap<u64, ItemSpriteState>,
}

/// Сколько секунд после удара существо подсвечивается красным.
const HURT_FLASH_SECS: f32 = 0.33;
/// Подсветка урона: красноватый оттенок самой текстуры. Отдельный
/// полупрозрачный overlay не нужен — меняется материал того же спрайта.
pub(super) const HURT_TINT: Color = Color::linear_rgba(1.0, 0.4, 0.4, 1.0);

/// Размер спрайта волка в пикселях мира. Текстура 128×128, но рисунок
/// занимает её центр (тело — около 1/3 кадра), поэтому два тайла дают
/// зверя длиной примерно в тайл, сопоставимо с игроком.
pub(crate) const WOLF_SPRITE_PX: f32 = TILE_SIZE * 2.0;

/// Размер спрайта кролика в пикселях мира. Текстура 128×128, но рисунок
/// заметно меньше волчьего (~25×24 px): при кваде в два тайла кролик
/// выглядит примерно вдвое уже волка.
pub(crate) const RABBIT_SPRITE_PX: f32 = TILE_SIZE * 2.0;

/// Размер спрайта игрока в пикселях мира (текстура 256×256 масштабируется
/// до тайла; объекты масштабируются отдельно — см. `object_sprite_size`).
const PLAYER_SPRITE_PX: f32 = TILE_SIZE;

/// Условная высота счётчика лежащих предметов: логический кегль 40 ×
/// масштаб 0.1 даёт высоту цифр в мировых пикселях.
pub(super) const ITEM_COUNT_FONT_SIZE: f32 = 40.0;
pub(super) const ITEM_COUNT_SCALE: f32 = 0.1;

/// Номинальная высота счётчика в пикселях мира.
const ITEM_COUNT_WORLD_PX: f32 = ITEM_COUNT_FONT_SIZE * ITEM_COUNT_SCALE;

/// Минимальный размер счётчика на экране, px. Мельче — это уже мыльный
/// пиксель, текст не показывается (и не спавнится на крупных LOD).
const ITEM_COUNT_MIN_SCREEN_PX: f32 = 4.0;

/// Включает рендерные указатели существ и дропа. Система живёт только в
/// рендер-плагине: без GUI индексы не создаются.
pub(crate) fn ensure_render_indices(mut state: ResMut<GameState>) {
    if let Some(world) = state.world.as_mut() {
        world.enable_render_indices();
    }
}

/// Синхронизирует спрайты item-сущностей дропа с `world.item_entities`:
/// новый дроп — спрайт, подбор/исчезновение — снятие спрайта. Лежащий
/// предмет статичен, брошенный летит — позиция спрайта обновляется при
/// изменении координат сущности.
pub(crate) fn update_item_entity_sprites(
    mut commands: Commands,
    state: Res<GameState>,
    atlases: Option<Res<TextureAtlases>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sprite_assets: ResMut<WorldSpriteAssets>,
    mut sprites: ResMut<ItemEntitySprites>,
    camera: Query<(&Camera, &Transform, &Projection), (With<Camera2d>, Without<EntitySprite>)>,
    mut sprite_transforms: Query<&mut Transform, With<EntitySprite>>,
) {
    let Some(world) = state.world.as_ref() else {
        // Во время фонового сохранения мир временно в потоке: спрайты не
        // снимаем, они продолжают показывать замороженный кадр.
        if state.saving {
            return;
        }
        for (_, sprite) in sprites.map.drain() {
            commands.entity(sprite.entity).despawn();
        }
        return;
    };
    let Some(atlases) = atlases else {
        return;
    };
    let Ok((camera, camera_transform, projection)) = camera.single() else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let Some(viewport_size) = camera.logical_viewport_size() else {
        return;
    };
    let margin_world = TILE_SIZE * 2.0;
    // Спрайты создаются только для видимых предметов: дроп может лежать
    // в любом месте мира, и Bevy-сущность на каждый предмет не нужна.
    // Сначала обходим только чанки рядом с камерой через рендерный индекс,
    // затем грубо отсекаем по земле и точно — по осям ортокамеры.
    let cull = GroundCull::new(camera_transform, ortho, viewport_size, margin_world);
    let exact = OrthoCull::new(camera_transform, ortho, viewport_size, margin_world);
    let (min_cx, max_cx, min_cy, max_cy) = cull.chunk_range(world.chunks_per_side as i32);
    let camera_up = camera_transform.rotation * Vec3::Y;
    let height = TILE_SIZE * 0.3;
    world.for_each_render_item_in_chunks(min_cx, max_cx, min_cy, max_cy, |entity| {
        let ground = Vec2::new(entity.pos.x, entity.pos.y) * WORLD_TILE_SIZE;
        if !cull.contains(ground) {
            return;
        }
        let item_world = world_position(world, Vec2::new(entity.pos.x, entity.pos.y));
        if !exact.contains(item_world) {
            return;
        }
        let pos_xy = [entity.pos.x, entity.pos.y];
        let terrain_height = item_world.z;
        if let Some(sprite) = sprites.map.get_mut(&entity.id) {
            sprite.seen = true;
            // Лежащий предмет не двигается; летящий — обновляем позицию
            // спрайта (интерполяция не нужна: шаг тика и так плавный).
            // Изменение высоты тайла тоже поднимает/опускает спрайт.
            let moved = (sprite.last_pos[0] - pos_xy[0]).abs() > 1e-4
                || (sprite.last_pos[1] - pos_xy[1]).abs() > 1e-4;
            let height_changed = (sprite.last_height - terrain_height).abs() > 1e-4;
            if moved || height_changed {
                if let Ok(mut transform) = sprite_transforms.get_mut(sprite.entity) {
                    transform.translation = item_world + camera_up * height;
                }
                sprite.last_pos = pos_xy;
                sprite.last_height = terrain_height;
            }
            return;
        }
        let texture = atlases.item(entity.stack.kind);
        let mesh = sprite_mesh(&atlases, texture, &mut meshes, &mut sprite_assets);
        let material = world_sprite_material(&atlases, texture, false, &mut sprite_assets, &mut materials);
        let size = Vec2::splat(TILE_SIZE * 0.5 * GROUND_ITEM_SCALE);
        let mut transform = Transform::from_translation(item_world + camera_up * height)
            .with_rotation(camera_transform.rotation);
        transform.scale = Vec3::new(size.x, size.y, 1.0);
        let bevy_entity = commands
            .spawn((Mesh3d(mesh), MeshMaterial3d(material), transform, EntitySprite))
            .id();
        sprites.map.insert(
            entity.id,
            ItemSpriteState {
                entity: bevy_entity,
                last_pos: pos_xy,
                last_height: terrain_height,
                seen: true,
            },
        );
    });
    // Подобранные/исчезнувшие/ушедшие с экрана предметы снимаются в том же
    // кадре; `seen` сбрасывается у переживших кадр записей.
    sprites.map.retain(|_, sprite| {
        if std::mem::take(&mut sprite.seen) {
            return true;
        }
        commands.entity(sprite.entity).despawn();
        false
    });
}

/// Обновляет спрайты животных: создаёт их для видимых существ, двигает
/// интерполяцией между тиками, меняет текстуру по состоянию и кадру
/// анимации, зеркалит при взгляде влево. Невидимые существа не держат
/// Bevy-сущностей — рендер читает только видимую область.
pub(crate) fn update_entity_sprites(
    mut commands: Commands,
    state: Res<GameState>,
    acc: Res<TickAccumulator>,
    time: Res<Time>,
    atlases: Option<Res<TextureAtlases>>,
    visuals: Res<EntitySpriteVisuals>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sprite_assets: ResMut<WorldSpriteAssets>,
    mut sprites: ResMut<EntitySprites>,
    camera: Query<(&Camera, &Transform, &Projection), With<Camera2d>>,
    mut transforms: Query<&mut Transform, Without<Camera2d>>,
    mut mesh_handles: Query<&mut Mesh3d>,
    mut material_handles: Query<&mut MeshMaterial3d<StandardMaterial>>,
) {
    let Some(world) = state.world.as_ref() else {
        if state.saving {
            return;
        }
        for (_, sprite) in sprites.map.drain() {
            commands.entity(sprite.entity).despawn();
        }
        return;
    };
    let Some(atlases) = atlases else {
        return;
    };
    let Ok((camera, camera_transform, projection)) = camera.single() else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let Some(viewport_size) = camera.logical_viewport_size() else {
        return;
    };
    let margin_world = WOLF_SPRITE_PX;
    let camera_up = camera_transform.rotation * Vec3::Y;

    // Таймеры вспышек урона гаснут по реальному времени.
    let delta = time.delta_secs();

    // Три ступени отсечения: только чанки рядом с камерой (рендерный
    // индекс), грубая проекция земли, затем точная ортографическая проверка
    // без матрицы `world_to_viewport`.
    let cull = GroundCull::new(camera_transform, ortho, viewport_size, margin_world);
    let exact = OrthoCull::new(camera_transform, ortho, viewport_size, margin_world);
    let (min_cx, max_cx, min_cy, max_cy) = cull.chunk_range(world.chunks_per_side as i32);
    world.for_each_render_entity_in_chunks(min_cx, max_cx, min_cy, max_cy, |entity| {
        let pos = interpolate_pos(entity.prev_pos, entity.pos, &acc);
        let ground = Vec2::new(pos.x, pos.y) * WORLD_TILE_SIZE;
        if !cull.contains(ground) {
            return;
        }
        let world_pos = world_position(world, Vec2::new(pos.x, pos.y));
        if !exact.contains(world_pos) {
            return;
        }
        // Человек в шалаше визуально «ушёл внутрь»: Bevy-сущность спрайта не создаётся (и удаляется, если была).
        if entity.is_inside_building(world) {
            return;
        }
        let texture = atlases.entity(entity);
        let transform = entity_transform(
            world_pos,
            camera_transform.rotation,
            camera_up,
            entity_sprite_size(entity.kind),
            visuals.bottom_offset(texture),
            entity.facing == Facing::Left,
        );
        let Some(sprite) = sprites.map.get_mut(&entity.id) else {
            // Новое видимое существо: спрайт создаётся с текущими текстурой и трансформом.
            let mesh = sprite_mesh(&atlases, texture, &mut meshes, &mut sprite_assets);
            let material = world_sprite_material(
                &atlases,
                texture,
                false,
                &mut sprite_assets,
                &mut materials,
            );
            let bevy_entity = commands
                .spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material),
                    transform,
                    EntitySprite,
                ))
                .id();
            sprites.map.insert(
                entity.id,
                SpriteState {
                    entity: bevy_entity,
                    texture,
                    transform,
                    prev_hp: entity.hp,
                    hurt_timer: 0.0,
                    seen: true,
                },
            );
            return;
        };

        sprite.seen = true;
        let was_hurt = sprite.hurt_timer > 0.0;
        // Таймер гаснет до детекта удара — как прежний `retain` перед циклом.
        if sprite.hurt_timer > 0.0 {
            sprite.hurt_timer -= delta;
        }
        // Детект удара: HP стало меньше, чем на прошлом кадре — вспышка.
        if entity.hp < sprite.prev_hp {
            sprite.hurt_timer = HURT_FLASH_SECS;
        }
        sprite.prev_hp = entity.hp;

        let hurt = sprite.hurt_timer > 0.0;
        // Статичные (стоящие/лежащие) существа не двигаются: сравниваем
        // готовый трансформ с прошлым кадром и не трогаем Transform, если
        // ничего не изменилось. При тысячах существ это снимает
        // переинсёрт компонента и лишние change-detection лучи каждый кадр.
        let texture_changed = sprite.texture != texture;
        let transform_changed = !same_transform(&sprite.transform, &transform);
        // Материал зависит от атласа и вспышки урона (UV запечены в меш).
        // Подсветка меняет материал того же спрайта, без отдельной сущности.
        let material_changed = (texture_changed && sprite.texture.kind != texture.kind) || was_hurt != hurt;

        // Пишем компоненты через `Query`, а не через очередь `Commands`: для
        // тысяч существ поиск сущности/архетипа на каждый `insert` заметен,
        // а меш нужен только при смене текстуры.
        if texture_changed {
            let mesh = sprite_mesh(&atlases, texture, &mut meshes, &mut sprite_assets);
            if let Ok(mut current) = mesh_handles.get_mut(sprite.entity) {
                current.0 = mesh;
            }
            sprite.texture = texture;
        }
        if material_changed {
            let material = world_sprite_material(
                &atlases,
                texture,
                hurt,
                &mut sprite_assets,
                &mut materials,
            );
            if let Ok(mut current) = material_handles.get_mut(sprite.entity) {
                current.0 = material;
            }
        }
        if transform_changed {
            if let Ok(mut current) = transforms.get_mut(sprite.entity) {
                *current = transform;
            }
            sprite.transform = transform;
        }
    });
    // Невидимые существа (ушли с экрана или умерли) удаляются вместе со
    // спрайтом. `seen` сбрасывается у переживших кадр записей.
    sprites.map.retain(|_, sprite| {
        if std::mem::take(&mut sprite.seen) {
            return true;
        }
        commands.entity(sprite.entity).despawn();
        false
    });
}

/// Совпадают ли трансформы спрайта (точное сравнение): у статичных существ
/// все три компонента получаются из тех же входных данных бит-в-бит.
pub(super) fn same_transform(a: &Transform, b: &Transform) -> bool {
    a.translation == b.translation && a.rotation == b.rotation && a.scale == b.scale
}

/// Спрайт существа развёрнут к камере и стоит на поверхности тайла.
/// `location` — уже спроецированная мировая позиция существа, `camera_up` —
/// направление «вверх по экрану»: оба считаются один раз на кадр/цикл, чтобы
/// не повторять `world_position` и поворот камеры на каждое существо.
/// `bottom_offset` опускает квадрат, если у текстуры снизу прозрачная
/// полоса (видимые пиксели должны касаться земли).
pub(super) fn entity_transform(
    location: Vec3,
    camera_rotation: Quat,
    camera_up: Vec3,
    size: Vec2,
    bottom_offset: f32,
    flip_x: bool,
) -> Transform {
    let mut transform = Transform::from_translation(
        location + camera_up * (size.y * (0.5 - bottom_offset)),
    )
    .with_rotation(camera_rotation);
    transform.scale = Vec3::new(if flip_x { -size.x } else { size.x }, size.y, 1.0);
    transform
}

/// Размер спрайта существа в пикселях мира.
pub(crate) fn entity_sprite_size(kind: EntityKind) -> Vec2 {
    match kind {
        EntityKind::Wolf => Vec2::splat(WOLF_SPRITE_PX),
        EntityKind::Human => Vec2::splat(PLAYER_SPRITE_PX),
        EntityKind::Rabbit => Vec2::splat(RABBIT_SPRITE_PX),
    }
}

/// Нужно ли рисовать счётчики лежащих предметов при данном масштабе камеры:
/// только на LOD 0 и только если на экране текст не мельче
/// `ITEM_COUNT_MIN_SCREEN_PX`. На крупных LOD текст не показывается вовсе.
pub(crate) fn item_counts_visible(scale: f32) -> bool {
    lod_for_scale(scale) == 0 && ITEM_COUNT_WORLD_PX / scale >= ITEM_COUNT_MIN_SCREEN_PX
}

pub(crate) fn update_item_count_labels(
    cameras: Query<&Projection, With<Camera2d>>,
    mut labels: Query<&mut Visibility, With<ItemCountLabel>>,
    mut previous: Local<Option<bool>>,
) {
    let Ok(projection) = cameras.single() else {
        return;
    };
    let Projection::Orthographic(orthographic) = projection else {
        return;
    };
    let visible = item_counts_visible(orthographic.scale);
    // Новые счётчики создаются с актуальной видимостью, поэтому обходить
    // всех детей блоков нужно только при переходе через порог зума.
    if *previous == Some(visible) {
        return;
    }
    *previous = Some(visible);
    let visibility = if visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for mut label in &mut labels {
        // `set_if_neq` не ставит `Changed<Visibility>`, если значение прежнее.
        label.set_if_neq(visibility);
    }
}
