//! Шахта: вход/выход, добыча из выбранной секции, территория туннелей.
//!
//! Туннели — постоянные подземные клетки мира без владельца: переживают
//! разрушение здания шахты. Территория шахты — её тайл и связная сеть
//! туннелей в пределах `MINE_MAX_DISTANCE_TILES`; новая шахта рядом со
//! старой сетью обнаруживает связные туннели автоматически.

use std::collections::{HashSet, VecDeque};

use super::actions;
use super::entities::{HumanMind, SimEntity};
use super::fatigue::{WORK_LOAD_HEAVY, WORK_LOAD_LIGHT};
use super::items::{ItemKind, ToolClass};
use super::notices::WorldNotice;
use super::objects::{BuildingKind, ObjectKind};
use super::rng::{SplitMix64, mix_seed};
use super::tile::{ResourceKind, TileType};
use super::world::{PackedTilePos, TilePos, World, WorldPos};

/// Цена одного туннеля шахты.
pub const MINE_TUNNEL_COST: &[(ItemKind, u32)] = &[
    (ItemKind::TreeLog, 20),
    (ItemKind::Cordage, 40),
];

/// Максимальное удаление туннеля от здания шахты (манхэттенское расстояние).
pub const MINE_MAX_DISTANCE_TILES: i32 = 10;

/// Минимальная эффективность кирки для добычи в шахте.
pub const MINE_MIN_PICKAXE_EFFICIENCY: f32 = 1.5;

/// Доля породы, которая всегда остаётся камнем: суммарный шанс руды
/// ограничен этим значением.
pub const MINE_MAX_ORE_CHANCE: f32 = 0.5;

/// Соль RNG добычи в шахте.
const MINE_ROLL_SALT: u64 = 0x4D49_4E45_524F_4C4C;

/// Постоянные подземные клетки туннелей мира.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MineStore {
    tunnels: HashSet<PackedTilePos>,
}

impl MineStore {
    pub fn is_tunnel(&self, pos: TilePos) -> bool {
        PackedTilePos::new(pos).is_some_and(|pos| self.tunnels.contains(&pos))
    }

    pub fn insert_tunnel(&mut self, pos: TilePos) -> bool {
        PackedTilePos::new(pos).is_some_and(|pos| self.tunnels.insert(pos))
    }

    pub fn len(&self) -> usize {
        self.tunnels.len()
    }

    pub fn tunnels(&self) -> impl Iterator<Item = TilePos> + '_ {
        self.tunnels.iter().map(|pos| pos.unpack())
    }

    /// Туннели, отсортированные по (y, x) — для детерминированной записи.
    pub fn sorted_tunnels(&self) -> Vec<TilePos> {
        let mut tiles: Vec<TilePos> = self.tunnels().collect();
        tiles.sort_unstable_by_key(|pos| (pos.y, pos.x));
        tiles
    }

    pub fn memory_bytes(&self) -> u64 {
        let entries = self.tunnels.capacity() as u64;
        entries * (std::mem::size_of::<PackedTilePos>() as u64 + 1) * 8 / 7
    }
}

/// Кандидат на прокопку туннеля: координаты и допустимость (ложь — красная
/// подсветка, вода/лава).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MineTunnelCandidate {
    pub pos: TilePos,
    pub allowed: bool,
}

/// Закрытая для территории вода и лава: средняя/глубокая вода и лава.
pub fn tunnel_terrain_blocked(kind: TileType) -> bool {
    matches!(kind, TileType::DeepWater | TileType::Ocean | TileType::Lava)
}

fn mind(world: &World, actor: u64) -> Option<&HumanMind> {
    world.entities.get(actor)?.mind.as_deref()
}

fn mind_mut(world: &mut World, actor: u64) -> Option<&mut HumanMind> {
    world.entities.get_mut(actor)?.mind.as_deref_mut()
}

/// Тайл здания шахты, внутри которого находится существо.
pub fn mine_of_entity(entity: &SimEntity, world: &World) -> Option<TilePos> {
    entity
        .inside_building_kind(world)
        .filter(|(kind, _)| *kind == BuildingKind::Mine)
        .map(|(_, pos)| pos)
}

pub fn inside_mine(world: &World, actor: u64) -> Option<TilePos> {
    let entity = world.entities.get(actor)?;
    mine_of_entity(entity, world)
}

fn manhattan(a: TilePos, b: TilePos) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}

fn object_is_mine(world: &World, pos: TilePos) -> bool {
    world.contains_tile(pos)
        && world
            .object_at(pos)
            .is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Mine))
}

/// Связная сеть туннелей, достижимая от здания шахты в пределах радиуса.
pub fn mine_territory(world: &World, mine: TilePos) -> Vec<TilePos> {
    let mut territory = Vec::new();
    if !object_is_mine(world, mine) {
        return territory;
    }
    territory.push(mine);
    let mut visited = HashSet::new();
    visited.insert(PackedTilePos::from_tile(mine));
    let mut queue = VecDeque::new();
    queue.push_back(mine);
    while let Some(pos) = queue.pop_front() {
        for next in [
            TilePos { x: pos.x + 1, y: pos.y },
            TilePos { x: pos.x - 1, y: pos.y },
            TilePos { x: pos.x, y: pos.y + 1 },
            TilePos { x: pos.x, y: pos.y - 1 },
        ] {
            if !world.contains_tile(next) || manhattan(mine, next) > MINE_MAX_DISTANCE_TILES {
                continue;
            }
            if !world.mines.is_tunnel(next) {
                continue;
            }
            if let Some(key) = PackedTilePos::new(next)
                && visited.insert(key)
            {
                territory.push(next);
                queue.push_back(next);
            }
        }
    }
    territory
}

