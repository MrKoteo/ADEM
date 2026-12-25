//! Рыбалка: заброс удочки в воду, ожидание клёва, подсечка.
//!
//! Механика целиком детерминирована: момент клёва — бросок splitmix64 от
//! `(seed, существо, тайл поплавка, тик заброса)`, поэтому одинаковое
//! состояние мира всегда даёт одинаковую рыбалку. Состояние живёт в
//! `HumanMind::fishing` и является transient — в сейв не пишется, как и
//! кулдауны действий: после загрузки леска просто исчезает.
//!
//! Один заброс проходит три фазы:
//! - `Waiting` — поплавок в воде, ждём случайный момент клёва;
//! - `Biting` — окно подсечки; ПКМ ловит рыбу;
//! - `Missed` — окно пропущено; леска остаётся, но нужен новый заброс.

use super::actions::add_work_fatigue;
use super::fatigue::WORK_LOAD_LIGHT;
use super::items::{ItemKind, ItemStack, ToolClass};
use super::rng::{SplitMix64, mix_seed};
use super::time::TICKS_PER_SEC;
use super::world::{TilePos, World, WorldPos};

/// Максимальная дальность заброса от существа до поплавка, тайлов.
pub const CAST_RANGE_TILES: f32 = 4.0;

/// Насколько далеко можно отойти от поплавка, прежде чем леска оборвётся.
const LEASH_TILES: f32 = 4.5;

/// Минимальная и максимальная пауза до клёва, тиков.
const BITE_MIN_TICKS: u64 = 6 * TICKS_PER_SEC as u64;
const BITE_MAX_TICKS: u64 = 18 * TICKS_PER_SEC as u64;

/// Окно подсечки после начала клёва, тиков (1.5 с на x1).
pub const BITE_WINDOW_TICKS: u64 = 40;

/// Соль RNG клёва: отделяет поток рыбалки от прочих детерминированных
/// бросков (добыча, растительность).
const BITE_ROLL_SALT: u64 = 0x8A5C_2D1B_6F37_E9A1;

/// Фаза текущего заброса.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FishingPhase {
    /// Поплавок в воде, клёв ещё не начался.
    Waiting,
    /// Клёв идёт: в окне подсечки ПКМ ловит рыбу.
    Biting,
    /// Клёв пропущен: леска осталась, но рыба ушла.
    Missed,
}

/// Состояние рыбалки разумного существа. Transient: в сейв не пишется.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fishing {
    /// Тайл, куда заброшен поплавок.
    pub bobber: TilePos,
    pub phase: FishingPhase,
    /// Тик конца текущей фазы: начало клёва в `Waiting`, конец окна в
    /// `Biting`; в `Missed` не используется.
    pub phase_end_tick: u64,
    /// Тик начала последнего клёва. Рендер ловит смену значения и играет
    /// анимацию поплавка; 0 — клёва ещё не было.
    pub bite_tick: u64,
}

/// ПКМ по тайлу с удочкой в руке: заброс, подсечка или сматывание.
///
/// Поведение зависит от текущей фазы:
/// - клёв — рыба попадает в инвентарь, леска исчезает;
/// - ожидание — леска сматывается;
/// - пропущенный клёв — новый заброс в указанный тайл;
/// - лески нет — новый заброс.
pub fn use_rod(world: &mut World, actor: u64, target: TilePos, tick: u64) -> bool {
    let current = world
        .entities
        .get(actor)
        .and_then(|entity| entity.mind.as_ref())
        .and_then(|mind| mind.fishing);
    match current {
        Some(fishing) if fishing.phase == FishingPhase::Biting => {
            let caught = catch_fish(world, actor, tick);
            cancel(world, actor);
            caught
        }
        Some(fishing) if fishing.phase == FishingPhase::Waiting => {
            cancel(world, actor);
            true
        }
        _ => start_cast(world, actor, target, tick),
    }
}

/// Можно ли забросить удочку в тайл: в руке удочка, тайл — вода в пределах
/// дальности заброса.
pub fn can_cast(world: &World, actor: u64, target: TilePos) -> bool {
    let Some(entity) = world.entities.get(actor) else {
        return false;
    };
    let Some(mind) = entity.mind.as_ref() else {
        return false;
    };
    if mind.selected_item().and_then(|item| item.tool_class()) != Some(ToolClass::FishingRod) {
        return false;
    }
    if !in_bounds(world, target) || !world.terrain_kind(target).is_water() {
        return false;
    }
    entity
        .pos
        .dist_squared(WorldPos::of_tile_center(target))
        <= CAST_RANGE_TILES * CAST_RANGE_TILES
}

