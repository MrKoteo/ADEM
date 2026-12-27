//! Общие помощники ввода: луч курсора через активную камеру и пикинг
//! существ по альфа-границам спрайтов. Используются и режимом игрока,
//! и редактором, а также рендером (голограмма) и UI (меню строительства,
//! окна станций).

use bevy::camera::Camera2d;
use bevy::prelude::*;

use crate::rendering::isometric::{
    WORLD_TILE_SIZE, ground_position_from_viewport, terrain_tile_from_viewport,
};
use crate::rendering::{EntitySpriteVisuals, TextureAtlases, entity_sprite_size};
use crate::simulation::world::WorldPos;
use crate::simulation::{TilePos, World, TILE_SIZE};

/// Радиус выделения существа курсором, тайлов (задача «инспектор»):
/// выбирается ближайшая к курсору сущность не дальше этого радиуса.
pub(crate) const ENTITY_PICK_RADIUS_TILES: f32 = 2.0;

/// Позиция курсора в единицах симуляции (`TILE_SIZE` px на тайл, не тайлы:
/// для перевода в тайловые координаты делить на `TILE_SIZE`).
/// `None` — луч камеры не пересёк рельеф мира.
pub(crate) fn cursor_world_pos(
    window: &Window,
    cameras: &Query<(&Camera, &Transform), With<Camera2d>>,
    world: &World,
) -> Option<Vec2> {
    let cursor = window.cursor_position()?;
    let Ok((camera, transform)) = cameras.single() else {
        return None;
    };
    let point = ground_position_from_viewport(
        camera, &GlobalTransform::from(*transform), cursor, world,
    )?;
    Some(point.truncate() / WORLD_TILE_SIZE * TILE_SIZE)
}

/// Непрерывная позиция курсора на земле в координатах симуляции (тайлах).
/// `None` — курсор вне окна или луч не пересёк рельеф мира.
pub(crate) fn cursor_world_position(
    window: &Window,
    cameras: &Query<(&Camera, &Transform), With<Camera2d>>,
    world: &World,
) -> Option<WorldPos> {
    let point = cursor_world_pos(window, cameras, world)?;
    Some(WorldPos {
        x: point.x / TILE_SIZE,
        y: point.y / TILE_SIZE,
    })
}

/// Тайл мира под курсором окна. `None` — курсор вне окна или за границами
/// мира (камера может смотреть и мимо карты). Публичная: используется
/// рендером (голограмма постройки) и меню строительства.
pub(crate) fn cursor_world_tile(
    window: &Window,
    cameras: &Query<(&Camera, &Transform), With<Camera2d>>,
    world: Option<&World>,
) -> Option<TilePos> {
    let world = world?;
    let cursor = window.cursor_position()?;
    let Ok((camera, transform)) = cameras.single() else {
        return None;
    };
    let tile = terrain_tile_from_viewport(
        camera, &GlobalTransform::from(*transform), cursor, world,
    )?;
    let size = world.size.tiles() as i32;
    (tile.x >= 0 && tile.y >= 0 && tile.x < size && tile.y < size).then_some(tile)
}

/// Выбирает существо по прямоугольнику экранного спрайта: луч пересекает
/// поверхность земли, а не сам спрайт, поднятый над тайлом. Границы рисунка
/// берутся из альфа-канала текстуры (`EntitySpriteVisuals`) — пикинг
/// попадает ровно в тот рисунок, что рисуется, без ручных констант.
/// Берётся ближайшая к курсору сущность в радиусе `ENTITY_PICK_RADIUS_TILES`
/// (общая логика для захвата по F1, инспектора и подсветки).
pub(crate) fn entity_at(
    world: &World,
    window: &Window,
    cameras: &Query<(&Camera, &Transform), With<Camera2d>>,
    atlases: &TextureAtlases,
    visuals: &EntitySpriteVisuals,
) -> Option<u64> {
    let cursor = window.cursor_position()?;
    let Ok((camera, camera_transform)) = cameras.single() else {
        return None;
    };
    let camera_global = GlobalTransform::from(*camera_transform);
    let camera_up = camera_transform.rotation * Vec3::Y;
    let camera_right = camera_transform.rotation * Vec3::X;
    // Курсор в тайловых координатах: точка пересечения луча с рельефом.
    let anchor = ground_position_from_viewport(camera, &camera_global, cursor, world)?;
    let cursor_tiles = crate::simulation::world::WorldPos {
        x: anchor.x / WORLD_TILE_SIZE,
        y: anchor.y / WORLD_TILE_SIZE,
    };
    // Камера ортографическая, поэтому перевод мира в экран аффинный:
    // экранный базис считается один раз, а не тремя проекциями на существо.
    let anchor_screen = camera.world_to_viewport(&camera_global, anchor).ok()?;
    let screen_right = camera
        .world_to_viewport(&camera_global, anchor + camera_right)
        .ok()?
        - anchor_screen;
    let screen_up = camera
        .world_to_viewport(&camera_global, anchor + camera_up)
        .ok()?
        - anchor_screen;
    let right_per_world = screen_right.length();
    let up_per_world = screen_up.length();
    let radius_sq = ENTITY_PICK_RADIUS_TILES * ENTITY_PICK_RADIUS_TILES;
    let mut nearest: Option<(u64, f32)> = None;

    world.for_each_render_entity_near(cursor_tiles, ENTITY_PICK_RADIUS_TILES, |entity| {
        // Радиус выделения: только существа рядом с курсором. Проверка
        // дешевле обращения к шалашам, поэтому идёт первой.
        if entity.pos.dist_squared(cursor_tiles) > radius_sq {
            return;
        }
        // Существо в шалаше визуально скрыто — курсором не выделяется.
        if entity.is_inside_building(world) {
            return;
        }
        // Границы ещё не отсканированы (текстура не догрузилась) — существо
        // пропускается до ближайшего кадра: спрайт к этому моменту тоже
        // ещё не отрисован.
        let Some(bounds) = visuals.bounds(atlases.entity(entity)) else {
            return;
        };
        let size = entity_sprite_size(entity.kind);
        let half_width = size.x * (bounds.right - bounds.left) * 0.5;
        let half_height = size.y * (bounds.bottom - bounds.top) * 0.5;
        let ground = crate::rendering::isometric::world_position(world, Vec2::new(entity.pos.x, entity.pos.y));
        let alpha_center_x = (bounds.left + bounds.right) * 0.5;
        let alpha_center_y = (bounds.top + bounds.bottom) * 0.5;
        let flip = if entity.facing == crate::simulation::Facing::Left {
            -1.0
        } else {
            1.0
        };
        // Центр рисунка относительно земли: тот же вывод, что у трансформа
        // спрайта с bottom_offset = 1 - bounds.bottom (см. entity_transform).
        let center = ground
            + camera_right * (flip * size.x * (alpha_center_x - 0.5))
            + camera_up * (size.y * (bounds.bottom - alpha_center_y));
        let relative = center - anchor;
        let center_screen = anchor_screen
            + screen_right * relative.dot(camera_right)
            + screen_up * relative.dot(camera_up);
        let screen_half_width = right_per_world * half_width;
        let screen_half_height = up_per_world * half_height;
        let delta = cursor - center_screen;
        if delta.x.abs() > screen_half_width || delta.y.abs() > screen_half_height {
            return;
        }
        let distance = delta.length_squared();
        let better = nearest.is_none_or(|(best_id, best)| {
            distance < best || (distance == best && entity.id < best_id)
        });
        if better {
            nearest = Some((entity.id, distance));
        }
    });
    nearest.map(|(id, _)| id)
}
