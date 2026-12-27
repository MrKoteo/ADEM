//! Динамические спрайты трясущихся деревьев и контуры выделения.

use super::*;

/// Метка динамического спрайта трясущегося дерева.
#[derive(Component)]
pub(crate) struct ShakingTreeSprite;

/// Динамический спрайт одного трясущегося дерева: на время тряски дерево
/// исключено из статического батча блока, поэтому двигается только его `Transform`.
struct ShakingTree {
    entity: Entity,
    transform: Transform,
}

/// Активные динамические спрайты трясущихся деревьев.
#[derive(Resource, Default)]
pub(crate) struct ShakingTreeSprites {
    active: HashMap<TilePos, ShakingTree>,
}

/// Состояние контура одного существа: Bevy-сущность квадрата, текстура,
/// из которой собран материал силуэта, и последний применённый трансформ.
struct OutlineState {
    entity: Entity,
    /// Смена состояния/кадра анимации меняет текстуру спрайта — без
    /// трекинга силуэт оставался бы от прежнего состояния и
    /// рассинхронизировался с целью.
    texture: AtlasTexture,
    /// Последний записанный в Bevy трансформ: статичные существа не
    /// должны каждый кадр помечать `Transform` изменённым.
    transform: Transform,
}

/// Контур выделения существа в редакторе (белая рамка): соответствие
/// «id существа → состояние квадрата-контура». Контуры живут, пока
/// сущность подсвечена (`EditorSelection`) и видна.
#[derive(Resource, Default)]
pub(crate) struct SelectionOutlines {
    map: HashMap<u64, OutlineState>,
}

/// Толщина белого контура выделения в мировых пикселях (с каждой стороны).
/// Одна для всех существ: кольцо одинаково выглядит на одном зуме независимо
/// от плотности пикселей текстуры.
pub(crate) const OUTLINE_THICKNESS_PX: f32 = 0.33;

/// Синхронизирует динамические спрайты трясущихся деревьев с
/// `WorldSpriteAssets::tree_shake`. Статический декор пересобирается только
/// при старте/финише тряски (см. `update_tree_shakes`), а здесь на каждом
/// тике меняется лишь `Transform` одного квада.
pub(crate) fn update_shaking_trees(
    mut commands: Commands,
    state: Res<GameState>,
    atlases: Option<Res<TextureAtlases>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sprite_assets: ResMut<WorldSpriteAssets>,
    mut shaking: ResMut<ShakingTreeSprites>,
    camera: Query<&Transform, With<Camera2d>>,
    mut transforms: Query<&mut Transform, (With<ShakingTreeSprite>, Without<Camera2d>)>,
) {
    let Some(world) = state.world.as_ref() else {
        if state.saving {
            return;
        }
        for (_, tree) in shaking.active.drain() {
            commands.entity(tree.entity).despawn();
        }
        return;
    };
    let Some(atlases) = atlases else {
        return;
    };
    let Ok(camera_transform) = camera.single() else {
        return;
    };
    let camera_rotation = camera_transform.rotation;

    // Деревья, тряска которых закончилась или которые срубили.
    let stale: Vec<TilePos> = shaking
        .active
        .keys()
        .copied()
        .filter(|pos| !sprite_assets.is_tree_shaking(*pos))
        .collect();
    for pos in stale {
        if let Some(tree) = shaking.active.remove(&pos) {
            commands.entity(tree.entity).despawn();
        }
    }

    let tiles: Vec<TilePos> = sprite_assets.shaking_tiles().collect();
    if tiles.is_empty() {
        return;
    }
    let offsets = sprite_assets.decor_offsets(camera_rotation);
    let camera_up = camera_rotation * Vec3::Y;
    for tile in tiles {
        let Some(obj) = world.object_at(tile) else {
            if let Some(tree) = shaking.active.remove(&tile) {
                commands.entity(tree.entity).despawn();
            }
            continue;
        };
        if !matches!(obj.kind, ObjectKind::Tree | ObjectKind::AppleTree) {
            if let Some(tree) = shaking.active.remove(&tile) {
                commands.entity(tree.entity).despawn();
            }
            continue;
        }
        let Some(height) = world.height(tile) else {
            continue;
        };
        let texture = atlases.object(obj);
        let size = object_sprite_size(atlases.source_size(texture));
        let mut transform = Transform::from_translation(
            Vec3::new(
                (tile.x as f32 + 0.5) * WORLD_TILE_SIZE,
                (tile.y as f32 + 0.5) * WORLD_TILE_SIZE,
                height_to_world(height),
            ) + camera_up * (size.y * 0.5) + offsets.object_drop + sprite_assets.tree_shake(tile),
        )
        .with_rotation(camera_rotation);
        transform.scale = Vec3::new(size.x, size.y, 1.0);

        if let Some(tree) = shaking.active.get_mut(&tile) {
            if !same_transform(&tree.transform, &transform) {
                if let Ok(mut current) = transforms.get_mut(tree.entity) {
                    *current = transform;
                }
                tree.transform = transform;
            }
            continue;
        }
        let mesh = sprite_mesh(&atlases, texture, &mut meshes, &mut sprite_assets);
        let material = world_sprite_material(&atlases, texture, false, &mut sprite_assets, &mut materials);
        let entity = commands
            .spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material),
                transform,
                ShakingTreeSprite,
            ))
            .id();
        shaking.active.insert(tile, ShakingTree { entity, transform });
    }
}

