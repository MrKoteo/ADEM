//! Terrain-блоки: сборка мешей 64×64 тайлов, LOD, dirty-перестройки и атлас.
//!
//! Видимые блоки рисуются одним мешем на блок: все тайлы блока — квады в
//! общей текстуре-атласе. При отдалении камеры соседние тайлы агрегируются
//! в ячейки (LOD), и в ячейке берётся доминирующий тип тайла. Смена LOD
//! атомарна: сцена нового уровня строится на фоне старой, и старая остаётся
//! на экране, пока новая не покроет весь вид — иначе по краям экрана мигали
//! бы чёрные куски недостроенных блоков. Спрайты объектов/предметов блока
//! спавнит модуль `sprites`; здесь блоки только собираются и перестраиваются.
//!
//! Состав модуля:
//! - `material` — материал террейна и его создание;
//! - `visibility` — отсечение видимых блоков и LOD;
//! - `render` — состояние сцены, `render_world`, dirty-перестройки и блоки;
//! - `mesh` — сборка мешей и выборка поверхности;
//! - `fallback` — placeholder-блоки.

// Bevy-коллекции: hashbrown с детерминированным foldhash вместо SipHash.
// Ключи - пары `i32` (BlockPos/ChunkPos), приходящие из симуляции, поэтому защита от 
// HashDoS не нужна, а хэширование на этих картах идёт в hotpath рендера каждый кадр.
use bevy::platform::collections::{HashMap, HashSet};

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::ecs::system::SystemParam;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat};
use bevy::shader::ShaderRef;

use crate::app::camera::WorldCamera;
use crate::app::state::{ClockRes, GameState};
use crate::simulation::dirty::DirtyTiles;
use crate::simulation::{ChunkPos, Heightmap, TerrainTiles, TilePos, TileType, World, CHUNK_SIZE, TILE_SIZE};
use crate::ui::UiFont;

use super::isometric::{MAX_WORLD_HEIGHT, WORLD_TILE_SIZE, height_to_world};
use super::sprites::spawn_block_decor;
use super::textures::TextureAtlases;

/// Размер блока на LOD 0 — по чанкам (16×16): правка одного тайла
/// пересобирает маленький меш, а не блок 64×64.
pub(crate) const LOD0_BLOCK_TILES: i32 = 16;

/// Стенки ниже этой высоты (в мировых единицах) заливаются основным цветом
/// тайла вместо растянутой текстуры. 0.1 тайла = 1.6 юнита.
const FLAT_WALL_MAX_WORLD: f32 = TILE_SIZE * 0.1;

/// Сторона terrain-меша для данного LOD: 16 (LOD 0), 32 (LOD 1), дальше
/// `16 · 2^LOD` — блок всегда несёт максимум 16×16 ячеек. Так число блоков,
/// мешей и draw call на экране не растёт с отдалением: на одном экране
/// всегда ~одинаковое число ячеек, просто крупнее. Без этого на LOD 4
/// (ячейка 16 тайлов, блок 64) видимая область большой карты требовала
/// больше десяти тысяч отдельных мешей-сущностей.
pub(crate) fn block_tiles_for_lod(lod: u32) -> i32 {
    // LOD 0 — 16 тайлов, LOD 1 — 32; это ровно `16 << lod`, поэтому
    // отдельные ветки не нужны.
    LOD0_BLOCK_TILES << lod.min(MAX_LOD)
}

/// Параметры разрежения dirty-перестроек на крупных LOD: пауза между
/// окнами и порция тайлов за окно. Оба значения индексируются одинаково
/// (LOD − 3).
#[derive(Clone, Copy)]
struct DirtyFlushRate {
    /// Пауза между пересборками, секунд.
    interval_secs: f32,
    /// Сколько dirty-тайлов обработать за одно окно.
    tiles: usize,
}

