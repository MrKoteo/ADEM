//! Спрайты мира: объекты/постройки/культуры/предметы на тайлах — декор
//! terrain-блоков, запекаемый в 1–2 меша на блок (их спавнит модуль `terrain`
//! при постройке блока), дроп-сущности и существа — самостоятельные
//! camera-facing квады, контуры выделения, вспышки урона и счётчики
//! предметов. Общие ассеты (квад, материалы, контуры) кэшируются в
//! `WorldSpriteAssets`.
//!
//! Состав модуля:
//! - `assets` — общие меши, материалы и контуры;
//! - `visuals` — границы рисунка текстур существ;
//! - `cull` — отсечение спрайтов;
//! - `entities` — динамические спрайты существ и дропа;
//! - `overlays` — трясущиеся деревья и контуры выделения;
//! - `decor` — батч декора блока.

use bevy::platform::collections::HashMap;

use bevy::asset::{LoadState, RenderAssetUsages};
use bevy::image::ImageSampler;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::app::state::{EditorSelection, GameMode, GameState, TickAccumulator, interpolate_pos};
use crate::simulation::{BuildingKind, ChunkPos, EntityKind, Facing, ObjectKind, TilePos, World, CHUNK_SIZE, TILE_SIZE};

use super::isometric::{MAX_WORLD_HEIGHT, WORLD_TILE_SIZE, height_to_world, world_position};
use super::terrain::{BlockPos, lod_for_scale};
use super::textures::{AtlasKind, AtlasTexture, TextureAtlases};

mod assets;
mod cull;
mod decor;
mod entities;
mod overlays;
mod visuals;

pub(crate) use assets::{DecorOffsets, OBJECT_SPRITE_SCREEN_DROP_PX, OutlineAsset, WorldSpriteAssets, build_outline_image, ground_screen_vertical_offset, outline_radius_texels, sprite_mesh, world_sprite_quad};
pub(crate) use cull::{GroundCull, OrthoCull};
pub(crate) use decor::{BlockDecor, DECAL_Z_OFFSET, object_sprite_size, spawn_block_decor};
pub(crate) use entities::{EntitySprite, EntitySprites, ItemCountLabel, ItemEntitySprites, entity_sprite_size, ensure_render_indices, item_counts_visible, update_entity_sprites, update_item_count_labels, update_item_entity_sprites};
pub(crate) use overlays::{OUTLINE_THICKNESS_PX, SelectionOutlines, ShakingTreeSprites, update_selection_outlines, update_shaking_trees};
pub(crate) use visuals::{EntitySpriteVisuals, SpriteAlphaBounds, scan_alpha_bounds, update_entity_sprite_visuals};
#[cfg(test)] pub(crate) use assets::dilate_mask;
use assets::{GROUND_ITEM_SCALE, atlas_material, world_outline_asset, world_sprite_material};
use decor::QuadBatch;
use entities::{HURT_TINT, ITEM_COUNT_FONT_SIZE, ITEM_COUNT_SCALE, entity_transform, same_transform};
#[cfg(test)] use assets::TREE_SHAKE_TICKS;
#[cfg(test)] use assets::{GROUND_ITEM_SCREEN_OFFSET, unit_quad_mesh};

#[cfg(test)]
mod ground_item_tests {
    use super::*;

    /// Точное отсечение ортокамеры использует viewport и scale, а не
    /// устаревшую в Update `ortho.area`.
    #[test]
    fn ortho_cull_uses_current_viewport_and_scale() {
        use bevy::camera::OrthographicProjection;

        let transform = Transform::from_translation(Vec3::new(100.0, 200.0, 500.0))
            .looking_at(Vec3::new(100.0, 200.0, 0.0), Vec3::Y);
        let ortho = OrthographicProjection {
            scale: 2.0,
            ..OrthographicProjection::default_3d()
        };
        let viewport = Vec2::new(1280.0, 720.0);
        let cull = OrthoCull::new(&transform, &ortho, viewport, 0.0);
        let forward = transform.rotation * -Vec3::Z;
        let right = transform.rotation * Vec3::X;
        let up = transform.rotation * Vec3::Y;
        let center = transform.translation + forward * 500.0;
        assert!(cull.contains(center));
        assert!(cull.contains(center + right * 1000.0));
        assert!(!cull.contains(center + right * 1400.0));
        assert!(!cull.contains(center + up * 800.0));
    }