/// Тик рыбалки: переходы `Waiting → Biting → Missed` и обрыв лески, если
/// удочка убрана, поплавок перестал быть водой или существо ушло далеко.
pub fn tick(world: &mut World, actor: u64, tick: u64) {
    let (pos, rod_in_hand, mut fishing) = {
        let Some(entity) = world.entities.get(actor) else {
            return;
        };
        let Some(mind) = entity.mind.as_ref() else {
            return;
        };
        let Some(fishing) = mind.fishing else {
            return;
        };
        let rod_in_hand =
            mind.selected_item().and_then(|item| item.tool_class()) == Some(ToolClass::FishingRod);
        (entity.pos, rod_in_hand, fishing)
    };

    if !rod_in_hand {
        cancel(world, actor);
        return;
    }
    if pos.dist_squared(WorldPos::of_tile_center(fishing.bobber)) > LEASH_TILES * LEASH_TILES
        || !in_bounds(world, fishing.bobber)
        || !world.terrain_kind(fishing.bobber).is_water()
    {
        cancel(world, actor);
        return;
    }

    let changed = match fishing.phase {
        FishingPhase::Waiting if tick >= fishing.phase_end_tick => {
            fishing.phase = FishingPhase::Biting;
            fishing.bite_tick = tick;
            fishing.phase_end_tick = tick + BITE_WINDOW_TICKS;
            true
        }
        FishingPhase::Biting if tick >= fishing.phase_end_tick => {
            fishing.phase = FishingPhase::Missed;
            fishing.phase_end_tick = 0;
            true
        }
        _ => false,
    };
    if changed
        && let Some(mind) = world
            .entities
            .get_mut(actor)
            .and_then(|entity| entity.mind.as_mut())
    {
        mind.fishing = Some(fishing);
    }
}

/// Убирает леску (сматывание, смена предмета, обрыв, смерть).
pub fn cancel(world: &mut World, actor: u64) {
    if let Some(mind) = world
        .entities
        .get_mut(actor)
        .and_then(|entity| entity.mind.as_mut())
    {
        mind.fishing = None;
    }
}

/// Начинает заброс, если он возможен. Возвращает `true`, если леска
/// появилась.
fn start_cast(world: &mut World, actor: u64, target: TilePos, tick: u64) -> bool {
    if !can_cast(world, actor, target) {
        return false;
    }
    let delay = bite_delay(world.seed, actor, target, tick);
    let Some(mind) = world
        .entities
        .get_mut(actor)
        .and_then(|entity| entity.mind.as_mut())
    else {
        return false;
    };
    mind.fishing = Some(Fishing {
        bobber: target,
        phase: FishingPhase::Waiting,
        phase_end_tick: tick + delay,
        bite_tick: 0,
    });
    add_work_fatigue(world, actor, WORK_LOAD_LIGHT);
    true
}

/// Кладёт одну сырую рыбу в инвентарь. Если места нет — выбрасывает её
/// дроп-сущностью под существом: улов не исчезает «в никуда».
fn catch_fish(world: &mut World, actor: u64, tick: u64) -> bool {
    let Some(pos) = world.entities.get(actor).map(|entity| entity.pos) else {
        return false;
    };
    let leftover = {
        let Some(mind) = world
            .entities
            .get_mut(actor)
            .and_then(|entity| entity.mind.as_mut())
        else {
            return false;
        };
        mind.inventory.add(ItemKind::FishRaw, 1)
    };
    if leftover > 0 {
        world.item_entities.drop_stack(
            world.seed,
            pos,
            ItemStack::new(ItemKind::FishRaw, leftover),
            tick,
        );
    }
    add_work_fatigue(world, actor, WORK_LOAD_LIGHT);
    true
}

/// Случайная пауза до клёва, тиков. Поток зависит от seed мира, существа,
/// тайла поплавка и тика заброса — повторный заброс в то же место в тот же
/// тик даёт тот же результат, а любой другой — новый.
fn bite_delay(seed: u64, actor: u64, bobber: TilePos, tick: u64) -> u64 {
    let tile = ((bobber.x as u32 as u64) << 32) | bobber.y as u32 as u64;
    let mixed = mix_seed(seed, BITE_ROLL_SALT)
        ^ actor.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ tick.wrapping_mul(0xD6E8_FEB8_6659_FD93)
        ^ tile;
    let mut rng = SplitMix64::new(mixed);
    rng.next_range_inclusive(BITE_MIN_TICKS, BITE_MAX_TICKS)
}

/// Тайл внутри мира.
fn in_bounds(world: &World, pos: TilePos) -> bool {
    world.contains_tile(pos)
}