/// На LOD ≤ 2 правки видны сразу; дальше частые пересборки больших мешей на
/// огромном мире давали рывки — обновления разрежаются.
const DIRTY_FLUSH_RATES: [DirtyFlushRate; 4] = [
    DirtyFlushRate {
        interval_secs: 0.1,
        tiles: 64,
    },
    DirtyFlushRate {
        interval_secs: 0.2,
        tiles: 32,
    },
    DirtyFlushRate {
        interval_secs: 0.4,
        tiles: 2,
    },
    DirtyFlushRate {
        interval_secs: 0.8,
        tiles: 1,
    },
];

/// Предел очереди dirty-рельефа на дальних LOD. Массовые правки (эрозия,
/// рост травы на огромном мире на x100) могут порождать тысячи тайлов за
/// кадр; далёкий меш всё равно не показывает разницу в один тайл, поэтому
/// backlog сверх предела сбрасывается, а не копится в ОЗУ. При смене LOD
/// сцена соберётся заново из актуального мира.
const MAX_PENDING_DIRTY_TERRAIN: usize = 4096;

/// Желаемый размер агрегированной ячейки на экране, в пикселях.
/// Менялось вручную при тюнинге — тест LOD-порогов берёт значение отсюда.
pub(crate) const TARGET_CELL_PX: f32 = 2.0;

/// Максимальный уровень детализации (ячейка 2^MAX_LOD тайлов).
pub(crate) const MAX_LOD: u32 = 6;



/// Верхняя граница бюджета построения блоков за кадр.
const BUILD_BLOCKS_MAX: usize = 32;

/// Максимальный LOD, на котором рисуются объекты и предметы блока.
///
/// Декор рисуется только вплотную к камере. На LOD 1 ячейка уже 2×2 тайла,
/// а видимая область большой карты (2048²) покрывает ~1800×1000 тайлов:
/// пер-тайловые спрайты давали десятки тысяч Bevy-сущностей и роняли FPS
/// даже при том, что сами предметы — точки в несколько пикселей. Дальше
/// LOD 0 декор не создаётся вовсе; вид на дальних планах задаёт рельеф.
const DECOR_MAX_LOD: u32 = 0;

/// Рисуется ли декор (объекты, культуры, предметы) на этом LOD.
pub(crate) fn decor_visible_at(lod: u32) -> bool {
    lod == DECOR_MAX_LOD
}

/// Запас вокруг видимой области, в тайлах (деревья выступают за свой тайл).
const VIEW_MARGIN_TILES: f32 = 10.0;

const TERRAIN_SHADER_PATH: &str = "shaders/terrain.wesl";

/// Цвета линз: тёплый оранжевый для разумных, холодный синий для построек.
pub(crate) const SENTIENT_TINT: [f32; 3] = [1.0, 0.8, 0.2];
pub(crate) const BUILDING_TINT: [f32; 3] = [0.2, 0.8, 1.0];
pub(crate) const TINT_STRENGTH: f32 = 1.0;

/// Пауза стабилизации зума перед запуском перехода LOD: пока колесо
/// крутится, не начинаем новую сцену каждые несколько кадров.
const LOD_SETTLE_SECS: f32 = 0.12;

mod fallback;
mod material;
mod mesh;
mod render;
mod visibility;

pub(crate) use material::{TerrainAssets, TerrainExtension, TerrainMaterial, ensure_ground_material, lens_texture_image};
pub(crate) use mesh::{BlockMeshScratch, MeshBufferPool};
#[cfg(test)] pub(crate) use mesh::build_block_mesh;
pub(crate) use mesh::{build_block_mesh_cached, dominant_atlas_index, tile_atlas_index};
pub(crate) use render::{BuiltBlock, IncomingLod, RenderMetrics, TerrainBlock, TerrainRender, despawn_block, render_world};
pub(crate) use visibility::{BlockPos, LodTransition, VisibleCache, VisibleCaches, block_origin, lod_for_scale, lod_transition_for};
use fallback::{FallbackQuads, build_fallback_block};
use mesh::{atlas_uv_coordinates, cell_height};
use render::spawn_block_entity;
use visibility::{VisibleKey, blocks_per_side, block_distance_sq, ensure_visible};

