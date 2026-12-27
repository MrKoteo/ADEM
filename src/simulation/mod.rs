//! Симуляция мира. Без зависимости от Bevy.
//! Правила и данные мира — здесь; рендер и UI живут в других модулях.

#![allow(unused_imports)] // это надо

pub mod actions;
pub mod ai;
pub mod chunk;
pub mod clothes;
pub mod climate;
pub mod combat;
pub mod commands;
pub mod containers;
pub mod craft_planner;
pub mod crafts;
pub mod crops;
pub mod dirty;
pub mod entities;
pub mod fatigue;
pub mod fishing;
pub mod generation;
pub mod heightmap;
pub mod hunger;
pub mod hut;
pub mod item_entity;
pub mod items;
pub mod knowledge;
pub mod metabolism;
pub mod mine;
pub mod movement;
pub mod moon;
mod noise;
pub mod needs;
pub mod notices;
pub mod objects;
pub mod prospecting;
mod render_index;
pub mod rng;
pub mod save;
pub mod scheduler;
pub mod settlement;
pub mod spatial;
pub mod spatial_index;
pub mod tile;
pub mod time;
pub mod vegetation;
pub mod world;
pub mod armor;



pub use armor::{ARMOR_RATING_MAX, protection_of, rating as armor_rating, reduce_damage};
pub use chunk::{Chunk, TerrainTiles, CHUNK_SIZE, CHUNK_TILES};
pub use heightmap::{Heightmap, HEIGHT_MAX, SEA_LEVEL};
pub use clothes::{WARMTH_MAX, warmth, warmth_of};
pub use climate::ambient_temperature_c;
pub use combat::{Projectile, ProjectileKind, StuckSpear};
pub use commands::{Command, CommandQueue};
pub use containers::{
    Container, BARREL_SLOTS, STORAGE_SLOTS, capacity as container_capacity,
    can_put_into, container_at, container_at_mut, wake_station,
    FURNACE_COOK_TICKS, FOUNDRY_COOK_TICKS, CAMPFIRE_COOK_TICKS,
    FURNACE_INPUT, FURNACE_FUEL, FURNACE_OUTPUT, FURNACE_WASTE,
    FOUNDRY_CRUCIBLE, FOUNDRY_MOLD, FOUNDRY_FUEL, FOUNDRY_OUTPUT, FOUNDRY_WASTE,
    CAMPFIRE_INPUT, CAMPFIRE_OUTPUT, SLOT_AREA_PLAYER_MISC,
};
pub use crafts::{
    CraftBook, CraftBookLoad, CraftRecipe, CrafterKind, ManualProcessingMaterial, RecipeBody,
    RecipeShape, ShapedPattern, GRID_SLOTS, MANUAL_CATEGORY,
};
pub use crops::{Crop, CropKind, CROP_KIND_COUNT, MAX_CROP_STAGES};
pub use dirty::DirtyTiles;
pub use entities::{ControlledTick, EntityKind, EntityStore, EntityState, Facing, Gender, HumanGoal, HumanMind, SimEntity, SocialRole};
pub use knowledge::{KnowledgeCatalog, KnowledgeInfo, KnowledgeKind, KnowledgeSet, MAX_KNOWLEDGE};
pub use fatigue::{Fatigue, FATIGUE_MAX};
pub use hunger::{Activity, Hunger, EAT_COOLDOWN_TICKS, HUNGER_MAX};
pub use metabolism::Metabolism;
pub use item_entity::{ItemEntities, ItemEntity};
pub use items::{
    Inventory, ItemKind, ItemStack, ItemStorage, StoredStack, ITEM_KIND_COUNT, MISC_SLOTS,
    STORAGE_SLOTS as ITEM_STORAGE_SLOTS, STORAGE_SLOT_MAX, ToolClass,
};
pub use needs::{Need, NeedKind};
pub use objects::{BuildingKind, ObjectKind, ObjectStage, WorldObject};
pub use notices::WorldNotice;
pub use actions::{INTERACT_REACH};
pub use world::{PackedTilePos, WorldPos};
pub use scheduler::{Scheduler, Task, TaskId, TaskKind};
pub use settlement::{SETTLEMENT_RADIUS_TILES, Settlement, Settlements};
pub use tile::{ResourceKind, TileType};
pub use time::{GameClock, Month, Season};
pub use vegetation::{after_tile_changed, apply_task, seed_all};
pub use world::{ChunkPos, TilePos, World, WorldSize, TILE_SIZE, split_tile, tile_pos};
