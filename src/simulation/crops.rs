//! Культуры на пашне: посев, рост по стадиям, уборка урожая.
//!
//! Культура — разреженный слой чанка (`Chunk.crops`): на тайле пашни лежит
//! не более одной культуры. Рост — цепочка самозапланированных событий
//! планировщика (по образцу `vegetation.rs`): событие advancing стадию
//! планирует следующее; зимой цепочка замирает до весны. Состояние RNG не
//! хранится — урожай сеется от (seed, тик, координаты), поэтому детерминирован
//! и воспроизводим после загрузки сохранения.

use super::items::{ItemKind, ItemStack, ItemTag};
use super::dirty::DirtyTiles;
use super::rng::SplitMix64;
use super::scheduler::{Scheduler, TaskKind};
use super::vegetation;
use super::tile::TileType;
use super::time::{self, Season};
use super::world::{ChunkPos, World, tile_pos};

/// Число видов культур (текстуры, массивы отображения).
pub const CROP_KIND_COUNT: usize = 5;

/// Максимум стадий роста по всем культурам (у пшеницы их 8).
pub const MAX_CROP_STAGES: usize = 8;

/// Полный цикл роста культуры: примерно 3 игровых месяца
/// (`TICKS_PER_MONTH * 3`). Интервал стадии = цикл / (стадий − 1).
pub const GROWTH_CYCLE_TICKS: u64 = super::time::TICKS_PER_MONTH * 3;

/// Вид культуры. Значения — стабильные идентификаторы (repr(u8)); новые
/// добавляются только в конец.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum CropKind {
    Wheat = 0,
    Beetroot,
    Carrot,
    Potato,
    Cherry,
}

impl CropKind {
    /// Все виды культур в стабильном порядке.
    pub const ALL: [CropKind; CROP_KIND_COUNT] = [
        CropKind::Wheat,
        CropKind::Beetroot,
        CropKind::Carrot,
        CropKind::Potato,
        CropKind::Cherry,
    ];
    /// Вид культуры по стабильному значению u8 (сохранения).
    pub fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Wheat),
            1 => Some(Self::Beetroot),
            2 => Some(Self::Carrot),
            3 => Some(Self::Potato),
            4 => Some(Self::Cherry),
            _ => None,
        }
    }
    /// Стабильный строковый id культуры для тегов и JSON.
    pub fn id(self) -> &'static str {
        match self {
            CropKind::Wheat => "wheat",
            CropKind::Beetroot => "beetroot",
            CropKind::Carrot => "carrot",
            CropKind::Potato => "potato",
            CropKind::Cherry => "cherry",
        }
    }

    /// Культура по строковому id из тега/JSON.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|crop| crop.id() == id)
    }

    /// Отображаемое название культуры (тултип семян).
    pub fn name(self) -> &'static str {
        match self {
            CropKind::Wheat => "Пшеница",
            CropKind::Beetroot => "Свёкла",
            CropKind::Carrot => "Морковь",
            CropKind::Potato => "Картофель",
            CropKind::Cherry => "Вишня",
        }
    }

    /// Число стадий роста вида: стадия 0 — всходы, последняя — зрелость.
    pub fn stage_count(self) -> usize {
        match self {
            CropKind::Wheat => 8,
            CropKind::Beetroot | CropKind::Carrot | CropKind::Potato | CropKind::Cherry => 4,
        }
    }
    /// Интервал между стадиями роста в тиках: полный цикл делится на
    /// переходы между стадиями.
    pub fn stage_interval_ticks(self) -> u64 {
        GROWTH_CYCLE_TICKS / (self.stage_count() as u64 - 1)
    }
    /// Предмет и тег, которым культура сажается: пшеница и свёкла —
    /// универсальные семена с тегом культуры, остальные — самим плодом.
    pub fn seed_item(self) -> (ItemKind, Option<ItemTag>) {
        match self {
            CropKind::Wheat | CropKind::Beetroot | CropKind::Carrot | CropKind::Cherry => (
                ItemKind::Seeds,
                Some(ItemTag::for_crop(self)),
            ),
            CropKind::Potato => {
                (self.product_item(), None)
            }
        }
    }
    /// Культура по сажаемому предмету и тегу (`CropKind::seed_item`).
    /// Универсальные семена несут культуру в теге; плоды сажаются без тега.
    pub fn from_seed_item(kind: ItemKind, tag: Option<ItemTag>) -> Option<Self> {
        if kind == ItemKind::Seeds {
            return tag.and_then(|tag| tag.crop);
        }
        if tag.is_some() {
            return None;
        }
        match kind {
            ItemKind::Potato => Some(CropKind::Potato),
            _ => None,
        }
    }
    /// Основной предмет урожая.
    pub fn product_item(self) -> ItemKind {
        match self {
            CropKind::Wheat => ItemKind::Wheat,
            CropKind::Beetroot => ItemKind::Beetroot,
            CropKind::Carrot => ItemKind::Carrot,
            CropKind::Potato => ItemKind::Potato,
            CropKind::Cherry => ItemKind::Cherry,
        }
    }
    /// Урожай зрелой культуры: два стека (нулевой count — пустая позиция).
    /// Количество каждого стака выбирается случайно из диапазона вида через
    /// переданный RNG. Пшеница, морковь и свёкла возвращают семена и плоды,
    /// картофель — только клубни (они же семена), вишня — только плоды.
    pub fn harvest_yield(self, rng: &mut SplitMix64) -> [ItemStack; 2] {
        let roll = |rng: &mut SplitMix64, min: u64, max: u64| {
            rng.next_range_inclusive(min, max) as u32
        };
        match self {
            CropKind::Wheat => [
                ItemStack::new(
                    ItemKind::Wheat,
                    roll(rng, 12, 24),
                ),
                ItemStack::tagged(
                    ItemKind::Seeds,
                    Some(ItemTag::for_crop(CropKind::Wheat)),
                    roll(rng, 4, 8),
                ),
            ],
            CropKind::Beetroot => [
                ItemStack::new(
                    ItemKind::Beetroot,
                    roll(rng, 10, 20),
                ),
                ItemStack::tagged(
                    ItemKind::Seeds,
                    Some(ItemTag::for_crop(CropKind::Beetroot)),
                    roll(rng, 3, 6),
                ),
            ],
            CropKind::Carrot => [
                ItemStack::new(
                    ItemKind::Carrot,
                    roll(rng, 16, 32),
                ),
                ItemStack::tagged(
                    ItemKind::Seeds,
                    Some(ItemTag::for_crop(CropKind::Carrot)),
                    roll(rng, 4, 8),
                ),
            ],
            CropKind::Potato => [
                ItemStack::new(ItemKind::Potato, roll(rng, 24, 48)),
                ItemStack::new(ItemKind::Potato, 0),
            ],
            CropKind::Cherry => [
                ItemStack::new(ItemKind::Cherry, roll(rng, 32, 64)),
                ItemStack::new(ItemKind::Cherry, 0),
            ],
        }
    }
}

