//! Предметы с данными: хранилище тигля, перенос в окне тигля, ручная
//! формовка и сохранение встроенного хранилища.

use crate::simulation::commands::{Command, CommandQueue};
use crate::simulation::crafts::{CraftBook, CrafterKind};
use crate::simulation::dirty::DirtyTiles;
use crate::simulation::entities::EntityKind;
use crate::simulation::items::{ItemKind, ItemStack, ItemStorage, StoredStack};
use crate::simulation::scheduler::Scheduler;
use crate::simulation::world::{TilePos, World, WorldPos, WorldSize};

fn world_with_human() -> (World, TilePos, u64) {
    let mut world = World::new(WorldSize::new(256), 7);
    let pos = TilePos { x: 10, y: 10 };
    let actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(pos));
    (world, pos, actor)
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

fn crucible_with(storage: ItemStorage) -> ItemStack {
    let mut stack = ItemStack::new(ItemKind::CrucibleFired, 1);
    stack.set_storage(storage);
    stack
}

#[test]
fn crucible_move_item_respects_ore_and_slot_cap() {
    let (mut world, _pos, actor) = world_with_human();
    let mut storage = ItemStorage::empty();
    storage.set(0, None);
    mind_mut(&mut world, actor).inventory.items[0] = Some(crucible_with(storage));
    mind_mut(&mut world, actor).inventory.items[1] =
        Some(ItemStack::new(ItemKind::RawCopper, 15));
    mind_mut(&mut world, actor).inventory.items[2] =
        Some(ItemStack::new(ItemKind::Rock, 3));
    let slot = 0u8;
    let mut queue = CommandQueue::default();
    let mut dirty = DirtyTiles::default();
    let mut sched = Scheduler::default();
    let book = CraftBook::load_dir("data/crafts").book;

    // 15 руды в слот тигля: 10 помещается, 5 остаётся в инвентаре.
    queue.push(Command::CrucibleMoveItem {
        crucible_slot: slot,
        from: (crate::simulation::SLOT_AREA_PLAYER_MISC, 1),
        to: (0, 0),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    let mind = mind_mut(&mut world, actor);
    assert_eq!(mind.inventory.items[1].unwrap().count, 5);
    assert_eq!(
        mind.inventory.items[0].unwrap().storage().unwrap().get(0),
        Some(StoredStack {
            kind: ItemKind::RawCopper,
            count: 10
        })
    );

    // Слот полон: оставшиеся 5 не переносятся.
    queue.push(Command::CrucibleMoveItem {
        crucible_slot: slot,
        from: (crate::simulation::SLOT_AREA_PLAYER_MISC, 1),
        to: (0, 0),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    assert_eq!(mind_mut(&mut world, actor).inventory.items[1].unwrap().count, 5);

    // Не руду в хранилище положить нельзя.
    queue.push(Command::CrucibleMoveItem {
        crucible_slot: slot,
        from: (crate::simulation::SLOT_AREA_PLAYER_MISC, 2),
        to: (1, 0),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    assert_eq!(mind_mut(&mut world, actor).inventory.items[2].unwrap().count, 3);

    // Обратно в инвентарь: весь слот 10 руды.
    queue.push(Command::CrucibleMoveItem {
        crucible_slot: slot,
        from: (0, 0),
        to: (crate::simulation::SLOT_AREA_PLAYER_MISC, 3),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    let mind = mind_mut(&mut world, actor);
    assert_eq!(
        mind.inventory.items[3],
        Some(ItemStack::new(ItemKind::RawCopper, 10))
    );
    assert!(mind.inventory.items[0].unwrap().storage().is_none());

    // Переносить в слот самого тигля нельзя.
    mind_mut(&mut world, actor).inventory.items[4] =
        Some(ItemStack::new(ItemKind::RawCopper, 1));
    queue.push(Command::CrucibleMoveItem {
        crucible_slot: slot,
        from: (crate::simulation::SLOT_AREA_PLAYER_MISC, 4),
        to: (crate::simulation::SLOT_AREA_PLAYER_MISC, 0),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    assert_eq!(mind_mut(&mut world, actor).inventory.items[4].unwrap().count, 1);
    assert_eq!(
        mind_mut(&mut world, actor).inventory.items[0].unwrap().kind,
        ItemKind::CrucibleFired
    );
}

#[test]
fn manual_processing_takes_recipe_result_and_consumes_blank() {
    let load = CraftBook::load_dir("data/crafts");
    assert!(load.errors.is_empty(), "ошибки рецептов: {:?}", load.errors);
    let recipe = load
        .book
        .recipes_for(CrafterKind::ManualProcessing)
        .next()
        .expect("в данных есть рецепт ручной формовки");
    let (material, pattern) = recipe.manual_processing_pattern().unwrap();
    let result = recipe.result;
    let book = load.book;
    assert_eq!(material.blank_item(), ItemKind::MoldBlank);

    let (mut world, _pos, actor) = world_with_human();
    world.craft_book = book.clone();
    mind_mut(&mut world, actor).inventory.items[0] =
        Some(ItemStack::new(ItemKind::MoldBlank, 2));
    let mut queue = CommandQueue::default();
    let mut dirty = DirtyTiles::default();
    let mut sched = Scheduler::default();
    queue.push(Command::PlayerManualProcessing { slot: 0, pattern });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    let mind = mind_mut(&mut world, actor);
    assert_eq!(mind.inventory.items[0], Some(ItemStack::new(ItemKind::MoldBlank, 1)));
    assert_eq!(mind.inventory.count_of(result.kind), result.count);
}

#[test]
fn foundry_requires_smelting_knowledge_for_copper_casting() {
    use crate::simulation::containers::{
        container_at, FOUNDRY_CRUCIBLE, FOUNDRY_MOLD, SLOT_AREA_PLAYER_MISC,
    };
    use crate::simulation::knowledge::KnowledgeCatalog;
    use crate::simulation::objects::{BuildingKind, WorldObject};

    let (mut world, pos, actor) = world_with_human();
    let book = CraftBook::load_dir("data/crafts").book;
    assert!(book.recipes_for(CrafterKind::Foundry).next().is_some());
    world.knowledge = KnowledgeCatalog::load_default();
    world.set_object_with_container(pos, Some(WorldObject::building(BuildingKind::Foundry)));
    let mut storage = ItemStorage::empty();
    storage.set(
        0,
        Some(StoredStack {
            kind: ItemKind::RawCopper,
            count: 10,
        }),
    );
    mind_mut(&mut world, actor).inventory.items[0] = Some(crucible_with(storage));
    mind_mut(&mut world, actor).inventory.items[1] =
        Some(ItemStack::new(ItemKind::MoldIngotFired, 1));
    let mut queue = CommandQueue::default();
    let mut dirty = DirtyTiles::default();
    let mut sched = Scheduler::default();

    queue.push(Command::StationMoveItem {
        pos,
        from: (SLOT_AREA_PLAYER_MISC, 0),
        to: (FOUNDRY_CRUCIBLE as u8, 0),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    assert!(container_at(&world, pos).unwrap().get(FOUNDRY_CRUCIBLE).is_some());

    queue.push(Command::StationMoveItem {
        pos,
        from: (SLOT_AREA_PLAYER_MISC, 1),
        to: (FOUNDRY_MOLD as u8, 0),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    assert!(container_at(&world, pos).unwrap().get(FOUNDRY_MOLD).is_none());

    let index = world.knowledge.index_of("copper_smelting").unwrap();
    mind_mut(&mut world, actor).knowledge.insert(index);
    queue.push(Command::StationMoveItem {
        pos,
        from: (SLOT_AREA_PLAYER_MISC, 1),
        to: (FOUNDRY_MOLD as u8, 0),
        count: 0,
    });
    queue.apply_all(&mut world, Some(actor), &mut dirty, &mut sched, 0, &book);
    assert!(container_at(&world, pos).unwrap().get(FOUNDRY_MOLD).is_some());
}

#[test]
fn dropped_crucibles_do_not_merge_past_max_stack() {
    let (mut world, _pos, _actor) = world_with_human();
    let pos = WorldPos { x: 10.5, y: 10.5 };
    world
        .item_entities
        .drop_stack(world.seed, pos, ItemStack::new(ItemKind::CrucibleFired, 1), 0);
    world
        .item_entities
        .drop_stack(world.seed, pos, ItemStack::new(ItemKind::CrucibleFired, 1), 1);
    assert_eq!(world.item_entities.len(), 2);
}

#[test]
fn crucible_storage_roundtrips_through_save() {
    use crate::simulation::save::{load_game, save_game};
    use crate::simulation::time::GameClock;

    let (mut world, _pos, actor) = world_with_human();
    let mut storage = ItemStorage::empty();
    storage.set(
        0,
        Some(StoredStack {
            kind: ItemKind::RawCopper,
            count: 10,
        }),
    );
    storage.set(
        3,
        Some(StoredStack {
            kind: ItemKind::RawTin,
            count: 4,
        }),
    );
    let crucible = crucible_with(storage);
    mind_mut(&mut world, actor).inventory.items[0] = Some(crucible);
    let bytes = save_game(
        &world,
        &GameClock { tick: 0 },
        &Scheduler::default(),
        "0.1.0",
    );
    let loaded = load_game(&bytes).expect("сохранение с тиглём загружается");
    let loaded_crucible = loaded
        .world
        .entities
        .get(actor)
        .unwrap()
        .mind
        .as_ref()
        .unwrap()
        .inventory
        .items[0]
        .unwrap();
    assert_eq!(loaded_crucible, crucible);
    assert_eq!(loaded_crucible.storage().unwrap().get(3).unwrap().count, 4);
}
