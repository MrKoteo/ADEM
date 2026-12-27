//! Геологический молоток: поиск руд в тайле по профилю инструмента.

use super::actions;
use super::fatigue::WORK_LOAD_VERY_LIGHT;
use super::items::{HAND_ATTACK, ItemKind};
use super::mine;
use super::notices::WorldNotice;
use super::objects::{BuildingKind, ObjectKind};
use super::tile::ResourceKind;
use super::world::{TilePos, World};

/// Знаменатель доли содержания: `ore_count / 2^17 * 100`.
pub const PROSPECT_CONTENT_SCALE: f32 = (1_u32 << 17) as f32;

/// Порог медного геомолотка: руда показывается только выше 4%.
pub const COPPER_PROSPECT_THRESHOLD_PERCENT: f32 = 4.0;

/// Профиль геомолотка: порог в процентах и доступные для поиска руды.
#[derive(Clone, Copy, Debug)]
pub struct ProspectProfile {
    pub threshold_percent: f32,
    pub ores: &'static [ResourceKind],
}

const COPPER_PROSPECT_ORES: &[ResourceKind] = &[ResourceKind::Copper, ResourceKind::Tin];

/// Профиль геомолотка по виду предмета; `None` — предмет не геомолоток.
pub fn profile(item: ItemKind) -> Option<&'static ProspectProfile> {
    match item {
        ItemKind::ProspectingHammerCopper => Some(&ProspectProfile {
            threshold_percent: COPPER_PROSPECT_THRESHOLD_PERCENT,
            ores: COPPER_PROSPECT_ORES,
        }),
        _ => None,
    }
}

/// Примерный процент содержания руды в тайле.
pub fn content_percent(amount: u16) -> f32 {
    amount as f32 / PROSPECT_CONTENT_SCALE * 100.0
}

fn prospect_mind(world: &World, actor: u64) -> Option<&super::entities::HumanMind> {
    world.entities.get(actor)?.mind.as_deref()
}

fn prospect_mind_mut(world: &mut World, actor: u64) -> Option<&mut super::entities::HumanMind> {
    world.entities.get_mut(actor)?.mind.as_deref_mut()
}

/// ПКМ геомолотком по тайлу: проверяет цель, считает найденные руды и
/// отправляет результат уведомлением. Внутри шахты доступны только тайлы
/// её территории; снаружи — тайл в радиусе взаимодействия.
pub fn prospect(world: &mut World, actor: u64, pos: TilePos, tick: u64) -> bool {
    let Some(item) = actions::selected_item(world, actor) else {
        return false;
    };
    let Some(profile) = profile(item) else {
        return false;
    };
    let entity = match world.entities.get(actor) {
        Some(entity) => entity,
        None => return false,
    };
    if let Some((building, building_pos)) = entity.inside_building_kind(world) {
        if building != BuildingKind::Mine {
            return false;
        }
        if world
            .object_at(building_pos)
            .is_none_or(|obj| obj.kind != ObjectKind::Building(BuildingKind::Mine))
        {
            return false;
        }
        if !mine::mine_territory_contains(world, building_pos, pos) {
            return false;
        }
    } else if !actions::reachable(world, actor, pos) {
        return false;
    }
    if tick < prospect_mind(world, actor).map_or(u64::MAX, |mind| mind.attack_ready_tick) {
        return false;
    }
    if let Some(mind) = prospect_mind_mut(world, actor) {
        mind.attack_ready_tick = tick + HAND_ATTACK.cooldown_ticks;
    }
    actions::add_work_fatigue(
        world,
        actor,
        actions::tool_load(WORK_LOAD_VERY_LIGHT, Some(item)),
    );

    let mut found = Vec::new();
    for &kind in profile.ores {
        let amount = world.resource_amount(pos, kind);
        if content_percent(amount) > profile.threshold_percent {
            found.push((kind, amount));
        }
    }
    if found.is_empty() {
        world.push_notice(WorldNotice::ProspectNone { actor });
    } else {
        world.push_notice(WorldNotice::ProspectFound {
            actor,
            deposits: found,
        });
    }
    true
}
