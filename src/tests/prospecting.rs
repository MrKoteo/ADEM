//! Тесты геологического молотка: порог, список руд, приоритет, шахта.

use crate::simulation::commands::{Command, CommandQueue};
use crate::simulation::crafts::CraftBook;
use crate::simulation::dirty::DirtyTiles;
use crate::simulation::entities::EntityKind;
use crate::simulation::items::{ItemKind, ItemStack};
use crate::simulation::mine;
use crate::simulation::notices::WorldNotice;
use crate::simulation::objects::{BuildingKind, WorldObject};
use crate::simulation::prospecting;
use crate::simulation::scheduler::Scheduler;
use crate::simulation::tile::{ResourceKind, TileType};
use crate::simulation::world::{TilePos, World, WorldPos, WorldSize};

fn setup() -> (World, u64, TilePos) {
    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 128, y: 128 };
    world.set_terrain(pos, TileType::Stone);
    let actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(pos));
    {
        let mind = world
            .entities
            .get_mut(actor)
            .unwrap()
            .mind
            .as_mut()
            .unwrap();
        mind.inventory.items[0] =
            Some(ItemStack::new(ItemKind::ProspectingHammerCopper, 1));
        mind.selected_slot = 0;
    }
    (world, actor, pos)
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

#[test]
fn copper_hammer_reports_only_ores_above_four_percent() {
    assert_eq!(
        prospecting::profile(ItemKind::ProspectingHammerCopper)
            .unwrap()
            .ores,
        &[ResourceKind::Copper, ResourceKind::Tin]
    );
    assert!((prospecting::content_percent(10_000) - 7.629).abs() < 0.01);

    let (mut world, actor, pos) = setup();
    world.set_resource(pos, ResourceKind::Copper, 10_000);
    world.set_resource(pos, ResourceKind::Tin, 5_243);
    world.set_resource(pos, ResourceKind::Clay, 40_000);

    let mut queue = CommandQueue::default();
    queue.push(Command::PlayerProspect { pos });
    apply(&mut queue, &mut world, actor, 0);

    match world.notices.last() {
        Some(WorldNotice::ProspectFound { actor: id, deposits }) => {
            assert_eq!(*id, actor);
            assert_eq!(deposits[0], (ResourceKind::Copper, 10_000));
            assert_eq!(deposits[1], (ResourceKind::Tin, 5_243));
            assert_eq!(deposits.len(), 2);
        }
        other => panic!("ожидалось ProspectFound, получено {other:?}"),
    }
}

#[test]
fn copper_hammer_respects_threshold_strictly_and_reports_none() {
    let (mut world, actor, pos) = setup();
    world.set_resource(pos, ResourceKind::Copper, 5_242);
    let mut queue = CommandQueue::default();
    queue.push(Command::PlayerProspect { pos });
    apply(&mut queue, &mut world, actor, 0);
    assert!(matches!(
        world.notices.last(),
        Some(WorldNotice::ProspectNone { actor: id }) if *id == actor
    ));

    world.notices.clear();
    world.set_resource(pos, ResourceKind::Copper, 5_243);
    queue.push(Command::PlayerProspect { pos });
    apply(&mut queue, &mut world, actor, 20);
    assert!(matches!(
        world.notices.last(),
        Some(WorldNotice::ProspectFound { .. })
    ));
}

#[test]
fn hammer_can_prospect_only_built_sections_inside_mine() {
    let (mut world, actor, pos) = setup();
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Mine)));
    assert!(mine::enter_mine(&mut world, actor, pos));
    let tunnel = TilePos { x: pos.x + 1, y: pos.y };
    world.set_terrain(tunnel, TileType::Stone);
    world.set_resource(tunnel, ResourceKind::Tin, 20_000);
    let unbuilt = TilePos { x: pos.x - 1, y: pos.y };
    world.set_resource(unbuilt, ResourceKind::Copper, 20_000);

    assert!(!prospecting::prospect(&mut world, actor, unbuilt, 0));
    assert!(world.notices.is_empty());

    assert!(!prospecting::prospect(&mut world, actor, tunnel, 0));
    assert!(world.notices.is_empty());

    assert!(world.mines.insert_tunnel(tunnel));
    assert!(prospecting::prospect(&mut world, actor, tunnel, 1));
    assert!(matches!(
        world.notices.last(),
        Some(WorldNotice::ProspectFound { deposits, .. })
            if deposits == &vec![(ResourceKind::Tin, 20_000)]
    ));
}

#[test]
fn hammer_uses_cooldown_and_small_fatigue() {
    let (mut world, actor, pos) = setup();
    world.set_resource(pos, ResourceKind::Copper, 20_000);
    let fatigue_before = world.entities.get(actor).unwrap().fatigue.value();
    assert!(prospecting::prospect(&mut world, actor, pos, 0));
    assert!(!prospecting::prospect(&mut world, actor, pos, 1));
    assert!(world.entities.get(actor).unwrap().fatigue.value() > fatigue_before);
    assert!(prospecting::prospect(&mut world, actor, pos, 10));
}
