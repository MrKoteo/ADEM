//! Тесты шахты: цена, вход/выход, добыча, туннели, сохранение.

use crate::simulation::actions;
use crate::simulation::commands::{Command, CommandQueue};
use crate::simulation::crafts::CraftBook;
use crate::simulation::dirty::DirtyTiles;
use crate::simulation::entities::EntityKind;
use crate::simulation::items::{ItemKind, ItemStack, MISC_SLOTS, MAX_STACK};
use crate::simulation::mine;
use crate::simulation::notices::WorldNotice;
use crate::simulation::objects::{BuildingKind, WorldObject};
use crate::simulation::scheduler::Scheduler;
use crate::simulation::tile::{ResourceKind, TileType};
use crate::simulation::world::{TilePos, World, WorldPos, WorldSize};

fn setup() -> (World, u64, TilePos) {
    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 128, y: 128 };
    world.set_terrain(pos, TileType::Grass);
    let actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(pos));
    (world, actor, pos)
}

fn mind_mut(world: &mut World, actor: u64) -> &mut crate::simulation::HumanMind {
    world
        .entities
        .get_mut(actor)
        .unwrap()
        .mind
        .as_mut()
        .unwrap()
}

fn apply(queue: &mut CommandQueue, world: &mut World, actor: u64, tick: u64) {
    let mut dirty = DirtyTiles::default();
    queue.apply_all(
        world,
        Some(actor),
        &mut dirty,
        &mut Scheduler::default(),
        tick,
        &CraftBook::default(),
    );
}

fn give_tunnel_materials(world: &mut World, actor: u64, tunnels: u32) {
    let mind = mind_mut(world, actor);
    mind.inventory.add(ItemKind::TreeLog, 20 * tunnels);
    mind.inventory.add(ItemKind::Cordage, 40 * tunnels);
}

fn select_pickaxe(world: &mut World, actor: u64, kind: ItemKind) {
    let mind = mind_mut(world, actor);
    mind.inventory.items[0] = Some(ItemStack::new(kind, 1));
    mind.selected_slot = 0;
}

fn count_of(world: &World, actor: u64, kind: ItemKind) -> u32 {
    world
        .entities
        .get(actor)
        .unwrap()
        .mind
        .as_ref()
        .unwrap()
        .inventory
        .count_of(kind)
}

#[test]
fn mine_build_deducts_full_cost() {
    let (mut world, actor, pos) = setup();
    {
        let mind = mind_mut(&mut world, actor);
        mind.inventory.add(ItemKind::TreeLog, 40);
        mind.inventory.add(ItemKind::Rock, 40);
        mind.inventory.add(ItemKind::Stick, 40);
        mind.inventory.add(ItemKind::Cordage, 100);
    }
    let mut queue = CommandQueue::default();
    queue.push(Command::PlayerBuild {
        pos,
        kind: BuildingKind::Mine,
    });
    apply(&mut queue, &mut world, actor, 0);

    assert_eq!(
        world.object_at(pos),
        Some(&WorldObject::building(BuildingKind::Mine))
    );
    for kind in [
        ItemKind::TreeLog,
        ItemKind::Rock,
        ItemKind::Stick,
        ItemKind::Cordage,
    ] {
        assert_eq!(count_of(&world, actor, kind), 0);
    }
}

#[test]
fn mine_enter_sets_selection_and_exit_clears_it() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));

    let mut queue = CommandQueue::default();
    queue.push(Command::PlayerUseMine { pos });
    apply(&mut queue, &mut world, actor, 0);
    assert_eq!(mine::inside_mine(&world, actor), Some(pos));
    assert_eq!(
        mind_mut(&mut world, actor).mine_selection,
        Some(crate::simulation::PackedTilePos::from_tile(pos))
    );

    queue.push(Command::PlayerUseMine { pos });
    apply(&mut queue, &mut world, actor, 1);
    assert_eq!(mine::inside_mine(&world, actor), None);
    assert_eq!(mind_mut(&mut world, actor).mine_selection, None);
}

#[test]
fn mine_requires_pickaxe_with_sufficient_efficiency() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));

    select_pickaxe(&mut world, actor, ItemKind::PickaxePrimal);
    assert!(!mine::mine_extract(&mut world, actor, 0));
    assert!(matches!(
        world.notices.last(),
        Some(WorldNotice::PickaxeRequired { actor: id }) if *id == actor
    ));

    world.notices.clear();
    select_pickaxe(&mut world, actor, ItemKind::PickaxeCopper);
    assert!(mine::mine_extract(&mut world, actor, 0));
}

