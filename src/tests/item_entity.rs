//! Дроп-сущности предметов: разброс, слияние стеков, автоподбор человеком,
//! исчезновение по возрасту. Слой предметов на тайлах (`Chunk.items`)
//! этими сущностями не затрагивается. Автоподбор выполняет полный тик мира
//! (`World::tick_item_entities`): подбирает ближайший человек в радиусе.

use crate::simulation::entities::EntityKind;
use crate::simulation::item_entity::{ItemEntities, PICKUP_DELAY_TICKS, SCATTER_TILES};
use crate::simulation::items::{ItemStack, MAX_STACK, MISC_SLOTS};
use crate::simulation::world::{World, WorldPos, WorldSize};

const SEED: u64 = 7;

/// Мир с человеком в точке (10, 10) и его id.
fn world_with_human_at_drop_point() -> (World, u64) {
    let mut world = World::new(WorldSize::new(256), SEED);
    let human = world
        .entities
        .spawn(EntityKind::Human, WorldPos { x: 10.0, y: 10.0 });
    (world, human)
}

/// Ум существа (мутабельно): инвентарь, голод, выбранный слот.
fn mind_mut(world: &mut World, actor: u64) -> &mut crate::simulation::HumanMind {
    world
        .entities
        .get_mut(actor)
        .unwrap()
        .mind
        .as_mut()
        .unwrap()
}

#[test]
fn drop_scatters_within_radius_and_assigns_ids() {
    let mut items = ItemEntities::default();
    let pos = WorldPos { x: 10.0, y: 10.0 };
    let stack = ItemStack { kind: crate::simulation::items::ItemKind::Bone, tag: None, count: 1 };
    let id = items.drop_stack(SEED, pos, stack, 100);
    assert!(id > 0);
    let entity = items.get(id).unwrap();
    // Разброс не дальше SCATTER_TILES от точки дропа.
    assert!(entity.pos.dist(pos) <= SCATTER_TILES + 1e-3);
    // Подбор разрешён не сразу.
    assert_eq!(entity.pickup_after_tick, 100 + PICKUP_DELAY_TICKS);
}

#[test]
fn drops_with_different_tags_do_not_merge() {
    use crate::simulation::crops::CropKind;
    use crate::simulation::items::{ItemKind, ItemTag};

    let mut items = ItemEntities::default();
    let pos = WorldPos { x: 10.0, y: 10.0 };
    let wheat_tag = Some(ItemTag::for_crop(CropKind::Wheat));
    let wheat = ItemStack::tagged(ItemKind::Seeds, wheat_tag, 2);
    let beet = ItemStack::tagged(
        ItemKind::Seeds,
        Some(ItemTag::for_crop(CropKind::Beetroot)),
        3,
    );
    let plain = ItemStack::new(ItemKind::Seeds, 4);
    assert!(items.drop_stack(SEED, pos, wheat, 100) > 0);
    assert!(items.drop_stack(SEED, pos, beet, 101) > 0);
    assert!(items.drop_stack(SEED, pos, plain, 102) > 0);
    assert_eq!(items.len(), 3, "разные теги — разные стеки");

    let more_wheat = ItemStack::tagged(ItemKind::Seeds, wheat_tag, 5);
    assert_eq!(items.drop_stack(SEED, pos, more_wheat, 103), 0);
    assert_eq!(items.len(), 3);
    assert_eq!(items.items[0].stack.tag, wheat_tag);
    assert_eq!(items.items[0].stack.count, 7);
}

#[test]
fn nearby_same_kind_stacks_merge() {
    let mut items = ItemEntities::default();
    let pos = WorldPos { x: 10.0, y: 10.0 };
    let kind = crate::simulation::items::ItemKind::Bone;
    let first = items.drop_stack(SEED, pos, ItemStack { kind, tag: None, count: 2 }, 100);
    let second = items.drop_stack(SEED, pos, ItemStack { kind, tag: None, count: 3 }, 101);
    // Первый дроп получил id, второй влился в него.
    assert!(first > 0);
    assert_eq!(second, 0);
    assert_eq!(items.len(), 1);
    assert_eq!(items.items[0].stack.count, 5);
    // Далёкий дроп того же вида не сливается.
    let far = WorldPos { x: 12.0, y: 12.0 };
    assert!(items.drop_stack(SEED, far, ItemStack { kind, tag: None, count: 1 }, 102) > 0);
    assert_eq!(items.len(), 2);
}

#[test]
fn human_picks_up_nearby_drops_after_delay() {
    let (mut world, human) = world_with_human_at_drop_point();
    let kind = crate::simulation::items::ItemKind::MeatPredatorRaw;
    world.item_entities.drop_stack(
        SEED,
        WorldPos { x: 10.2, y: 10.2 },
        ItemStack { kind, tag: None, count: 3 },
        0,
    );

    // Раньше задержки — предмет лежит.
    world.tick_item_entities(PICKUP_DELAY_TICKS - 1);
    assert_eq!(world.item_entities.len(), 1);
    assert_eq!(
        mind_mut(&mut world, human).inventory.count_of(kind),
        0
    );

    // После задержки — подобран целиком.
    world.tick_item_entities(PICKUP_DELAY_TICKS);
    assert!(world.item_entities.is_empty());
    assert_eq!(mind_mut(&mut world, human).inventory.count_of(kind), 3);
}

#[test]
fn pickup_keeps_leftover_when_inventory_full() {
    let (mut world, human) = world_with_human_at_drop_point();
    let kind = crate::simulation::items::ItemKind::MeatPredatorRaw;
    // Инвентарь забит: влезает только 5 единиц (долив в стек того же вида).
    {
        let m = mind_mut(&mut world, human);
        m.inventory.add(kind, MISC_SLOTS as u32 * MAX_STACK);
        m.inventory.items[0] = Some(ItemStack { kind, tag: None, count: MAX_STACK - 5 });
        for slot in m.inventory.items.iter_mut().skip(1) {
            *slot = Some(ItemStack { kind: crate::simulation::items::ItemKind::Rock, tag: None, count: MAX_STACK });
        }
    }
    world.item_entities.drop_stack(
        SEED,
        WorldPos { x: 10.1, y: 10.1 },
        ItemStack { kind, tag: None, count: 8 },
        0,
    );

    world.tick_item_entities(PICKUP_DELAY_TICKS);
    // Взято 5, остаток 3 лежит на земле с новой задержкой подбора.
    assert_eq!(
        mind_mut(&mut world, human).inventory.count_of(kind),
        MAX_STACK
    );
    assert_eq!(world.item_entities.len(), 1);
    assert_eq!(world.item_entities.items[0].stack.count, 3);
    assert!(world.item_entities.items[0].pickup_after_tick > PICKUP_DELAY_TICKS);
}

#[test]
fn old_drops_despawn() {
    let mut items = ItemEntities::default();
    let kind = crate::simulation::items::ItemKind::MeatPredatorRaw;
    items.drop_stack(SEED, WorldPos { x: 10.0, y: 10.0 }, ItemStack { kind, tag: None, count: 1 }, 0);
    // Без людей despawn продолжается (наблюдатель).
    items.tick(7201);
    assert!(items.is_empty());
}

// Волк ест лёжащее мясо с земли: единица за тик, без инвентаря.
//#[test]