/// Белый контур выделения существа в редакторе: подсветка под курсором
/// (`EditorSelection::hovered`) и открытое окно-инспектор (`selected`).
/// Контур — дилатированный белый силуэт текстуры (`world_outline_asset`),
/// нарисованный на канвасе с паддингом тем же трансформом, что у спрайта:
/// кольцо везде одной мировой толщины и не смещается при рисунке,
/// нецентрованном в текстуре. Рисуется только в наблюдателе; существо
/// ушло — контур снят.
pub(crate) fn update_selection_outlines(
    mut commands: Commands,
    state: Res<GameState>,
    selection: Res<EditorSelection>,
    acc: Res<TickAccumulator>,
    atlases: Option<Res<TextureAtlases>>,
    visuals: Res<EntitySpriteVisuals>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sprite_assets: ResMut<WorldSpriteAssets>,
    mut outlines: ResMut<SelectionOutlines>,
    camera: Query<(&Camera, &Transform), With<Camera2d>>,
    mut outline_transforms: Query<&mut Transform, Without<Camera2d>>,
    mut outline_materials: Query<&mut MeshMaterial3d<StandardMaterial>>,
) {
    let Some(world) = state.world.as_ref() else {
        if state.saving {
            return;
        }
        for (_, outline) in outlines.map.drain() {
            commands.entity(outline.entity).despawn();
        }
        return;
    };
    // Список существ с контуром: hovered и selected (без дубликатов),
    // только живые и только в режиме редактора. Максимум два id — массив
    // вместо `Vec` не аллоцирует.
    let ids = if state.mode == GameMode::Observer {
        let hovered = selection
            .hovered
            .filter(|&id| world.entities.get(id).is_some());
        let selected = selection.selected.filter(|&id| {
            world.entities.get(id).is_some_and(|entity| {
                Some(id) != hovered && !entity.is_inside_building(world)
            })
        });
        [hovered, selected]
    } else {
        [None, None]
    };
    outlines.map.retain(|id, outline| {
        if ids.iter().flatten().any(|&want| want == *id) {
            return true;
        }
        commands.entity(outline.entity).despawn();
        false
    });
    if ids[0].is_none() && ids[1].is_none() {
        return;
    }
    let Some(atlases) = atlases else {
        return;
    };
    let Ok((_, camera_transform)) = camera.single() else {
        return;
    };
    let quad = world_sprite_quad(&mut meshes, &mut sprite_assets);
    // Контур рисуется чуть глубже сцены: он за спрайтом существа, но
    // перед рельефом.
    let back = camera_transform.rotation * -Vec3::Z * 0.05;
    let camera_up = camera_transform.rotation * Vec3::Y;
    for id in ids.into_iter().flatten() {
        let Some(entity) = world.entities.get(id) else {
            continue;
        };
        let pos = interpolate_pos(entity.prev_pos, entity.pos, &acc);
        let location = world_position(world, Vec2::new(pos.x, pos.y));
        let texture = atlases.entity(entity);
        // Трансформ ровно тот же, что у спрайта; масштаб домножается на
        // пад-факторы канваса контура (перевод текселей канваса в тексели
        // исходника), поэтому внутренняя область ложится на спрайт 1:1,
        // а кольцо везде ровно OUTLINE_THICKNESS_PX.
        let size = entity_sprite_size(entity.kind);
        let mut transform = entity_transform(
            location,
            camera_transform.rotation,
            camera_up,
            size,
            visuals.bottom_offset(texture),
            entity.facing == Facing::Left,
        );
        transform.translation += back;
        if let Some(outline) = outlines.map.get_mut(&id) {
            // Материал меняется вместе с текстурой (состояние/кадр
            // анимации): волк лёг — силуэт обязан смениться на лежачего,
            // иначе контур останется от прежнего состояния.
            if outline.texture != texture {
                let Some(asset) = world_outline_asset(
                    &mut images,
                    &atlases,
                    texture,
                    size,
                    &mut sprite_assets,
                    &mut materials,
                ) else {
                    continue;
                };
                transform.scale.x *= asset.pad.x;
                transform.scale.y *= asset.pad.y;
                if let Ok(mut current) = outline_materials.get_mut(outline.entity) {
                    current.0 = asset.material;
                }
                if let Ok(mut current) = outline_transforms.get_mut(outline.entity) {
                    *current = transform;
                    outline.transform = transform;
                }
                outline.texture = texture;
            } else {
                if let Some(asset) = sprite_assets.outlines.get(&texture) {
                    transform.scale.x *= asset.pad.x;
                    transform.scale.y *= asset.pad.y;
                }
                // Статичное существо не должно каждый кадр писать `Transform` и запускать propagation/change detection.
                if !same_transform(&outline.transform, &transform) && let Ok(mut current) = outline_transforms.get_mut(outline.entity) {
                    *current = transform;
                    outline.transform = transform;
                }
            }
        } else {
            // Текстура не загружена — силуэт построить не из чего: контур появится на следующем кадре выделения.
            let Some(asset) = world_outline_asset(
                &mut images,
                &atlases,
                texture,
                size,
                &mut sprite_assets,
                &mut materials,
            ) else {
                continue;
            };
            transform.scale.x *= asset.pad.x;
            transform.scale.y *= asset.pad.y;
            let bevy_entity = commands
                .spawn((Mesh3d(quad.clone()), MeshMaterial3d(asset.material), transform))
                .id();
            outlines.map.insert(
                id,
                OutlineState {
                    entity: bevy_entity,
                    texture,
                    transform,
                },
            );
        }
    }
}