#[test]
fn mine_extracts_ore_using_formula_and_depletes_deposit() {
    assert!((mine::mine_ore_chance(10_000, 1.5) - 0.05722).abs() < 0.001);
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));
    select_pickaxe(&mut world, actor, ItemKind::PickaxeCopper);
    world.set_resource(pos, ResourceKind::Copper, u16::MAX);

    let mut extracted_tick = None;
    for tick in 0..1_000 {
        let before = count_of(&world, actor, ItemKind::RawCopper);
        if mine::mine_extract(&mut world, actor, tick)
            && count_of(&world, actor, ItemKind::RawCopper) > before
        {
            extracted_tick = Some(tick);
            break;
        }
    }
    assert!(extracted_tick.is_some(), "добыча меди должна произойти");
    assert_eq!(world.resource_amount(pos, ResourceKind::Copper), u16::MAX - 1);
    assert_eq!(count_of(&world, actor, ItemKind::RawCopper), 1);
}

#[test]
fn mine_yields_stone_from_tile_without_ore() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));
    select_pickaxe(&mut world, actor, ItemKind::PickaxeCopper);

    assert!(mine::mine_extract(&mut world, actor, 7));
    assert_eq!(count_of(&world, actor, ItemKind::Rock), 1);
}

#[test]
fn mine_does_not_extract_when_inventory_is_full() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));
    select_pickaxe(&mut world, actor, ItemKind::PickaxeCopper);
    {
        let mind = mind_mut(&mut world, actor);
        for slot in mind.inventory.items.iter_mut().take(MISC_SLOTS).skip(1) {
            *slot = Some(ItemStack::new(ItemKind::Rock, MAX_STACK));
        }
    }
    assert!(!mine::mine_extract(&mut world, actor, 3));
    assert!(matches!(
        world.notices.last(),
        Some(WorldNotice::InventoryFull { actor: id }) if *id == actor
    ));
    assert_eq!(count_of(&world, actor, ItemKind::Rock), MAX_STACK * 7);
    assert_eq!(count_of(&world, actor, ItemKind::RawCopper), 0);
}

#[test]
fn tunnel_expansion_costs_materials_and_keeps_territory_connected() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));
    give_tunnel_materials(&mut world, actor, 1);

    let target = TilePos { x: pos.x + 1, y: pos.y };
    world.set_terrain(target, TileType::Grass);
    world.set_object(target, Some(WorldObject::tree()));
    assert!(mine::mine_can_expand(&world, pos, target));
    assert!(mine::expand_mine(&mut world, actor, target));

    assert!(world.mines.is_tunnel(target));
    assert!(mine::mine_territory(&world, pos).contains(&target));
    assert_eq!(count_of(&world, actor, ItemKind::TreeLog), 0);
    assert_eq!(count_of(&world, actor, ItemKind::Cordage), 0);
    assert!(mine::select_mine_section(&mut world, actor, target));
    assert_eq!(
        mine::selected_mine_section(&world, actor),
        Some((pos, target))
    );
}

#[test]
fn tunnel_candidates_block_deep_water_and_respect_distance_limit() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));
    let deep = TilePos { x: pos.x - 1, y: pos.y };
    world.set_terrain(deep, TileType::DeepWater);
    let shallow = TilePos { x: pos.x, y: pos.y - 1 };
    world.set_terrain(shallow, TileType::Water);

    let candidates = mine::mine_tunnel_candidates(&world, pos);
    assert!(candidates
        .iter()
        .any(|c| c.pos == deep && !c.allowed));
    assert!(candidates
        .iter()
        .any(|c| c.pos == shallow && c.allowed));
    assert!(!mine::mine_can_expand(&world, pos, deep));
    assert!(mine::mine_can_expand(&world, pos, shallow));

    give_tunnel_materials(&mut world, actor, 11);
    for step in 1..=mine::MINE_MAX_DISTANCE_TILES {
        let tile = TilePos {
            x: pos.x + step,
            y: pos.y,
        };
        world.set_terrain(tile, TileType::Grass);
        assert!(mine::expand_mine(&mut world, actor, tile), "шаг {step}");
    }
    let too_far = TilePos {
        x: pos.x + mine::MINE_MAX_DISTANCE_TILES + 1,
        y: pos.y,
    };
    world.set_terrain(too_far, TileType::Grass);
    assert!(!mine::mine_can_expand(&world, pos, too_far));
    let before_logs = count_of(&world, actor, ItemKind::TreeLog);
    assert!(!mine::expand_mine(&mut world, actor, too_far));
    assert_eq!(count_of(&world, actor, ItemKind::TreeLog), before_logs);
}

