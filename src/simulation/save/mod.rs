//! Бинарное сохранение и загрузка состояния симуляции.
//!
//! Формат little-endian, без внешних крейтов:
//!
//! ```text
//! Заголовок:
//!   magic              4 байта  b"ADEM"
//!   format_version     u32
//!   длина версии игры  u8 + байты UTF-8
//!   seed               u64
//!   tick               u64
//!   world_side         u32   (тайлов по стороне)
//! Тело:
//!   мир:
//!     ambient_temperature_c  f32 (биты)
//!     chunks_per_side        u32
//!     чанки по порядку (row-major):
//!       рельеф:   tag u8: 0 = Uniform + TileType u8 | 1 = Full + 256 байт
//!       высоты:   tag u8: 0 = Uniform + u8 | 1 = Full + 256 байт
//!       ресурсы:  u8 число непустых видов + [kind u8, u16 count,
//!                 (index u8, amount u16)...] по видам
//!       объекты:  u16 count + [index u8, kind u8, stage u8, charge u16]
//!       предметы: u16 count + [index u8, stack] по индексам
//!       культуры: u16 count + [index u8, kind u8, stage u8] по индексам
//!       контейнеры: u16 count + [index u8, kind u8, cook u8+u64,
//!                     burn u8+u64, fuel u8, u16 slots + слоты]
//!       слот контейнера: tag u8: 0 = пусто | 1 = stack
//!   существа:
//!     next_id u64
//!     count   u32 + [id u64, kind u8, x f32, y f32, prev_x f32, prev_y f32,
//!                    state u8, facing u8, hp f32, hunger f32,
//!                    fatigue f32, sleeping u8, sleep_ticks u64,
//!                    metabolism_base f32, metabolism_factor f32,
//!                    water_ticks u16,
//!                    state_ticks u64, state_duration u64,
//!                    target_x f32, target_y f32, stuck_ticks u16,
//!                    land_search_failed_at u64,
//!                    mind u8: 0 = нет (неразумное) | 1 = запись ниже]
//!                    mind:  selected_slot u8,
//!                           слоты misc / брони / одежды / косметики /
//!                           мусорки (слот: tag u8: 0 = пусто | 1 = stack)]
//!                    по возрастанию id
//!   поселения:
//!     count u32 + [id u64, center_x u32, center_y u32,
//!                  storage u8 (+u32 x, u32 y), shared_knowledge 4×u64,
//!                  members u32 + id u64 по возрастанию]
//!   заявки шалашей:
//!     count u32 + [x u32, y u32, житель1 u64, житель2 u64] по (y, x);
//!     0 в слоте жителя — место свободно
//!   туннели шахт:
//!     count u32 + [x u32, y u32] по (y, x)
//!   снаряды:
//!     next_projectile_id u64
//!     count   u32 + [id u64, kind u8, ox f32, oy f32, tx f32, ty f32,
//!                    t f32, duration u64, arc f32, damage f32]
//!   воткнутые копья:
//!     count   u32 + [x f32, y f32, heading f32, pitch f32]
//!   item-сущности (дроп):
//!     count   u32 + [id u64, x f32, y f32, stack,
//!                    spawn_tick u64, pickup_after_tick u64] по возрастанию id
//!   планировщик:
//!     current_tick     u64 (должен совпадать с tick из заголовка)
//!     next_id          u64
//!     отменённые:      u64 count + отсортированные id u64
//!     ближнее окно:    u64 число бакетов + бакеты
//!                      [u64 count + [id u64, вид задачи] на бакет]
//!     дальние:         u64 count + [tick u64, id u64, вид задачи] по (tick, id)
//!   управление:
//!     controlled u8: 0 = наблюдатель | 1 = id захваченного существа u64,
//!     controlled_ai u8
//!
//! Стек (`stack`): байт вида, байт флагов тега (бит 0 — культура,
//! бит 1 — встроенное хранилище), затем данные тега: дискриминант культуры
//! и/или 4 слота хранилища (`kind u8` или `0xFF` — пусто, `count u8`),
//! затем `count u32`. Пустой тег пишется нулевым байтом флагов.
//! ```
//!
//! Обход разреженных слоёв идёт по возрастанию индексов, списки
//! планировщика отсортированы — одинаковые состояния дают одинаковые байты.
//! Файл должен читаться обратно без потерь: счёт скорости, пауза и прочее
//! transient-состояние UI сюда не входят — это выбор игрока, а не мира.
//! Кулдауны ума существа (атака, еда) и цель ИИ при загрузке сбрасываются:
//! тики мира могли уйти вперёд.
//!
//! Состав модуля: `write` — сериализация (`save_game`), `read` — разбор
//! (`load_game`/`read_header`), `validate` — структурные проверки формата.

use std::fmt;

/// Версия формата сохранения. При несовместимых изменениях — увеличить
/// и решить, поддерживать ли чтение старых версий.
pub const SAVE_FORMAT_VERSION: u32 = 15;

/// MAGIC в начале файла.
pub(super) const MAGIC: [u8; 4] = *b"ADEM";

/// Ошибки чтения сохранения.
#[derive(Debug)]
pub enum SaveError {
    /// Файл не начинается с magic `ADEM` — это не сохранение этой игры.
    BadMagic,
    /// Версия формата не поддерживается.
    UnsupportedFormat { found: u32, expected: u32 },
    /// Данные кончились раньше, чем ожидалось.
    Truncated,
    /// Структура данных не соответствует формату (битый или подменённый файл).
    BadData(&'static str),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::BadMagic => write!(f, "это не файл сохранения ADEM"),
            SaveError::UnsupportedFormat { found, expected } => {
                write!(f, "версия формата {found}, поддерживается {expected}")
            }
            SaveError::Truncated => write!(f, "файл обрезан"),
            SaveError::BadData(what) => write!(f, "повреждённые данные: {what}"),
        }
    }
}

impl std::error::Error for SaveError {}

/// Данные заголовка сохранения. Достаточно для списка слотов без
/// чтения тела файла (дата, размер мира, seed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveHeader {
    pub format_version: u32,
    pub game_version: String,
    pub seed: u64,
    pub tick: u64,
    pub world_side: u32,
}

/// Состояние захвата в сохранении: id существа и автономность ИИ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SavedControl {
    pub controlled: Option<u64>,
    pub controlled_ai: bool,
}

/// Полностью разобранное сохранение.
pub struct SavedGame {
    pub seed: u64,
    pub tick: u64,
    pub world: super::world::World,
    pub scheduler: super::scheduler::Scheduler,
    pub control: SavedControl,
}

mod read;
mod validate;
mod write;

pub use read::{load_game, read_header};
pub use write::save_game_with_control;
#[cfg(test)]
pub(crate) use write::save_game;
