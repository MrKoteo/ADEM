//! Существа симуляции: данные, состояния и простое поведение.
//!
//! Существо — самостоятельная сущность мира. Здесь хранятся лёгкие записи 
//! в `Vec`; Bevy-сущности видимых существ для рендера создаёт слой `rendering`.
//!
//! Поведение волка — конечный автомат «стоять / идти / лежать». Между
//! ходьбой и лежанием всегда есть стояние. Решения принимаются в момент
//! смены состояния; случайность детерминирована seed'ом мира, id существа
//! и тиком, поэтому состояние ИИ не нужно сохранять отдельным RNG.

use std::collections::{HashMap, HashSet, VecDeque};

use super::chunk::Chunk;
use super::fatigue::Fatigue;
use super::hunger::{Activity, Hunger};
use super::metabolism::Metabolism;
use super::items::{Inventory, ItemKind};
use super::knowledge::KnowledgeSet;
use super::objects::{BuildingKind, ObjectKind};
use super::movement;
use super::render_index::RenderChunkIndex;
use super::rng::{SplitMix64, mix_seed};
use super::spatial::SpatialGrid;
use super::tile::TileType;
use super::time::{TICKS_PER_SEC, TICKS_PER_YEAR};
use super::world::{PackedTilePos, TilePos, World, WorldPos, split_tile};

/// Радиус, в котором волк выбирает следующую точку брожения, тайлов.
/// Точка отсчитывается от текущей позиции, а не от «дома»: так животное
/// может постепенно мигрировать по карте, не будучи привязанным к месту.
const WANDER_RADIUS_TILES: f32 = 8.0;

//
// Скорость ходьбы существ.
// ==================================================

/// Базовая скорость ходьбы человека, тайлов за тик.
pub const HUMAN_WALK_SPEED: f32 = 0.15;

const RABBIT_WALK_FRAMES: i32 = 3;


/// Радиус, в котором кролик замечает волка и убегает, тайлов.
pub(crate) const RABBIT_FLEE_RADIUS_TILES: f32 = 6.0;

/// Дальность убегания кролика от волка за одну цель, тайлов.
const RABBIT_FLEE_DISTANCE_TILES: f32 = 8.0;

/// Порог сытости, ниже которого кролик ищет траву и ест.
pub(crate) const RABBIT_GRAZE_BELOW: f32 = 80.0;

/// Сытость, восстанавливаемая одним поеданием травы.
pub(crate) const RABBIT_GRAZE_AMOUNT: f32 = 15.0;

/// Кулдаун поедания травы, тиков.
pub(crate) const RABBIT_GRAZE_COOLDOWN_TICKS: u64 = 50;

/// Радиус поиска травяного тайла голодным кроликом, тайлов.
const RABBIT_GRASS_SEARCH_TILES: i32 = 8;

/// Пауза перед повторным поиском травы, если рядом её не оказалось.
const RABBIT_GRASS_RETRY_TICKS: u64 = 2 * TICKS_PER_SEC as u64;

/// Длительности состояний, реальные секунды при x1.
const WALK_SECS: (u64, u64) = (3, 8);
const STAND_SECS: (u64, u64) = (1, 3);
const LIE_SECS: (u64, u64) = (5, 15);

/// Вероятность лечь при выборе из стояния. Ходьба — основное занятие,
/// лежание — редкое.
const LIE_CHANCE: f32 = 0.2;

/// Период смены кадров анимации ходьбы: 0.5 секунды.
const WALK_FRAME_TICKS: u64 = (TICKS_PER_SEC as u64) / 2;

/// Период смены кадров анимации ходьбы кролика: 0.25 секунды.
/// Прыжковые кадры короткие, поэтому листаются быстрее волчьих.
const RABBIT_WALK_FRAME_TICKS: u64 = (TICKS_PER_SEC as u64) / 4;

/// Сколько тиков существо может «толкаться» в препятствие, прежде чем
/// прекратить ходьбу и перейти в стояние.
const STUCK_LIMIT_TICKS: u16 = 10;

/// Сколько тиков существо стоит сразу после появления.
const INITIAL_STAND_TICKS: u64 = TICKS_PER_SEC as u64;

/// Сколько тиков подряд существо может плыть, прежде чем бросить текущую цель
/// и кратчайшим путём пойти к ближайшей суше. Волк реки переходить умеет,
/// но не должен «жить» в воде.
const WATER_PANIC_TICKS: u16 = 3 * TICKS_PER_SEC as u16;

/// Предел обхода тайлов при поиске ближайшей суши: защита от бесконечного
/// BFS на огромной карте, целиком залитой водой.
const LAND_SEARCH_LIMIT: usize = 40_000;

/// Пауза между попытками поиска суши после неудачи (BFS упёрся в лимит
/// и не нашёл ни тайла земли): 5 секунд игрового времени. Без неё существо
/// в безбрежном океане повторяло бы полный обход 40 000 тайлов каждый тик.
const LAND_SEARCH_RETRY_TICKS: u64 = 5 * TICKS_PER_SEC as u64;

/// Соседи по 4 направлениям для поиска суши. Порядок фиксирован, поэтому
/// при равном расстоянии выбирается один и тот же берег (детерминизм).
const LAND_NEIGHBORS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// Урон укуса волка (решение автора: 8 здоровья) — и ответного, и
/// захваченного под контролем: это один и тот же прикус существа.
pub const WOLF_BITE_DAMAGE: f32 = 8.0;
/// Кулдаун укуса волка, тиков (общий для ИИ-куса и контроля).
pub(crate) const WOLF_BITE_COOLDOWN_TICKS: u64 = TICKS_PER_SEC as u64;
/// Дальность укуса волка, тайлов.
pub(crate) const WOLF_BITE_REACH_TILES: f32 = 1.4;
/// Сколько тиков волк помнит обиду: кусается и убегает, пока не забыто.
pub const WOLF_PROVOKE_TICKS: u64 = 5 * TICKS_PER_SEC as u64;
/// Дальность убегания от обидчика, тайлов.
const WOLF_FLEE_DISTANCE_TILES: f32 = 10.0;

/// Максимальный запас здоровья человека.
pub const HUMAN_MAX_HP: f32 = 80.0;

mod fauna;
mod fsm;
mod store;
mod terrain;
mod types;

pub(crate) use store::{FaunaScratch, LandSearchScratch};
pub use fauna::ControlledTick;
pub use store::{EntityStore, SimEntity};
pub use types::*;