pub fn mine_territory_contains(world: &World, mine: TilePos, pos: TilePos) -> bool {
    mine_territory(world, mine).contains(&pos)
}

/// Тайлы, соседние с территорией, куда можно расширить шахту, либо
/// заблокированные вода/лава (для красной подсветки).
pub fn mine_tunnel_candidates(world: &World, mine: TilePos) -> Vec<MineTunnelCandidate> {
    let territory = mine_territory(world, mine);
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for tile in &territory {
        for next in [
            TilePos { x: tile.x + 1, y: tile.y },
            TilePos { x: tile.x - 1, y: tile.y },
            TilePos { x: tile.x, y: tile.y + 1 },
            TilePos { x: tile.x, y: tile.y - 1 },
        ] {
            if !world.contains_tile(next)
                || manhattan(mine, next) > MINE_MAX_DISTANCE_TILES
                || territory.contains(&next)
                || world.mines.is_tunnel(next)
            {
                continue;
            }
            let Some(key) = PackedTilePos::new(next) else {
                continue;
            };
            if !seen.insert(key) {
                continue;
            }
            let allowed = !tunnel_terrain_blocked(world.terrain_kind(next));
            result.push(MineTunnelCandidate { pos: next, allowed });
        }
    }
    result.sort_unstable_by_key(|candidate| (candidate.pos.y, candidate.pos.x));
    result
}

pub fn mine_can_expand(world: &World, mine: TilePos, pos: TilePos) -> bool {
    mine_tunnel_candidates(world, mine)
        .iter()
        .any(|candidate| candidate.pos == pos && candidate.allowed)
}

/// Вход в шахту по ПКМ (повторный вызов внутри этой же шахты — выход).
pub fn use_mine(world: &mut World, actor: u64, pos: TilePos) -> bool {
    if inside_mine(world, actor) == Some(pos) {
        return exit_mine(world, actor);
    }
    enter_mine(world, actor, pos)
}

/// Вход в шахту: существо скрывается внутри, выбор секции — сам тайл шахты.
pub fn enter_mine(world: &mut World, actor: u64, pos: TilePos) -> bool {
    let Some(entity) = world.entities.get(actor) else {
        return false;
    };
    if !entity.kind.is_sentient() || entity.inside_building_kind(world).is_some() {
        return false;
    }
    if !object_is_mine(world, pos) || !actions::reachable(world, actor, pos) {
        return false;
    }
    let center = WorldPos::of_tile_center(pos);
    let Some(entity) = world.entities.get_mut(actor) else {
        return false;
    };
    if let Some(facing) = crate::simulation::entities::screen_facing(center.x - entity.pos.x, center.y - entity.pos.y)
    {
        entity.facing = facing;
    }
    entity.state = crate::simulation::entities::EntityState::Lying;
    entity.state_ticks = 0;
    entity.state_duration = actions::HUT_STAY_TICKS.max(1);
    entity.pos = center;
    entity.prev_pos = center;
    entity.target = center;
    entity.stuck_ticks = 0;
    entity.sleeping = false;
    if let Some(mind) = entity.mind.as_deref_mut() {
        mind.mine_selection = Some(PackedTilePos::from_tile(pos));
    }
    world.entities.refresh_render_index(actor);
    true
}

/// Выход из шахты; выбор секции сбрасывается.
pub fn exit_mine(world: &mut World, actor: u64) -> bool {
    if inside_mine(world, actor).is_none() {
        return false;
    }
    let Some(entity) = world.entities.get_mut(actor) else {
        return false;
    };
    entity.wake();
    entity.state = crate::simulation::entities::EntityState::Standing;
    entity.state_ticks = 0;
    entity.state_duration = crate::simulation::time::TICKS_PER_SEC as u64;
    entity.target = entity.pos;
    entity.stuck_ticks = 0;
    if let Some(mind) = entity.mind.as_deref_mut() {
        mind.mine_selection = None;
    }
    true
}

/// Сбрасывает транзиентный выбор секции (выход движением и т.п.).
pub(crate) fn clear_mine_selection(entity: &mut SimEntity) {
    if let Some(mind) = entity.mind.as_deref_mut() {
        mind.mine_selection = None;
    }
}

pub fn select_mine_section(world: &mut World, actor: u64, pos: TilePos) -> bool {
    let Some(mine) = inside_mine(world, actor) else {
        return false;
    };
    if !mine_territory_contains(world, mine, pos) {
        return false;
    }
    let Some(mind) = mind_mut(world, actor) else {
        return false;
    };
    mind.mine_selection = Some(PackedTilePos::from_tile(pos));
    true
}