/// Культура на тайле пашни: вид + текущая стадия роста.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Crop {
    pub kind: CropKind,
    pub stage: u8,
}

impl Crop {
    /// Всходы посаженной культуры.
    pub fn planted(kind: CropKind) -> Self {
        Self { kind, stage: 0 }
    }
    /// Зрелая ли культура (последняя стадия — урожайная).
    pub fn is_mature(&self) -> bool {
        self.stage as usize >= self.kind.stage_count() - 1
    }
}

/// Событие роста культуры: следующая стадия, если культура ещё на тайле
/// и не зрелая. Зимой цепочка замирает — событие переносится на начало
/// весны. Вызывается из app-слоя по исполненной задаче `TaskKind::CropGrowth`.
pub fn apply_growth(
    world: &mut World,
    sched: &mut Scheduler,
    tick: u64,
    dirty: &mut DirtyTiles,
    chunk: ChunkPos,
    local: u8,
) {
    let pos = tile_pos(chunk, local);
    let Some(crop) = world.crop_at(pos).copied() else {
        return; // культуру убрали (урожай, редактор) — цепочка гаснет
    };
    if crop.is_mature() {
        return;
    }
    // Пашня под культурой исчезла (редактор) — культура не выживает.
    if world.terrain_kind(pos) != TileType::Farmland {
        world.set_crop(pos, None);
        dirty.decor(pos);
        return;
    }

    // Зима: роста нет, ждём весну.
    let month = time::month_of_tick(tick);
    if Season::from_month(month) == Season::Winter {
        sched.schedule_at(
            time::next_season_tick(tick),
            TaskKind::CropGrowth { chunk, local_index: local },
        );
        return;
    }

    let next_stage = crop.stage + 1;
    world.set_crop(
        pos,
        Some(Crop { kind: crop.kind, stage: next_stage }),
    );
    dirty.decor(pos);
    if (next_stage as usize) < crop.kind.stage_count() - 1 {
        sched.schedule_at(
            tick + crop.kind.stage_interval_ticks(),
            TaskKind::CropGrowth { chunk, local_index: local },
        );
    }
}

/// Месячная проверка пашни: тайл без культуры («пустая пашня») возвращается
/// в землю. Тайл с культурой используется — задача гаснет, новую поставит
/// уборка урожая. Вызывается из app-слоя по задаче `FarmlandRevert`.
pub fn apply_farmland_revert(
    world: &mut World,
    sched: &mut Scheduler,
    tick: u64,
    dirty: &mut DirtyTiles,
    chunk: ChunkPos,
    local: u8,
) {
    let pos = tile_pos(chunk, local);
    if world.terrain_kind(pos) != TileType::Farmland || world.crop_at(pos).is_some() {
        return;
    }
    world.set_terrain(pos, TileType::Dirt);
    dirty.terrain(pos);
    // Рельеф изменился: перезапускаем растительные цепочки (трава может
    // занять освободившийся тайл).
    vegetation::after_tile_changed(world, sched, tick, pos);
}

// Все тесты должны быть в tests, чтобы н засорять код.