    #[test]
    fn ground_item_offset_moves_down_on_screen_without_changing_height() {
        let camera_rotation = Quat::from_rotation_z(0.4) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_6);
        let camera_up = camera_rotation * Vec3::Y;
        let camera_right = camera_rotation * Vec3::X;
        let offset = ground_screen_vertical_offset(camera_rotation, GROUND_ITEM_SCREEN_OFFSET);
        assert!(offset.z.abs() < f32::EPSILON);
        assert!((offset.dot(camera_up) - GROUND_ITEM_SCREEN_OFFSET).abs() < 1e-4);
        assert!(offset.dot(camera_right).abs() < 1e-4);
    }

    /// Батчинг декора: квад даёт 4 вершины и 6 индексов, UV идут в том же порядке, что у `Rectangle`-спрайта (визуал не меняется).
    #[test]
    fn quad_batch_bakes_transform_and_uv_order() {
        let mut batch = QuadBatch::default();
        let transform = Transform::from_translation(Vec3::new(2.0, 3.0, 4.0))
            .with_scale(Vec3::new(2.0, 4.0, 1.0));
        batch.push([0.1, 0.2, 0.3, 0.4], &transform);

        assert_eq!(batch.positions.len(), 4);
        assert_eq!(batch.uvs.len(), 4);
        assert_eq!(batch.indices, vec![0, 1, 2, 0, 2, 3]);
        // Локальные углы Rectangle ±0.5, масштаб 2×4, центр (2,3,4).
        assert_eq!(batch.positions[0], [3.0, 5.0, 4.0]);
        assert_eq!(batch.positions[2], [1.0, 1.0, 4.0]);
        assert_eq!(batch.uvs[0], [0.3, 0.2]);
        assert_eq!(batch.uvs[2], [0.1, 0.4]);
    }

    /// Общий квад контура должен иметь тот же формат вершин, что и декор:
    /// без нормалей, только POSITION + UV_0.
    #[test]
    fn unit_quad_has_decor_vertex_layout() {
        let mesh = unit_quad_mesh();
        assert!(mesh.attribute(Mesh::ATTRIBUTE_POSITION).is_some());
        assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_some());
        assert!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL).is_none());
        assert_eq!(mesh.count_vertices(), 4);
    }
}

#[cfg(test)]
mod sprite_system_tests {
    use super::*;

    /// Проверка, что запросы систем не конфликтуют по доступу: Bevy паникует
    /// при инициализации таких систем, а `cargo check` это не ловит.
    #[test]
    fn sprite_systems_have_no_query_conflicts() {
        use bevy::ecs::system::RunSystemOnce;

        let mut world = bevy::ecs::world::World::new();
        world.init_resource::<GameState>();
        world.init_resource::<TickAccumulator>();
        world.init_resource::<Time>();
        world.init_resource::<EntitySpriteVisuals>();
        world.init_resource::<WorldSpriteAssets>();
        world.init_resource::<EntitySprites>();
        world.init_resource::<ItemEntitySprites>();
        world.init_resource::<SelectionOutlines>();
        world.init_resource::<EditorSelection>();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<Assets<Image>>();

        world.run_system_once(update_item_entity_sprites).unwrap();
        world.run_system_once(update_entity_sprites).unwrap();
        world.run_system_once(update_selection_outlines).unwrap();
    }

    /// Статический декор помечается только при старте/финише тряски:
    /// промежуточные тики двигают динамический спрайт без пересборки блока.
    #[test]
    fn tree_shake_dirty_only_on_start_and_end() {
        use crate::simulation::world::{TreeChop, WorldSize};

        let pos = TilePos { x: 1, y: 1 };
        let mut sim = World::new(WorldSize::new(16), 0);
        sim.tree_chops.insert(crate::simulation::PackedTilePos::from_tile(pos), TreeChop { hits: 1, last_tick: 10 });
        let mut assets = WorldSpriteAssets::default();
        let rotation = Quat::IDENTITY;

        // Первый кадр: смещение появилось из нуля — тайл грязный.
        assert!(assets.update_tree_shakes(&sim, 10, rotation));
        assert_eq!(assets.shaken_tiles(), &[pos]);
        // Тот же тик: смещение не изменилось, пересборка не нужна.
        assert!(!assets.update_tree_shakes(&sim, 10, rotation));
        assert!(assets.shaken_tiles().is_empty());
        // Новый тик: смещение изменилось, но состав трясущихся деревьев тот
        // же — динамический спрайт обновится сам, статический батч не трогаем.
        assert!(!assets.update_tree_shakes(&sim, 11, rotation));
        assert!(assets.shaken_tiles().is_empty());
        assert_ne!(assets.tree_shake(pos), Vec3::ZERO);

        // Тряска закончилась: тайл ещё раз грязный, смещение сброшено.
        let end_tick = 10 + TREE_SHAKE_TICKS;
        assert!(assets.update_tree_shakes(&sim, end_tick, rotation));
        assert_eq!(assets.shaken_tiles(), &[pos]);
        assert_eq!(assets.tree_shake(pos), Vec3::ZERO);
        // Дальше прогресс рубки есть, но тряски уже нет — тишина.
        assert!(!assets.update_tree_shakes(&sim, end_tick + 1, rotation));
        assert!(assets.shaken_tiles().is_empty());
    }
}