/// Текущая выбранная секция существа внутри шахты; по умолчанию — тайл шахты.
pub fn selected_mine_section(world: &World, actor: u64) -> Option<(TilePos, TilePos)> {
    let mine = inside_mine(world, actor)?;
    let selected = mind(world, actor)
        .and_then(|m| m.mine_selection)
        .map(PackedTilePos::unpack)
        .filter(|pos| mine_territory_contains(world, mine, *pos))
        .unwrap_or(mine);
    Some((mine, selected))
}

/// Прокладывает туннель из соседнего допустимого тайла за плату.
pub fn expand_mine(world: &mut World, actor: u64, pos: TilePos) -> bool {
    let Some(mine) = inside_mine(world, actor) else {
        return false;
    };
    if !mine_can_expand(world, mine, pos) {
        return false;
    }
    let paid = mind_mut(world, actor)
        .is_some_and(|mind| mind.inventory.take_cost(MINE_TUNNEL_COST));
    if !paid {
        world.push_notice(WorldNotice::NotEnoughMaterials { actor });
        return false;
    }
    world.mines.insert_tunnel(pos);
    actions::add_work_fatigue(
        world,
        actor,
        actions::tool_load(WORK_LOAD_LIGHT, None),
    );
    true
}

/// Шанс добыть руду вида `kind` из тайла с запасом `amount` инструментом
/// эффективности `efficiency` (до ограничения общего шанса).
pub fn mine_ore_chance(amount: u16, efficiency: f32) -> f32 {
    let scale = (u16::MAX as f32) * 2.0;
    amount as f32 / scale * 0.5 * efficiency
}

fn mine_rng(seed: u64, actor: u64, pos: TilePos, tick: u64) -> SplitMix64 {
    let h = seed
        ^ (pos.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (pos.y as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ actor.wrapping_mul(0xD6E8_FEB8_6659_7B93)
        ^ tick.wrapping_mul(0x94D0_49BB_1331_11EB);
    SplitMix64::new(mix_seed(h, MINE_ROLL_SALT))
}

/// Добыча из выбранной секции шахты зажатой ЛКМ: случайно 1 камень или
/// 1 руда по шансам тайла; руда тратится, камень бесконечен.
pub fn mine_extract(world: &mut World, actor: u64, tick: u64) -> bool {
    let Some((_mine, target)) = selected_mine_section(world, actor) else {
        return false;
    };
    let Some(tool) = actions::selected_item(world, actor) else {
        world.push_notice(WorldNotice::PickaxeRequired { actor });
        return false;
    };
    if tool.tool_class() != Some(ToolClass::Pickaxe)
        || tool.tool_efficiency() < MINE_MIN_PICKAXE_EFFICIENCY
    {
        world.push_notice(WorldNotice::PickaxeRequired { actor });
        return false;
    }
    let efficiency = tool.tool_efficiency();

    let mut ores: [(ResourceKind, u16, f32); 2] = [(ResourceKind::None, 0, 0.0); 2];
    let mut ore_count = 0;
    let mut eligible = 0;
    for kind in ResourceKind::LAYERED {
        if !kind.is_ore() {
            continue;
        }
        let amount = world.resource_amount(target, kind);
        if amount == 0 {
            continue;
        }
        ore_count += 1;
        let hardness = kind.hardness().unwrap_or(f32::INFINITY);
        if efficiency >= hardness {
            ores[eligible] = (kind, amount, mine_ore_chance(amount, efficiency));
            eligible += 1;
        }
    }
    if ore_count > 0 && eligible == 0 {
        world.push_notice(WorldNotice::ToolTooWeak { actor });
        return false;
    }

    let raw_sum: f32 = ores[..eligible].iter().map(|entry| entry.2).sum();
    let total_ore = raw_sum.min(MINE_MAX_ORE_CHANCE);
    let mut rng = mine_rng(world.seed, actor, target, tick);
    let roll = rng.next_f32();
    let (item, mined_ore) = if eligible > 0 && roll < total_ore {
        let mut pick = rng.next_f32() * raw_sum;
        let mut chosen = ores[eligible - 1].0;
        for &(kind, _, chance) in &ores[..eligible] {
            if pick < chance {
                chosen = kind;
                break;
            }
            pick -= chance;
        }
        let Some(item) = ItemKind::from_resource(chosen) else {
            return false;
        };
        (item, Some(chosen))
    } else {
        (ItemKind::Rock, None)
    };

    let fits = mind(world, actor).is_some_and(|m| m.inventory.can_fit(item, 1));
    if !fits {
        world.push_notice(WorldNotice::InventoryFull { actor });
        return false;
    }
    if let Some(mind) = mind_mut(world, actor) {
        let left = mind.inventory.add(item, 1);
        debug_assert_eq!(left, 0);
    }
    if let Some(kind) = mined_ore {
        let remaining = world.resource_amount(target, kind).saturating_sub(1);
        world.set_resource(target, kind, remaining);
    }
    actions::add_work_fatigue(
        world,
        actor,
        actions::tool_load(WORK_LOAD_HEAVY, Some(tool)),
    );
    true
}