#[test]
fn tunnels_survive_mine_destruction_and_are_rediscovered() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));
    let target = TilePos { x: pos.x + 1, y: pos.y };
    world.set_terrain(target, TileType::Grass);
    give_tunnel_materials(&mut world, actor, 1);
    assert!(mine::expand_mine(&mut world, actor, target));
    assert!(mine::exit_mine(&mut world, actor));

    for tick in 0..=actions::BUILDING_BREAK_TICKS {
        if actions::break_building(&mut world, actor, pos, tick) {
            break;
        }
    }
    assert!(world.object_at(pos).is_none());
    assert!(world.mines.is_tunnel(target));
    assert!(mine::mine_territory(&world, pos).is_empty());

    {
        let mind = mind_mut(&mut world, actor);
        mind.inventory.add(ItemKind::TreeLog, 40);
        mind.inventory.add(ItemKind::Rock, 40);
        mind.inventory.add(ItemKind::Stick, 40);
        mind.inventory.add(ItemKind::Cordage, 100);
    }
    assert!(actions::build(&mut world, actor, pos, BuildingKind::Mine));
    assert!(mine::mine_territory(&world, pos).contains(&target));
    assert!(mine::enter_mine(&mut world, actor, pos));
    assert!(mine::select_mine_section(&mut world, actor, target));
}

#[test]
fn mine_state_and_multiple_resource_layers_survive_save() {
    use crate::simulation::save::{load_game, save_game};
    use crate::simulation::time::GameClock;

    let (mut world, _actor, pos) = setup();
    let tile = TilePos { x: 5, y: 7 };
    world.set_terrain(tile, TileType::Stone);
    world.set_resource(tile, ResourceKind::Copper, 12_345);
    world.set_resource(tile, ResourceKind::Tin, 5_243);
    world.set_resource(tile, ResourceKind::Clay, 40);
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    let tunnel = TilePos { x: pos.x + 2, y: pos.y };
    assert!(world.mines.insert_tunnel(tunnel));

    let bytes = save_game(
        &world,
        &GameClock { tick: 0 },
        &Scheduler::default(),
        "0.6.0",
    );
    let loaded = load_game(&bytes).expect("сохранение должно читаться");

    assert_eq!(loaded.world.chunks, world.chunks);
    assert_eq!(loaded.world.resource_amount(tile, ResourceKind::Copper), 12_345);
    assert_eq!(loaded.world.resource_amount(tile, ResourceKind::Tin), 5_243);
    assert_eq!(loaded.world.resource_amount(tile, ResourceKind::Clay), 40);
    assert_eq!(loaded.world.resource_amount(tile, ResourceKind::Copper), 12_345);
    assert!(loaded.world.mines.is_tunnel(tunnel));
    assert_eq!(loaded.world.mines.sorted_tunnels(), vec![tunnel]);
}

#[test]
fn resource_layers_remove_empty_tiles_and_chunks() {
    let (mut world, _actor, pos) = setup();
    assert!(world.chunk(crate::simulation::ChunkPos { x: 8, y: 8 }).resources().is_none());
    world.set_resource(pos, ResourceKind::Copper, 100);
    world.set_resource(pos, ResourceKind::Tin, 200);
    assert_eq!(world.resource_amount(pos, ResourceKind::Copper), 100);
    assert_eq!(world.resource_amount(pos, ResourceKind::Tin), 200);
    world.set_resource(pos, ResourceKind::Copper, 0);
    assert_eq!(world.resource_amount(pos, ResourceKind::Copper), 0);
    assert_eq!(world.resource_amount(pos, ResourceKind::Tin), 200);
    world.set_resource(pos, ResourceKind::Tin, 0);
    assert!(world.chunk(crate::simulation::ChunkPos { x: 8, y: 8 }).resources().is_none());
}
