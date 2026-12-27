//! Действия существа в мире: движение, добыча, посев, еда, строительство.
//!
//! По целевому формату (GAME_DESIGN) игрок — это захваченная сущность мира:
//! интерфейс отдаёт команды управляемому существу, оно исполняет их здесь. 
//! Поэтому все действия адресованы `SimEntity` по id и работают только у существ
//! с «умом» (`HumanMind`); движение и выпас доступны и неразумным (захват
//! волка/кролика). Команды `Command::Player*` и ИИ человека (simulation/ai.rs)
//! вызывают одни и те же функции — правила действия едины для игрока и NPC.

use super::crops::{Crop, CropKind};
use super::entities::{
    EntityKind, EntityState, HumanMind, RABBIT_GRAZE_AMOUNT, RABBIT_GRAZE_COOLDOWN_TICKS,
};
use super::fatigue::{
    WORK_FATIGUE, WORK_LOAD_HEAVY, WORK_LOAD_LIGHT, WORK_LOAD_VERY_HEAVY, WORK_LOAD_VERY_LIGHT,
};
use super::items::{ItemKind, ItemStack, MISC_SLOTS, ToolClass};
use super::objects::{BuildingKind, ObjectKind, WorldObject};
use super::rng::{SplitMix64, mix_seed};
use super::tile::TileType;
use super::world::{TilePos, World, WorldPos};

/// Радиус взаимодействия с тайлом: от существа до центра тайла, в тайлах.
pub const INTERACT_REACH: f32 = 2.0;

/// Сколько тиков человек остаётся «внутри» шалаша при обычном входе
/// контроллером: четверть игровых суток — страховка на случай отпускания
/// или загрузки. NPC передают точное время до утра, а игрок выходит
/// движением или повторным ПКМ.
pub const HUT_STAY_TICKS: u64 = super::time::TICKS_PER_DAY / 4;

/// Сколько тиков непрерывного зажатия ЛКМ ломают постройку.
pub const BUILDING_BREAK_TICKS: u64 = 80;
/// Разрыв в тиках между ударами, при котором прогресс ломания сбрасывается:
/// команда ломания приходит каждый кадр зажатия, зазор между кадрами —
/// единицы тиков; пауза зажатия дольше — зажатие прервано.
const BUILDING_BREAK_RESET_TICKS: u64 = 5;

/// Сколько ударов топором валят дерево.
pub const TREE_CHOP_HITS: u8 = 4;
/// Кулдаун между ударами топором по дереву, в тиках (1.5 с на x1).
pub const TREE_CHOP_COOLDOWN_TICKS: u64 = 30;
/// Разрыв в тиках между ударами, при котором прогресс рубки сбрасывается.
/// Дерево — не постройка: удары можно повторять с паузами до 3 с.
const TREE_CHOP_RESET_TICKS: u64 = 60;
/// Сколько брёвен даёт сосна (`Tree`) и яблоня (`AppleTree`).
pub const TREE_LOG_YIELD: u32 = 12;
pub const APPLE_TREE_LOG_YIELD: u32 = 8;

/// Сколько пучков травы даёт один травяной тайл: единица, как и у камня.
const GRASS_YIELD_PER_TILE: u32 = 1;

/// Вероятность, что после сбора травы тайл превращается в землю. Один тайл
/// травы даёт в среднем `1 / GRASS_TO_DIRT_CHANCE` пучков (≈10): чаще всего
/// трава остаётся и её можно собирать снова.
const GRASS_TO_DIRT_CHANCE: f32 = 0.10;

/// Запас глины или песка, который создаётся при первой добыче лопатой.
pub(crate) const SOFT_TILE_RESOURCE_AMOUNT: u16 = 100;

/// Соль броска превращения травы в землю — отдельный поток от других
/// детерминированных бросков на тайле (вскапывание мотыгой).
const GRASS_GATHER_ROLL_SALT: u64 = 0x51ED_270B_9E37_79B9;

/// Шанс найти странный клубень при вскапывании тайла мотыгой.
const STRANGE_TUBER_CHANCE: f32 = 0.04;

/// Соль потока RNG урожая: отделяет броски количеств от других событий.
const HARVEST_ROLL_SALT: u64 = 0xC2B2_AE3D_27D4_EB4F;

/// Ум существа по id (мутабельно). `None` — существа нет или оно
/// неразумное (волк): действия с инвентарём ему недоступны.
fn mind_mut(world: &mut World, actor: u64) -> Option<&mut HumanMind> {
    world.entities.get_mut(actor)?.mind.as_deref_mut()
}

/// Нагрузка от работы: долг усталости и разовый расход сытости по
/// метаболизму существа. `effort` — число рабочих действий (крафт может
/// выполнить несколько за один вызов).
fn apply_work_load(world: &mut World, actor: u64, effort: f32) {
    if effort <= 0.0 {
        return;
    }
    if let Some(entity) = world.entities.get_mut(actor) {
        entity.fatigue.add(WORK_FATIGUE * effort);
        let calories = entity.metabolism.work_cost() * effort;
        entity.hunger.spend(calories);
    }
}

/// Эффективная нагрузка действия с учётом эффективности инструмента:
/// чем эффективнее инструмент, тем меньше усилий требуется.
pub(crate) fn tool_load(base_load: f32, tool: Option<ItemKind>) -> f32 {
    let efficiency = tool.map_or(1.0, ItemKind::tool_efficiency);
    base_load / efficiency.max(0.1)
}

/// Долг усталости и расход сытости за результативное рабочее действие с
/// указанной нагрузкой (из спектра `WORK_LOAD_*`, уже с учётом инструмента).
pub(crate) fn add_work_fatigue(world: &mut World, actor: u64, load: f32) {
    apply_work_load(world, actor, load);
}

/// Нагрузка за `count` успешных крафтов; общее правило для захваченного
/// существа и ИИ.
pub(crate) fn add_craft_fatigue(world: &mut World, actor: u64, count: u32) {
    if count > 0 {
        apply_work_load(world, actor, WORK_LOAD_LIGHT * count as f32);
    }
}

/// Ум существа по id (только чтение).
pub fn mind(world: &World, actor: u64) -> Option<&HumanMind> {
    world.entities.get(actor)?.mind.as_deref()
}

/// Предмет в выбранном слоте хотбара существа.
pub fn selected_item(world: &World, actor: u64) -> Option<ItemKind> {
    mind(world, actor).and_then(|m| m.selected_item())
}

/// Стек с тегом в выбранном слоте хотбара существа.
pub fn selected_stack(world: &World, actor: u64) -> Option<ItemStack> {
    mind(world, actor).and_then(|m| m.selected_stack())
}

/// Позиция существа; `None` — существа с таким id нет.
pub fn pos_of(world: &World, actor: u64) -> Option<WorldPos> {
    Some(world.entities.get(actor)?.pos)
}

/// Тайл в пределах мира и радиуса взаимодействия от существа. Публичная
/// функция: правило «радиус как у добычи» применяется ко всем действиям
/// (выкладывание предметов, открытие станций, строительство).
pub fn reachable(world: &World, actor: u64, pos: TilePos) -> bool {
    let size = world.size.tiles() as i32;
    if pos.x < 0 || pos.y < 0 || pos.x >= size || pos.y >= size {
        return false;
    }
    let Some(from) = pos_of(world, actor) else {
        return false;
    };
    let center = WorldPos::of_tile_center(pos);
    let dx = center.x - from.x;
    let dy = center.y - from.y;
    // Сравнение квадратов: sqrt не нужен для проверки радиуса.
    dx * dx + dy * dy <= INTERACT_REACH * INTERACT_REACH
}

/// Тайл под непрерывной позицией. Движение зажато в [0, side], поэтому
/// floor корректен и на правой/нижней границе (тайл `side` — вне мира).
fn tile_of(pos: WorldPos) -> TilePos {
    TilePos {
        x: pos.x.floor() as i32,
        y: pos.y.floor() as i32,
    }
}

/// Вид рельефа в тайле. `None` — вне мира (считается сушей).
fn terrain_at_tile(world: &World, tile: TilePos) -> Option<TileType> {
    let size = world.size.tiles() as i32;
    if tile.x < 0 || tile.y < 0 || tile.x >= size || tile.y >= size {
        return None;
    }
    Some(world.terrain_kind(tile))
}

/// Вид рельефа под позицией. `None` — вне мира (считается сушей:
/// clamp в движении не даёт выйти за границы, а для тестов это честный
/// «не вода»).
pub fn terrain_at(world: &World, pos: WorldPos) -> Option<TileType> {
    terrain_at_tile(world, tile_of(pos))
}

mod building;
mod interact;
mod items;
mod movement;

pub use building::{break_building, build, enter_hut, exit_hut, sleep_in_hut, use_hut};
pub(crate) use building::ai_sleep_in_hut;
pub(crate) use interact::harvest_crop_at;
pub use interact::{graze, harvest_fruit, interact, sow, unplow};
pub use items::{drop_item, pickup_item, throw_items, throw_selected, throw_stack};
pub use movement::{eat_selected, step_direction};
#[cfg(test)]
pub use movement::tick_hunger;

/// Лежит ли тайл внутри мира.
fn in_bounds(world: &World, pos: TilePos) -> bool {
    world.contains_tile(pos)
}

/// RNG уборки урожая: зависит от seed мира, существа, тайла и тика, поэтому
/// детерминирован после загрузки сохранения и различается между попытками.
fn harvest_rng(seed: u64, actor: u64, pos: TilePos, tick: u64) -> SplitMix64 {
    let h = seed
        ^ (pos.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (pos.y as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ actor.wrapping_mul(0xD6E8_FEB8_6659_7B93)
        ^ tick.wrapping_mul(0x94D0_49BB_1331_11EB);
    SplitMix64::new(mix_seed(h, HARVEST_ROLL_SALT))
}

/// Детерминированный бросок [0, 1) от (seed, координаты тайла). Пахота
/// случается с тайлом один раз, поэтому тик не нужен: бросок стабильный
/// и воспроизводимый после загрузки сохранения.
pub(crate) fn dig_roll(seed: u64, pos: TilePos) -> f32 {
    let mut h = seed
        ^ (pos.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (pos.y as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = h.wrapping_mul(0xD6E8_FEB8_6659_7B93);
    h ^= h >> 32;
    (h >> 40) as f32 / (1u32 << 24) as f32
}

/// Детерминированный бросок [0, 1) от (seed, тайл, тик, соль) для
/// повторяемых действий. `salt` разводит независимые правила на одном
/// тайле; тик входит в хэш, поэтому каждая попытка получает новый бросок,
/// а воспроизводимость после загрузки сохранения сохраняется.
pub(crate) fn action_roll(seed: u64, pos: TilePos, tick: u64, salt: u64) -> f32 {
    let mut h = seed
        ^ (pos.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (pos.y as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ tick.wrapping_mul(0x94D0_49BB_1331_11EB)
        ^ salt;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_7B93);
    h ^= h >> 32;
    (h >> 40) as f32 / (1u32 << 24) as f32
}
