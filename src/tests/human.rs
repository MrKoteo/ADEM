//! Тесты человека как захваченного существа: движение, голод, инвентарь,
//! добыча и сбор, очередь команд симуляции. Игрок — существо мира: 
//! все действия вызываются по id существа через
//! `simulation::actions`, команды — с `Some(actor)`.

use crate::simulation::actions;
use crate::simulation::crafts::CraftBook;
use crate::simulation::dirty::DirtyTiles;
use crate::simulation::entities::EntityKind;
use crate::simulation::objects::{ObjectKind, WorldObject};
use crate::simulation::tile::TileType;
use crate::simulation::world::{TilePos, World, WorldPos, WorldSize};

/// Спавнит человека в точке и возвращает его id (ум создаётся при спавне).
fn spawn_human(world: &mut World, pos: WorldPos) -> u64 {
    world.entities.spawn(EntityKind::Human, pos)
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

/// Ум существа (только чтение).
fn mind(world: &World, actor: u64) -> &crate::simulation::HumanMind {
    world
        .entities
        .get(actor)
        .unwrap()
        .mind
        .as_ref()
        .unwrap()
}

/// Существо (только чтение): голод и HP живут на существе, не в уме.
fn entity(world: &World, actor: u64) -> &crate::simulation::SimEntity {
    world.entities.get(actor).unwrap()
}

/// Существо (мутабельно).
fn entity_mut(world: &mut World, actor: u64) -> &mut crate::simulation::SimEntity {
    world.entities.get_mut(actor).unwrap()
}

/// Позиция существа.
fn pos_of(world: &World, actor: u64) -> WorldPos {
    world.entities.get(actor).unwrap().pos
}

/// Здоровье существа.
fn hp_of(world: &World, actor: u64) -> f32 {
    world.entities.get(actor).unwrap().hp
}

// Инвентарь: предметы складываются в стеки, переполнение уходит в новый
// слот, лишнее возвращается вызывающему. can_fit учитывает и стеки, и
// пустые слоты.
//#[test]

/// Предел стака по виду: инструменты и оружие занимают по слоту на
/// единицу (как в Minecraft), расходники доливаются в один стек.
#[test]
fn inventory_respects_per_kind_max_stack() {
    use crate::simulation::items::{
        Inventory, ItemKind, ItemStack, SlotArea, SlotRef, MAX_STACK,
    };

    // Три копья — три слота по единице, слияния в один стек нет.
    let mut inv = Inventory::default();
    assert_eq!(inv.add(ItemKind::SpearPrimal, 3), 0);
    assert_eq!(
        inv.items[0],
        Some(ItemStack { kind: ItemKind::SpearPrimal, tag: None, count: 1 })
    );
    assert_eq!(
        inv.items[1],
        Some(ItemStack { kind: ItemKind::SpearPrimal, tag: None, count: 1 })
    );
    assert_eq!(
        inv.items[2],
        Some(ItemStack { kind: ItemKind::SpearPrimal, tag: None, count: 1 })
    );
    assert_eq!(inv.count_of(ItemKind::SpearPrimal), 3);

    // Больше слотов нет — остаток возвращается, can_fit согласован.
    assert_eq!(inv.add(ItemKind::SpearPrimal, 10), 5);
    assert!(!inv.can_fit(ItemKind::SpearPrimal, 1));

    let mut stash = Inventory::default();
    assert_eq!(stash.add(ItemKind::Arrow, MAX_STACK + 1), 0);
    assert_eq!(
        stash.items[0],
        Some(ItemStack { kind: ItemKind::Arrow, tag: None, count: MAX_STACK })
    );
    assert_eq!(stash.items[1], Some(ItemStack { kind: ItemKind::Arrow, tag: None, count: 1 }));

    // Перенос единичного предмета между слотами и обмен с другим видом.
    let from = SlotRef { area: SlotArea::Misc, index: 0 };
    let to = SlotRef { area: SlotArea::Misc, index: 5 };
    assert!(stash.transfer(from, to));
    assert_eq!(stash.items[5], Some(ItemStack { kind: ItemKind::Arrow, tag: None, count: MAX_STACK }));
    assert_eq!(stash.items[0], None);
}

/// Движение человека: скорость 0.15 тайла/тик по каждому направлению,
/// непроходимая клетка не пускает с проходимой, но не мешает скользить вдоль неё
/// по другой оси; границы мира зажимаются.
#[test]
fn human_step_moves_and_respects_blocked_tile() {
    let mut world = World::new(WorldSize::new(256), 1);
    // Непроходимая стена по x=10, тайлы y 4..8: непроходима с суши.
    for y in 4..8 {
        world.set_terrain(TilePos { x: 10, y }, TileType::Lava);
    }

    // Прямое движение: 0.15 тайла за тик.
    let id = spawn_human(&mut world, WorldPos { x: 5.5, y: 5.5 });
    for _ in 0..10 {
        actions::step_direction(&mut world, id, (1.0, 0.0));
    }
    assert!((pos_of(&world, id).x - 7.0).abs() < 1e-4, "x = {}", pos_of(&world, id).x);

    // Подход к стене вплотную: в тайл льда нога не ступает.
    let id = spawn_human(&mut world, WorldPos { x: 9.5, y: 5.5 });
    actions::step_direction(&mut world, id, (1.0, 0.0));
    assert!((pos_of(&world, id).x - 9.65).abs() < 1e-4);
    actions::step_direction(&mut world, id, (1.0, 0.0));
    assert!((pos_of(&world, id).x - 9.8).abs() < 1e-4);
    actions::step_direction(&mut world, id, (1.0, 0.0));
    assert!((pos_of(&world, id).x - 9.95).abs() < 1e-4);
    actions::step_direction(&mut world, id, (1.0, 0.0));
    assert!(
        (pos_of(&world, id).x - 9.95).abs() < 1e-4,
        "непроходимые клетки блокируют: x = {}",
        pos_of(&world, id).x
    );

    // Скольжение вдоль стены: по X упор, по Y движение продолжается.
    let id = spawn_human(&mut world, WorldPos { x: 9.9, y: 5.0 });
    actions::step_direction(&mut world, id, (1.0, 1.0));
    assert!((pos_of(&world, id).x - 9.9).abs() < 1e-4, "x упёрся в непроходимую клетку");
    assert!(pos_of(&world, id).y > 5.0, "y идёт вдоль стены");

    // Границы мира: ноль не нарушается.
    let id = spawn_human(&mut world, WorldPos { x: 0.05, y: 0.05 });
    actions::step_direction(&mut world, id, (-1.0, -1.0));
    assert!(pos_of(&world, id).x >= 0.0 && pos_of(&world, id).y >= 0.0);
    assert!(pos_of(&world, id).x < 0.15, "за границу не вышел: x = {}", pos_of(&world, id).x);
}

// Гора — общее правило мира: человек замедляется вдвое так же, как существа.
//#[test]

/// Инвентарь: перенос и обмен стеков между слотами с учётом типов слотов
/// (misc принимает любой предмет, чужой предмет в бронь не кладётся).
#[test]
fn inventory_transfer_respects_slot_types() {
    use crate::simulation::items::{Inventory, ItemKind, ItemStack, SlotArea, SlotRef, MAX_STACK};

    let refs = |area, index| SlotRef { area, index };
    let misc = SlotArea::Misc;

    // Перенос стека в пустой слот секции misc.
    let mut inv = Inventory::default();
    inv.add(ItemKind::Stick, 10);
    assert!(inv.transfer(refs(misc, 0), refs(misc, 3)));
    assert_eq!(inv.items[0], None);
    assert_eq!(inv.items[3], Some(ItemStack { kind: ItemKind::Stick, tag: None, count: 10 }));

    // Обмен предметами между двумя занятыми слотами.
    inv.items[4] = Some(ItemStack { kind: ItemKind::Rock, tag: None, count: 5 });
    assert!(inv.transfer(refs(misc, 3), refs(misc, 4)));
    assert_eq!(inv.items[3], Some(ItemStack { kind: ItemKind::Rock, tag: None, count: 5 }));
    assert_eq!(inv.items[4], Some(ItemStack { kind: ItemKind::Stick, tag: None, count: 10 }));

    // Долив в частично заполненный стек того же вида: цель дорастает до
    // предела, остаток возвращается в исходный слот.
    let mut inv2 = Inventory::default();
    inv2.items[0] = Some(ItemStack { kind: ItemKind::Rock, tag: None, count: 3 });
    inv2.items[1] = Some(ItemStack { kind: ItemKind::Rock, tag: None, count: MAX_STACK });
    assert!(inv2.transfer(refs(misc, 1), refs(misc, 0)));
    assert_eq!(inv2.items[0], Some(ItemStack { kind: ItemKind::Rock, tag: None, count: MAX_STACK }));
    assert_eq!(inv2.items[1], Some(ItemStack { kind: ItemKind::Rock, tag: None, count: 3 }));

    // Некуда доливать (целевой стек полон): перенос отклоняется без изменений.
    assert!(!inv2.transfer(refs(misc, 1), refs(misc, 0)));
    assert_eq!(inv2.items[1], Some(ItemStack { kind: ItemKind::Rock, tag: None, count: 3 }));

    // Обмен стеков разных видов: misc-слот лоялен к любому предмету,
    // встречный обмен допускается.
    let mut inv3 = Inventory::default();
    inv3.add(ItemKind::Stick, 1);
    inv3.add(ItemKind::Rock, 1);
    assert!(inv3.transfer(refs(misc, 0), refs(misc, 1)));

    // Перенос одного и того же слот-адреса — ничего не делает.
    let mut inv4 = Inventory::default();
    inv4.add(ItemKind::Stick, 1);
    assert!(!inv4.transfer(refs(misc, 0), refs(misc, 0)));
    assert_eq!(inv4.count_of(ItemKind::Stick), 1);

    // Перенос из пустого слота — отказ.
    assert!(!inv4.transfer(refs(misc, 2), refs(misc, 0)));
}

/// Универсальные семена с разными тегами — разные стеки: не сливаются
/// в один слот, списываются и переносятся только по своему тегу.
#[test]
fn inventory_keeps_tags_in_separate_stacks() {
    use crate::simulation::crops::CropKind;
    use crate::simulation::items::{Inventory, ItemKind, ItemStack, ItemTag, SlotArea, SlotRef};

    let wheat_tag = Some(ItemTag::for_crop(CropKind::Wheat));
    let beet_tag = Some(ItemTag::for_crop(CropKind::Beetroot));
    let mut inv = Inventory::default();
    assert_eq!(
        inv.add_stack(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 30)),
        0
    );
    assert_eq!(
        inv.add_stack(ItemStack::tagged(ItemKind::Seeds, beet_tag, 20)),
        0
    );
    assert_eq!(inv.items[0], Some(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 30)));
    assert_eq!(inv.items[1], Some(ItemStack::tagged(ItemKind::Seeds, beet_tag, 20)));

    // Долив идёт только в свой тег.
    assert_eq!(
        inv.add_stack(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 5)),
        0
    );
    assert_eq!(inv.count_of_tagged(ItemKind::Seeds, wheat_tag), 35);
    assert_eq!(inv.count_of_tagged(ItemKind::Seeds, beet_tag), 20);
    assert_eq!(inv.count_of(ItemKind::Seeds), 0);

    // Перенос к другому тегу не сливает стеки: происходит обмен.
    let misc = SlotArea::Misc;
    inv.items[2] = Some(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 1));
    assert!(inv.transfer(
        SlotRef { area: misc, index: 2 },
        SlotRef { area: misc, index: 1 }
    ));
    assert_eq!(
        inv.items[1],
        Some(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 1))
    );
    assert_eq!(
        inv.items[2],
        Some(ItemStack::tagged(ItemKind::Seeds, beet_tag, 20))
    );
    assert_eq!(inv.count_of_tagged(ItemKind::Seeds, wheat_tag), 36);

    // Списание снимает только запрошенный тег.
    assert!(inv.take_tagged(ItemKind::Seeds, beet_tag, 20));
    assert_eq!(inv.items[2], None);
    assert_eq!(inv.count_of_tagged(ItemKind::Seeds, wheat_tag), 36);
}

/// Правила типов слотов: misc-предмет не кладётся в бронь, одежду и
/// косметику; предмет брони принимается только своим слотом (шлем не
/// надевается на ноги и тому подобное), одежды — только своим слотом одежды,
/// косметика — любой косметический слот.
#[test]
fn inventory_slot_type_rules() {
    use crate::simulation::items::{
        BodySlot, Inventory, ItemClass, ItemKind, SlotArea, SlotRef, ARMOR_LAYOUT, BAUBLE_SLOTS,
        CLOTHES_LAYOUT,
    };

    let misc = SlotArea::Misc;
    let armor = SlotArea::Armor;
    let clothes = SlotArea::Clothes;
    let bauble = SlotArea::Bauble;

    // Каждый предмет принимается только слотами своего класса.
    for kind in ItemKind::ALL {
        match kind.class() {
            ItemClass::Misc => {
                assert!(!Inventory::accepts(kind, armor, 0));
                assert!(!Inventory::accepts(kind, clothes, 0));
                assert!(!Inventory::accepts(kind, bauble, 0));
                assert!(Inventory::accepts(kind, misc, 0), "misc принимает любой предмет");
            }
            ItemClass::Armor(slot) => {
                // Свой слот принимает, чужие — нет.
                for (index, layout_slot) in ARMOR_LAYOUT.iter().enumerate() {
                    let want = *layout_slot == slot;
                    assert_eq!(
                        Inventory::accepts(kind, armor, index),
                        want,
                        "{kind:?} в слоте {layout_slot:?}"
                    );
                }
                assert!(!Inventory::accepts(kind, clothes, 0));
                assert!(!Inventory::accepts(kind, bauble, 0));
            }
            ItemClass::Clothes(slot) => {
                // Свой слот одежды принимает, чужие — нет.
                for (index, layout_slot) in CLOTHES_LAYOUT.iter().enumerate() {
                    let want = *layout_slot == slot;
                    assert_eq!(
                        Inventory::accepts(kind, clothes, index),
                        want,
                        "{kind:?} в слоте одежды {layout_slot:?}"
                    );
                }
                assert!(!Inventory::accepts(kind, armor, 0));
            }
            ItemClass::Bauble => {
                assert!(!Inventory::accepts(kind, armor, 0));
                assert!(!Inventory::accepts(kind, clothes, 0));
                assert!(Inventory::accepts(kind, bauble, 0));
            }
        }
    }

    // Кольчуга: защита слотов — шлем/кираса/поножи/ботинки по порядку.
    assert!(Inventory::accepts(ItemKind::HelmetChainmail, armor, 0));
    assert!(Inventory::accepts(ItemKind::ChestplateChainmail, armor, 1));
    assert!(Inventory::accepts(ItemKind::LeggingsChainmail, armor, 2));
    assert!(Inventory::accepts(ItemKind::BootsChainmail, armor, 3));
    assert_eq!(ARMOR_LAYOUT[0], BodySlot::Head);
    assert_eq!(ARMOR_LAYOUT[3], BodySlot::Boots);

    // Одежда делится по тем же частям тела, что и броня.
    assert_eq!(CLOTHES_LAYOUT, ARMOR_LAYOUT, "части тела одежды и брони");
    assert_eq!(clothes.slots_count(), 4, "слотов одежды у разумного существа");

    // Перенос misc-предмета в слот брони, одежды и косметики — отказ без
    // изменений.
    let mut inv = Inventory::default();
    inv.add(ItemKind::Stick, 1);
    let (from, to_armor) = (SlotRef { area: misc, index: 0 }, SlotRef { area: armor, index: 0 });
    let to_clothes = SlotRef { area: clothes, index: 0 };
    let to_bauble = SlotRef { area: bauble, index: BAUBLE_SLOTS - 1 };
    assert!(!inv.transfer(from, to_armor));
    assert_eq!(inv.count_of(ItemKind::Stick), 1, "предмет не пропал");
    assert!(!inv.transfer(from, to_clothes));
    assert_eq!(inv.count_of(ItemKind::Stick), 1, "предмет не пропал");
    assert!(!inv.transfer(from, to_bauble));
    assert_eq!(inv.count_of(ItemKind::Stick), 1, "предмет не пропал");

    // Шлем в слот поножей — отказ без изменений.
    inv.items[0] = Some(crate::simulation::ItemStack {
        kind: ItemKind::HelmetChainmail,
        tag: None,
        count: 1,
    });
    let to_legs = SlotRef { area: armor, index: 2 };
    assert!(!inv.transfer(from, to_legs));
    assert_eq!(inv.count_of(ItemKind::HelmetChainmail), 1, "шлем не пропал");

    // Адрес за границей секции отклонён.
    assert!(!Inventory::accepts(ItemKind::Stick, misc, 8));
    assert!(!Inventory::accepts(ItemKind::Rock, clothes, 4));
    assert!(!Inventory::accepts(ItemKind::Rock, bauble, BAUBLE_SLOTS));
}

/// Голод тратится по активности: стояние — медленнее ходьбы, плавание —
/// быстрее всего. Тайл воды под ногами считается плаванием.
#[test]
fn hunger_drains_by_activity() {
    use crate::simulation::hunger::{Hunger, HUNGER_MAX};

    let mut world = World::new(WorldSize::new(256), 1);
    let water = TilePos { x: 10, y: 10 };
    world.set_terrain(water, TileType::Water);
    // Суша под «стоящим» и «идущим» человеком: тайл сгенерированного мира
    // мог бы оказаться водой и испортить замер.
    let land = TilePos { x: 20, y: 20 };
    world.set_terrain(land, TileType::Grass);

    // Стояние: 0.0005 за тик (допуск с запасом на f32-накопление).
    let id = spawn_human(&mut world, WorldPos::of_tile_center(land));
    for _ in 0..100 {
        assert!(actions::tick_hunger(&mut world, id, false));
    }
    assert!(
        (entity(&world, id).hunger.value() - (HUNGER_MAX - 0.05)).abs() < 1e-3,
        "hunger = {}",
        entity(&world, id).hunger.value()
    );

    // Ходьба: 0.004 за тик.
    let id = spawn_human(&mut world, WorldPos::of_tile_center(land));
    for _ in 0..100 {
        assert!(actions::tick_hunger(&mut world, id, true));
    }
    assert!(
        (entity(&world, id).hunger.value() - (HUNGER_MAX - 0.4)).abs() < 1e-3,
        "hunger = {}",
        entity(&world, id).hunger.value()
    );

    // Плавание: 0.006 за тик (в т.ч. без движения — тайл решает).
    let id = spawn_human(&mut world, WorldPos::of_tile_center(water));
    for _ in 0..100 {
        assert!(actions::tick_hunger(&mut world, id, false));
    }
    assert!(
        (entity(&world, id).hunger.value() - (HUNGER_MAX - 0.6)).abs() < 1e-3,
        "hunger = {}",
        entity(&world, id).hunger.value()
    );

    // Сытость не уходит в минус.
    entity_mut(&mut world, id).hunger = Hunger::with_value(0.001);
    for _ in 0..100 {
        actions::tick_hunger(&mut world, id, false);
    }
    assert_eq!(entity(&world, id).hunger.value(), 0.0);
}

/// Голод ниже порога бьёт по здоровью раз в 50 тиков; еда восстанавливает
/// сытость и сбрасывает счётчик урона. Урон от голода снижает `hp` существа.
#[test]
fn starvation_damages_and_eating_restores() {
    use crate::simulation::hunger::Hunger;
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let land = TilePos { x: 20, y: 20 };
    world.set_terrain(land, TileType::Grass);
    let id = spawn_human(&mut world, WorldPos::of_tile_center(land));
    entity_mut(&mut world, id).hunger = Hunger::with_value(4.0);

    // 49 тиков голода — ещё без урона; на 50-м — первый удар.
    for _ in 0..49 {
        assert!(actions::tick_hunger(&mut world, id, false));
    }
    assert!((hp_of(&world, id) - 80.0).abs() < 1e-4, "hp = {}", hp_of(&world, id));
    actions::tick_hunger(&mut world, id, false);
    assert!((hp_of(&world, id) - 79.0).abs() < 1e-4, "hp = {}", hp_of(&world, id));

    // Ещё 50 тиков голода — второй удар.
    for _ in 0..50 {
        actions::tick_hunger(&mut world, id, false);
    }
    assert!((hp_of(&world, id) - 78.0).abs() < 1e-4, "hp = {}", hp_of(&world, id));

    // Яблоко в выбранном слоте: +10 сытости (4.0 − 80·0.0005 = 3.95), предмет списан.
    mind_mut(&mut world, id).inventory.add(ItemKind::Apple, 2);
    assert!(actions::eat_selected(&mut world, id));
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Apple), 1);
    assert!(
        (entity(&world, id).hunger.value() - 13.95).abs() < 1e-3,
        "hunger = {}",
        entity(&world, id).hunger.value()
    );

    // Сытость выше порога: урона нет, счётчик сброшен.
    for _ in 0..50 {
        actions::tick_hunger(&mut world, id, false);
    }
    assert!((hp_of(&world, id) - 78.0).abs() < 1e-4, "hp = {}", hp_of(&world, id));

    // Не еда в руке — есть нельзя.
    mind_mut(&mut world, id).inventory.items[0] = None;
    mind_mut(&mut world, id).inventory.items[1] = Some(crate::simulation::ItemStack {
        kind: ItemKind::Stick,
        tag: None,
        count: 1,
    });
    mind_mut(&mut world, id).selected_slot = 1;
    assert!(!actions::eat_selected(&mut world, id));

    // Сытость зажимается максимумом.
    mind_mut(&mut world, id).inventory.items[1] = Some(crate::simulation::ItemStack {
        kind: ItemKind::Apple,
        tag: None,
        count: 1,
    });
    entity_mut(&mut world, id).hunger = Hunger::with_value(99.0);
    assert!(actions::eat_selected(&mut world, id));
    assert!(
        (entity(&world, id).hunger.value() - 100.0).abs() < 1e-4,
        "hunger = {}",
        entity(&world, id).hunger.value()
    );
}

/// Команда PlayerEat ест яблоко из выбранного слота захваченного существа,
/// не еда — игнор, кулдаун (50 тиков) отклоняет слишком частые попытки.
#[test]
fn command_player_eat_consumes_apple() {
    use crate::simulation::commands::{Command, CommandQueue};
    use crate::simulation::hunger::Hunger;
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let mut queue = CommandQueue::default();
    let mut sched = crate::simulation::Scheduler::default();
    let id = spawn_human(&mut world, WorldPos { x: 20.5, y: 20.5 });
    {
        entity_mut(&mut world, id).hunger = Hunger::with_value(50.0);
        mind_mut(&mut world, id).inventory.add(ItemKind::Apple, 3);
    }

    // Две команды на одном тике: вторая отбита кулдауном.
    queue.push(Command::PlayerEat);
    queue.push(Command::PlayerEat);
    let mut dirty = DirtyTiles::default();
    queue.apply_all(&mut world, Some(id), &mut dirty, &mut sched, 0, &CraftBook::default());

    assert_eq!(
        mind(&world, id).inventory.count_of(ItemKind::Apple),
        2,
        "второй укус отброшен кулдауном"
    );
    assert!(
        (entity(&world, id).hunger.value() - 60.0).abs() < 1e-4,
        "hunger = {}",
        entity(&world, id).hunger.value()
    );

    // На тике 49 ещё рано (команда применена, но отброшена кулдауном),
    // на тике 50 — можно: снова кладём команду в очередь.
    queue.push(Command::PlayerEat);
    queue.apply_all(&mut world, Some(id), &mut dirty, &mut sched, 49, &CraftBook::default());
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Apple), 2);
    queue.push(Command::PlayerEat);
    queue.apply_all(&mut world, Some(id), &mut dirty, &mut sched, 50, &CraftBook::default());
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Apple), 1);

    // Не еда в руке: команда ничего не меняет.
    mind_mut(&mut world, id).inventory.items[0] = Some(crate::simulation::ItemStack {
        kind: ItemKind::Rock,
        tag: None,
        count: 1,
    });
    let hunger_before = entity(&world, id).hunger.value();
    queue.push(Command::PlayerEat);
    queue.apply_all(&mut world, Some(id), &mut dirty, &mut sched, 500, &CraftBook::default());
    assert_eq!(entity(&world, id).hunger.value(), hunger_before);
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Rock), 1);
}

// Мусорка принимает что угодно, каждая новая кладка затирает старый стек
// (удаление), а предмет из мусорки ещё можно забрать обратно. В обычные
// обходы инвентаря (`count_of`) мусорка не входит.
//#[test]

// Голод и инвентарь: предметы в мусорке не тратятся и не съедаются.
//#[test]


/// Рендер интерполирует движение захваченного существа между тиками: после
/// шага позиция кадра лежит между прошлой и текущей, а без движения сегмент
/// схлопывается.
#[test]
fn controlled_render_pos_interpolates_and_settles() {
    use crate::app::state::{TickAccumulator, controlled_render_pos};

    let mut world = World::new(WorldSize::new(256), 1);
    let id = spawn_human(&mut world, WorldPos { x: 5.0, y: 5.0 });
    actions::step_direction(&mut world, id, (1.0, 0.0));
    assert_eq!(pos_of(&world, id).x, 5.15);

    // Половина тика: ровно середина отрезка прошлого шага.
    let half = TickAccumulator { seconds: 0.025 };
    let mid = controlled_render_pos(world.entities.get(id).unwrap(), &half);
    assert!((mid.x - 5.075).abs() < 1e-4, "x = {}", mid.x);

    // Аккумулятор за пределами шага зажимается: не улетаем за позицию тика.
    let over = TickAccumulator { seconds: 1.0 };
    let end = controlled_render_pos(world.entities.get(id).unwrap(), &over);
    assert!((end.x - 5.15).abs() < 1e-4);

    // Стоящее существо: сегмент схлопнут, позиция кадра не дрейфует обратно
    // к точке старта шага.
    let still = spawn_human(&mut world, WorldPos { x: 5.0, y: 5.0 });
    actions::step_direction(&mut world, still, (1.0, 0.0));
    actions::step_direction(&mut world, still, (0.0, 0.0));
    let frozen = controlled_render_pos(world.entities.get(still).unwrap(), &half);
    assert_eq!((frozen.x, frozen.y), (5.15, 5.0));
}

/// Захваченное существо двигается и голодает по общему тику мира:
/// `World::tick_entities` принимает направление ввода, двигает существо
/// и списывает сытость без отдельного app-слоя.
#[test]
fn controlled_tick_moves_and_ticks_hunger_in_world() {
    let mut world = World::new(WorldSize::new(256), 1);
    let id = spawn_human(&mut world, WorldPos { x: 5.5, y: 5.5 });
    let hunger_before = entity(&world, id).hunger.value();

    world.tick_entities(
        1,
        Some(crate::simulation::ControlledTick {
            actor: id,
            dir: (1.0, 0.0),
        }),
    );

    assert!(pos_of(&world, id).x > 5.5, "существо сдвинулось по вводу");
    let hunger_after = entity(&world, id).hunger.value();
    assert!(hunger_after < hunger_before, "голод тикает в мире");
}

/// Радиус взаимодействия: от существа до центра тайла, 2 тайла.
#[test]
fn reachable_follows_interaction_radius() {
    let mut world = World::new(WorldSize::new(256), 1);
    let id = spawn_human(&mut world, WorldPos { x: 10.5, y: 10.5 });

    // Соседний тайл и его диагональ — в радиусе (1.0 и √2).
    assert!(actions::reachable(&world, id, TilePos { x: 11, y: 10 }));
    assert!(actions::reachable(&world, id, TilePos { x: 11, y: 11 }));
    // Два тайла по прямой — ровно на границе (2.0).
    assert!(actions::reachable(&world, id, TilePos { x: 12, y: 10 }));
    // Два тайла по диагонали (√8 ≈ 2.83) и дальше — за радиусом.
    assert!(!actions::reachable(&world, id, TilePos { x: 12, y: 12 }));
    assert!(!actions::reachable(&world, id, TilePos { x: 15, y: 10 }));
    // Вне мира — нет.
    assert!(!actions::reachable(&world, id, TilePos { x: -1, y: 0 }));
}

/// Добыча: куст ломается и даёт палку, у валуна падает запас и он исчезает
/// на нуле; дальний тайл действие отменяет.
#[test]
fn human_interact_mines_objects() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 10, y: 10 };
    world.set_terrain(pos, TileType::Grass);
    world.set_object(pos, Some(WorldObject::rock(2)));

    // Соседний тайл — в радиусе взаимодействия. Для добычи камня нужна палка в руке.
    let id = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 11, y: 11 }));
    mind_mut(&mut world, id).inventory.add(ItemKind::Stick, 1);
    assert!(actions::interact(&mut world, id, pos, 0));
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Rock), 1);
    assert_eq!(world.object_at(pos).unwrap().charge, 1);
    assert!(actions::interact(&mut world, id, pos, 0));
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Rock), 2);
    assert!(world.object_at(pos).is_none(), "пустой валун исчезает");

    // Куст ломается и даёт три палки.
    let bush_pos = TilePos { x: 12, y: 10 };
    world.set_object(bush_pos, Some(WorldObject::bush()));
    assert!(actions::interact(&mut world, id, bush_pos, 0));
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Stick), 4);
    assert!(world.object_at(bush_pos).is_none());

    // Дальний тайл — отказ, объект не тронут.
    let far = TilePos { x: 20, y: 10 };
    world.set_object(far, Some(WorldObject::bush()));
    assert!(!actions::interact(&mut world, id, far, 0));
    assert!(world.object_at(far).is_some());

    // Тайл без объекта — отказ.
    assert!(!actions::interact(&mut world, id, TilePos { x: 11, y: 10 }, 0));
}

/// Рубка сосны: четыре удара топором с кулдауном 30 тиков валят дерево,
/// дроп — 12 брёвен. Удар раньше кулдауна прогресс не двигает.
#[test]
fn human_chops_pine_with_axe() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 10, y: 10 };
    world.set_terrain(pos, TileType::Grass);
    world.set_object(pos, Some(WorldObject::tree()));

    let id = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 11, y: 11 }));
    mind_mut(&mut world, id).inventory.add(ItemKind::AxePrimal, 1);

    // Первый удар только начинает рубку.
    let key = crate::simulation::PackedTilePos::from_tile(pos);
    assert!(!actions::interact(&mut world, id, pos, 0));
    assert_eq!(world.tree_chops[&key].hits, 1);
    assert!(world.object_at(pos).is_some());

    // Удар раньше кулдауна отклоняется и прогресс не меняет.
    assert!(!actions::interact(&mut world, id, pos, 29));
    assert_eq!(world.tree_chops[&key].hits, 1);
    assert_eq!(world.tree_chops[&key].last_tick, 0);

    assert!(!actions::interact(&mut world, id, pos, 30));
    assert!(!actions::interact(&mut world, id, pos, 60));
    assert!(world.object_at(pos).is_some(), "три удара дерево не валят");

    // Четвёртый удар — дерево падает и отдаёт брёвна.
    assert!(actions::interact(&mut world, id, pos, 90));
    assert!(world.object_at(pos).is_none());
    assert!(!world.tree_chops.contains_key(&key), "прогресс рубки снят");
    let logs: u32 = world
        .item_entities
        .items
        .iter()
        .filter(|entity| entity.stack.kind == ItemKind::TreeLog)
        .map(|entity| entity.stack.count)
        .sum();
    assert_eq!(logs, 12);
}

/// Яблоня даёт 8 брёвен и оставшиеся на ней плоды; инструмент не-топор
/// дерево не рубит.
#[test]
fn apple_tree_drops_logs_and_apples_only_for_axe() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 10, y: 10 };
    world.set_terrain(pos, TileType::Grass);
    world.set_object(pos, Some(WorldObject::apple_tree_with_fruit(5)));

    let id = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 11, y: 11 }));
    // Палка — не топор: удары не принимаются.
    mind_mut(&mut world, id).inventory.add(ItemKind::Stick, 1);
    assert!(!actions::interact(&mut world, id, pos, 0));
    assert!(world.object_at(pos).is_some());
    assert!(world.tree_chops.is_empty());

    // Топор в первом слоте — слот выбора по умолчанию.
    mind_mut(&mut world, id).inventory.add(ItemKind::AxePrimal, 1);
    mind_mut(&mut world, id).selected_slot = 1;
    assert!(!actions::interact(&mut world, id, pos, 100));
    assert!(!actions::interact(&mut world, id, pos, 130));
    assert!(!actions::interact(&mut world, id, pos, 160));
    assert!(actions::interact(&mut world, id, pos, 190));
    assert!(world.object_at(pos).is_none());

    let mut logs = 0;
    let mut apples = 0;
    for entity in &world.item_entities.items {
        match entity.stack.kind {
            ItemKind::TreeLog => logs += entity.stack.count,
            ItemKind::Apple => apples += entity.stack.count,
            _ => {}
        }
    }
    assert_eq!(logs, 8);
    assert_eq!(apples, 5, "оставшиеся на яблоне плоды падают вместе с ней");
}

/// Пауза дольше 3 с сбрасывает счёт ударов: дерево не валится «за прошлый раз».
#[test]
fn chop_progress_resets_after_pause() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 10, y: 10 };
    world.set_terrain(pos, TileType::Grass);
    world.set_object(pos, Some(WorldObject::tree()));

    let id = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 11, y: 11 }));
    mind_mut(&mut world, id).inventory.add(ItemKind::AxePrimal, 1);

    assert!(!actions::interact(&mut world, id, pos, 0));
    assert!(!actions::interact(&mut world, id, pos, 30));
    assert!(!actions::interact(&mut world, id, pos, 60));
    let key = crate::simulation::PackedTilePos::from_tile(pos);
    assert_eq!(world.tree_chops[&key].hits, 3);

    // 200 тиков спустя прогресс начинается заново.
    assert!(!actions::interact(&mut world, id, pos, 200));
    assert_eq!(world.tree_chops[&key].hits, 1);
    assert!(world.object_at(pos).is_some());
}

/// Полный инвентарь: добыча невозможна и не расходует объект — ресурс
/// мира не должен пропадать «в никуда».
#[test]
fn human_interact_blocked_when_inventory_full() {
    use crate::simulation::items::{Inventory, ItemKind, ItemStack, MAX_STACK, MISC_SLOTS};

    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 10, y: 10 };
    world.set_object(pos, Some(WorldObject::rock(2)));

    let id = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 11, y: 11 }));
    let mut full = Inventory::default();
    for slot in full.items.iter_mut() {
        *slot = Some(ItemStack { kind: ItemKind::Rock, tag: None, count: MAX_STACK });
    }
    mind_mut(&mut world, id).inventory = full;
    assert_eq!(MISC_SLOTS, mind(&world, id).inventory.items.len());

    assert!(!actions::interact(&mut world, id, pos, 0));
    assert_eq!(world.object_at(pos).unwrap().charge, 2, "валун не тронут");
    assert_eq!(
        mind(&world, id).inventory.count_of(ItemKind::Rock),
        MISC_SLOTS as u32 * MAX_STACK
    );
}

/// Команды применяются в порядке поступления; изменённые тайлы уходят
/// в dirty-список для рендера; команды с тайлами вне мира пропускаются.
#[test]
fn commands_apply_fifo_and_report_dirty() {
    use crate::simulation::commands::{Command, CommandQueue};

    let mut world = World::new(WorldSize::new(256), 1);
    let mut queue = CommandQueue::default();
    let mut sched = crate::simulation::Scheduler::default();
    let a = TilePos { x: 3, y: 4 };
    let b = TilePos { x: 5, y: 6 };
    queue.push(Command::SetTerrain { pos: a, kind: TileType::Sand });
    queue.push(Command::SetObject { pos: b, object: Some(WorldObject::bush()) });
    // Вне мира — пропускается, но считается применённой.
    queue.push(Command::SetTerrain { pos: TilePos { x: -1, y: 0 }, kind: TileType::Sand });

    let mut dirty = DirtyTiles::default();
    let applied = queue.apply_all(&mut world, None, &mut dirty, &mut sched, 0, &CraftBook::default());
    assert_eq!(applied, 3);
    assert_eq!(world.terrain_kind(a), TileType::Sand);
    assert!(world.object_at(b).is_some());
    // Канал причины: рельеф и объект попадают в разные списки рендера.
    assert_eq!(dirty.terrain, vec![a]);
    assert_eq!(dirty.decor, vec![crate::simulation::ChunkPos { x: 0, y: 0 }]);
    assert!(queue.is_empty());
}

/// Сброс стека (остатков сетки крафта) на землю: стек того же вида доливается
/// в лежащую стопку, стек другого вида ложится на ближайший свободный тайл
/// по кольцам вокруг указанного. Предмет не должен пропадать «в никуда»,
/// когда тайл под существом занят.
#[test]
fn command_drop_stack_finds_free_tile() {
    use crate::simulation::commands::{Command, CommandQueue};
    use crate::simulation::items::{ItemKind, ItemStack};

    let mut world = World::new(WorldSize::new(256), 1);
    let mut queue = CommandQueue::default();
    let mut sched = crate::simulation::Scheduler::default();
    let center = TilePos { x: 10, y: 10 };

    // На центральном тайле лежат палки: доливка того же вида, обход чужого.
    world.set_item(center, Some(ItemStack { kind: ItemKind::Stick, tag: None, count: 10 }));

    queue.push(Command::PlayerDropStack {
        pos: center,
        stack: ItemStack { kind: ItemKind::Stick, tag: None, count: 5 },
    });
    queue.push(Command::PlayerDropStack {
        pos: center,
        stack: ItemStack { kind: ItemKind::Rock, tag: None, count: 3 },
    });

    let mut dirty = DirtyTiles::default();
    queue.apply_all(&mut world, None, &mut dirty, &mut sched, 0, &CraftBook::default());

    // Палки долились в центральную стопку.
    assert_eq!(world.item_at(center).map(|s| (s.kind, s.count)), Some((ItemKind::Stick, 15)));
    // Камни легли на первый свободный тайл кольца радиуса 1: обход кольца
    // начинается с (dx, dy) = (-1, -1), то есть тайл (9, 9).
    assert_eq!(
        world.item_at(TilePos { x: 9, y: 9 }).map(|s| (s.kind, s.count)),
        Some((ItemKind::Rock, 3))
    );
    // Оба изменённых тайла лежат в одном чанке и схлопнулись в одну запись
    // decor-канала рендера.
    assert_eq!(dirty.decor, vec![crate::simulation::ChunkPos { x: 0, y: 0 }]);
}

/// Сброс стека не теряет предметы, когда всё вокруг занято чужими видами:
/// поиск по кольцам расширяется до края мира.
#[test]
fn command_drop_stack_searches_until_free_tile() {
    use crate::simulation::commands::{Command, CommandQueue};
    use crate::simulation::items::{ItemKind, ItemStack};

    let mut world = World::new(WorldSize::new(256), 1);
    let mut queue = CommandQueue::default();
    let mut sched = crate::simulation::Scheduler::default();

    // Замусориваем кольца радиусами 1–2 вокруг центра камнями.
    let center = TilePos { x: 20, y: 20 };
    for dy in -2..=2_i32 {
        for dx in -2..=2_i32 {
            let pos = TilePos { x: center.x + dx, y: center.y + dy };
            world.set_item(pos, Some(ItemStack { kind: ItemKind::Rock, tag: None, count: 1 }));
        }
    }

    queue.push(Command::PlayerDropStack {
        pos: center,
        stack: ItemStack { kind: ItemKind::Stick, tag: None, count: 2 },
    });
    let mut dirty = DirtyTiles::default();
    queue.apply_all(&mut world, None, &mut dirty, &mut sched, 0, &CraftBook::default());

    // Первый свободный тайл — на кольце радиуса 3, обход начинается
    // с угла (dx, dy) = (-3, -3).
    assert_eq!(
        world.item_at(TilePos { x: 17, y: 17 }).map(|s| (s.kind, s.count)),
        Some((ItemKind::Stick, 2))
    );
}

/// Выкладывание и подбор стека через действия: drop_item кладёт весь
/// выбранный стек на соседний тайл, pickup_item возвращает его в инвентарь.
#[test]
fn drop_and_pickup_roundtrip_through_actions() {
    use crate::simulation::items::{ItemKind, ItemStack};

    let mut world = World::new(WorldSize::new(256), 1);
    let id = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 10, y: 10 }));
    let pos = TilePos { x: 11, y: 10 };
    world.set_terrain(pos, TileType::Grass);
    mind_mut(&mut world, id).inventory.items[0] =
        Some(ItemStack { kind: ItemKind::Apple, tag: None, count: 4 });

    // Выкладывание: стек целиком на тайл, слот опустел.
    assert!(actions::drop_item(&mut world, id, pos));
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Apple), 0);
    assert_eq!(
        world.item_at(pos).map(|s| (s.kind, s.count)),
        Some((ItemKind::Apple, 4))
    );

    // Повторное выкладывание — слот пуст, отказ.
    assert!(!actions::drop_item(&mut world, id, pos));

    // Подбор: стек целиком вернулся в инвентарь, тайл освободился.
    assert!(actions::pickup_item(&mut world, id, pos));
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Apple), 4);
    assert!(world.item_at(pos).is_none());
    // Подбор с пустого тайла — отказ.
    assert!(!actions::pickup_item(&mut world, id, pos));
}

/// Бросок одного предмета из выбранного слота: предмет улетает к цели
/// дроп-сущностью, а после полёта, задержки подбора и подхода существо
/// подбирает его обратно.
#[test]
fn throw_selected_flies_and_is_picked_up_again() {
    use crate::simulation::item_entity::THROW_PICKUP_DELAY_TICKS;
    use crate::simulation::items::{ItemKind, ItemStack};

    let mut world = World::new(WorldSize::new(256), 1);
    let id = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 10, y: 10 }));
    world.set_terrain(TilePos { x: 11, y: 10 }, TileType::Grass);
    mind_mut(&mut world, id).inventory.items[0] =
        Some(ItemStack { kind: ItemKind::Apple, tag: None, count: 3 });

    // Бросок в соседний тайл: улетел один предмет, слот не опустел.
    actions::throw_selected(&mut world, id, TilePos { x: 11, y: 10 }, 100);
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Apple), 2);
    assert_eq!(world.item_entities.len(), 1);

    // Предмет в полёте или на задержке подбора не берётся.
    world.tick_item_entities(100 + THROW_PICKUP_DELAY_TICKS - 1);
    assert_eq!(world.item_entities.len(), 1);
    // К этому тику полёт (8 тиков на тайл) давно завершён: предмет лежит
    // в точке падения.
    assert_eq!(
        world.item_entities.items[0].pos,
        WorldPos::of_tile_center(TilePos { x: 11, y: 10 })
    );

    // Существо подходит к месту падения — автоподбор возвращает предмет.
    for _ in 0..6 {
        actions::step_direction(&mut world, id, (1.0, 0.0));
    }
    world.tick_item_entities(100 + THROW_PICKUP_DELAY_TICKS);
    assert!(world.item_entities.is_empty());
    assert_eq!(mind(&world, id).inventory.count_of(ItemKind::Apple), 3);
}

/// Каждое действие собирает с плодового объекта один плод (яблоко или
/// вишню); пустой объект остаётся на тайле и больше не даёт урожая.
#[test]
fn fruit_harvest_gives_one_fruit_per_action() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let apple_pos = TilePos { x: 10, y: 10 };
    let cherry_pos = TilePos { x: 11, y: 10 };
    for pos in [apple_pos, cherry_pos] {
        world.set_terrain(pos, TileType::Grass);
    }
    world.set_object(apple_pos, Some(WorldObject::apple_tree_with_fruit(7)));
    world.set_object(cherry_pos, Some(WorldObject::cherry_bush_with_fruit(9)));

    let actor = spawn_human(&mut world, WorldPos::of_tile_center(apple_pos));

    for remaining in (0..7).rev() {
        assert!(actions::harvest_fruit(&mut world, actor, apple_pos));
        assert_eq!(
            mind(&world, actor).inventory.count_of(ItemKind::Apple),
            u32::from(7 - remaining)
        );
        let tree = world.object_at(apple_pos).copied().expect("яблоня остаётся");
        assert_eq!(tree.kind, ObjectKind::AppleTree);
        assert_eq!(tree.charge, remaining);
    }
    assert!(
        !actions::harvest_fruit(&mut world, actor, apple_pos),
        "плодов на яблоне больше нет"
    );
    assert_eq!(mind(&world, actor).inventory.count_of(ItemKind::Apple), 7);

    for remaining in (0..9).rev() {
        assert!(actions::harvest_fruit(&mut world, actor, cherry_pos));
        assert_eq!(
            mind(&world, actor).inventory.count_of(ItemKind::Cherry),
            u32::from(9 - remaining)
        );
        let bush = world.object_at(cherry_pos).copied().expect("куст остаётся");
        assert_eq!(bush.kind, ObjectKind::CherryBush);
        assert_eq!(bush.charge, remaining);
    }
    assert!(
        !actions::harvest_fruit(&mut world, actor, cherry_pos),
        "плодов на вишнёвом кусте больше нет"
    );
    assert_eq!(mind(&world, actor).inventory.count_of(ItemKind::Cherry), 9);
}

/// Добыча вишнёвого куста: куст ломается, в инвентарь идут 3 палки и
/// половина оставшихся плодов (нечётный остаток округляется вниз).
#[test]
fn destroying_cherry_bush_yields_sticks_and_half_fruit() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 10, y: 10 };
    world.set_terrain(pos, TileType::Grass);
    world.set_object(pos, Some(WorldObject::cherry_bush_with_fruit(9)));

    let actor = spawn_human(&mut world, WorldPos::of_tile_center(pos));
    assert!(actions::interact(&mut world, actor, pos, 0));
    assert!(world.object_at(pos).is_none(), "куст должен исчезнуть");
    let inventory = &mind(&world, actor).inventory;
    assert_eq!(inventory.count_of(ItemKind::Stick), 3);
    assert_eq!(inventory.count_of(ItemKind::Cherry), 4);
}

/// Сбор травы пустой рукой даёт ровно один пучок за действие; тайл
/// превращается в землю лишь с шансом 10%, поэтому до земли выходит
/// несколько сборов. Предмет в руке (кроме ножа) сбор блокирует.
#[test]
fn grass_gathering_yields_one_per_action_and_converts_rarely() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 42);
    let pos = TilePos { x: 20, y: 20 };
    world.set_terrain(pos, TileType::Grass);
    let actor = spawn_human(&mut world, WorldPos::of_tile_center(pos));

    let mut gathers = 0;
    let mut tick = 0;
    while world.terrain_kind(pos) != TileType::Dirt {
        assert!(actions::interact(&mut world, actor, pos, tick));
        gathers += 1;
        tick += 1;
        assert!(gathers < 1000, "шанс 10% обязан рано или поздно сработать");
    }
    assert_eq!(
        mind(&world, actor).inventory.count_of(ItemKind::GrassBunch),
        gathers,
        "каждое действие даёт ровно один пучок"
    );
    assert!(
        gathers > 1,
        "земля с первого раза — вероятность 10% не работает"
    );
    assert!(
        !actions::interact(&mut world, actor, pos, tick),
        "с земли трава не берётся"
    );

    // С палкой в руке трава не собирается: нужна пустая рука или нож.
    let blocked = TilePos { x: 21, y: 20 };
    world.set_terrain(blocked, TileType::ForestGrass);
    mind_mut(&mut world, actor).inventory.items[0] = Some(crate::simulation::ItemStack {
        kind: ItemKind::Stick,
        tag: None,
        count: 1,
    });
    assert!(!actions::interact(&mut world, actor, blocked, 0));
    assert_eq!(world.terrain_kind(blocked), TileType::ForestGrass);

    // С ножом — можно (даже если тайл в этот раз остался травой).
    mind_mut(&mut world, actor).inventory.items[0] = Some(crate::simulation::ItemStack {
        kind: ItemKind::KnifePrimal,
        tag: None,
        count: 1,
    });
    assert!(actions::interact(&mut world, actor, blocked, 1));
}

/// Средняя добыча с одного травяного тайла ≈ 10 пучков (шанс земли 10%):
/// геометрическое распределение считается детерминированным броском.
#[test]
fn grass_tile_average_is_about_ten_bunches() {
    use crate::simulation::items::Inventory;

    let mut world = World::new(WorldSize::new(256), 7);
    let actor = spawn_human(&mut world, WorldPos::of_tile_center(TilePos { x: 20, y: 20 }));

    let mut total = 0_u32;
    let mut tiles = 0_u32;
    for y in 20..24 {
        for x in 20..30 {
            let pos = TilePos { x, y };
            world.set_terrain(pos, TileType::Grass);
            world.entities.get_mut(actor).unwrap().pos = WorldPos::of_tile_center(pos);
            // Инвентарь не должен переполниться и исказить замер.
            mind_mut(&mut world, actor).inventory = Inventory::default();
            let mut tick = 0;
            loop {
                assert!(actions::interact(&mut world, actor, pos, tick));
                total += 1;
                tick += 1;
                if world.terrain_kind(pos) == TileType::Dirt {
                    break;
                }
                assert!(tick < 1000);
            }
            tiles += 1;
        }
    }
    let average = total as f32 / tiles as f32;
    assert!(
        (5.0..20.0).contains(&average),
        "среднее {average} пучков на тайл далеко от 10"
    );
}

/// Захваченный кролик ест траву действием ЛКМ: сытость растёт на 15,
/// рельеф не меняется, кулдаун общий с автономным выпасом.
#[test]
fn rabbit_player_grazes_grass_with_cooldown() {
    use crate::simulation::hunger::Hunger;

    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 20, y: 20 };
    world.set_terrain(pos, TileType::Grass);
    let rabbit = world
        .entities
        .spawn(EntityKind::Rabbit, WorldPos::of_tile_center(pos));
    world.entities.get_mut(rabbit).unwrap().hunger = Hunger::with_value(50.0);

    assert!(actions::graze(&mut world, rabbit, pos, 10));
    let hunger = world.entities.get(rabbit).unwrap().hunger.value();
    assert!((64.9..65.1).contains(&hunger), "после выпаса ~65, а не {hunger}");
    assert_eq!(world.entities.get(rabbit).unwrap().next_graze_tick, 60);
    assert_eq!(world.terrain_kind(pos), TileType::Grass, "трава не съедается");

    assert!(!actions::graze(&mut world, rabbit, pos, 59), "кулдаун");
    assert!(actions::graze(&mut world, rabbit, pos, 60), "кулдаун вышел");

    // Не трава и не кролик — отказ.
    let dirt = TilePos { x: 21, y: 20 };
    world.set_terrain(dirt, TileType::Dirt);
    assert!(!actions::graze(&mut world, rabbit, dirt, 200));
    let human = spawn_human(&mut world, WorldPos::of_tile_center(pos));
    world.set_terrain(pos, TileType::Grass);
    assert!(!actions::graze(&mut world, human, pos, 200));
}

/// Мотыга в руке ЛКМ превращает траву в землю, а землю в пашню; ПКМ по
/// пустой пашне возвращает землю.
#[test]
fn hoe_plows_grass_to_dirt_then_farmland_and_back() {
    use crate::simulation::items::ItemKind;

    let mut world = World::new(WorldSize::new(256), 42);
    let pos = TilePos { x: 20, y: 20 };
    world.set_terrain(pos, TileType::Grass);
    let actor = spawn_human(&mut world, WorldPos::of_tile_center(pos));
    mind_mut(&mut world, actor).inventory.items[0] = Some(crate::simulation::ItemStack {
        kind: ItemKind::HoePrimal,
        tag: None,
        count: 1,
    });

    assert!(actions::interact(&mut world, actor, pos, 0));
    assert_eq!(world.terrain_kind(pos), TileType::Dirt, "трава → земля");
    assert!(actions::interact(&mut world, actor, pos, 0));
    assert_eq!(world.terrain_kind(pos), TileType::Farmland, "земля → пашня");
    // Пашня повторно не пашется (не земля) — но и не ломается.
    assert!(!actions::interact(&mut world, actor, pos, 0));
    assert_eq!(world.terrain_kind(pos), TileType::Farmland);

    assert!(actions::unplow(&mut world, actor, pos));
    assert_eq!(world.terrain_kind(pos), TileType::Dirt, "пашня → земля");
}

/// Реестр предметов: дискриминанты совпадают с порядком `ALL`, строковые id
/// уникальны, а обратные преобразования (`from_id`, `from_discriminant`)
/// возвращают тот же вид. Проверка ловит рассинхрон массивов иконок/текстур.
#[test]
fn item_registry_is_consistent() {
    use crate::simulation::items::{ItemKind, ITEM_KIND_COUNT};
    use std::collections::HashSet;

    assert_eq!(ItemKind::ALL.len(), ITEM_KIND_COUNT);
    let mut ids = HashSet::new();
    for (index, kind) in ItemKind::ALL.into_iter().enumerate() {
        assert_eq!(kind as usize, index, "дискриминант {kind:?} не совпадает с ALL");
        assert!(ids.insert(kind.id()), "дубликат строкового id: {}", kind.id());
        assert_eq!(ItemKind::from_id(kind.id()), Some(kind));
        assert_eq!(ItemKind::from_discriminant(kind as u8), Some(kind));
    }
    assert_eq!(ItemKind::from_discriminant(ITEM_KIND_COUNT as u8), None);
}

/// Пассивная регенерация: сытый (выше 80.0) организм с неполным здоровьем
/// тратит 2.0 сытости раз в 200 тиков на 1.0 HP.
#[test]
fn satiated_entity_regen_hp() {
    use crate::simulation::hunger::Hunger;

    let mut world = World::new(WorldSize::new(256), 1);
    let land = TilePos { x: 20, y: 20 };
    world.set_terrain(land, TileType::Grass);
    let id = spawn_human(&mut world, WorldPos::of_tile_center(land));
    {
        let entity = entity_mut(&mut world, id);
        entity.hp = 50.0;
        entity.hunger = Hunger::with_value(90.0);
    }
    // Один тик голода = один вызов `tick_hunger`; на 200-м срабатывает реген.
    for _ in 0..200 {
        crate::simulation::actions::tick_hunger(&mut world, id, false);
    }
    let entity = entity(&world, id);
    assert!(
        (entity.hp - 51.0).abs() < 1e-4,
        "должен восстановиться 1 HP, hp = {}",
        entity.hp
    );
    // 200 тиков стояния (0.0005) + 2.0 цены регенерации.
    let expected_hunger = 90.0 - 200.0 * 0.0005 - 2.0;
    assert!(
        (entity.hunger.value() - expected_hunger).abs() < 1e-2,
        "сытость должна снизиться на расход и цену регенерации, = {}",
        entity.hunger.value()
    );
}

/// При полном HP регенерация не тратит сытость (скип).
#[test]
fn regen_skips_at_full_hp() {
    use crate::simulation::hunger::Hunger;

    let mut world = World::new(WorldSize::new(256), 1);
    let land = TilePos { x: 20, y: 20 };
    world.set_terrain(land, TileType::Grass);
    let id = spawn_human(&mut world, WorldPos::of_tile_center(land));
    {
        let entity = entity_mut(&mut world, id);
        entity.hp = entity.kind.max_hp();
        entity.hunger = Hunger::with_value(90.0);
    }
    for _ in 0..400 {
        crate::simulation::actions::tick_hunger(&mut world, id, false);
    }
    let entity = entity(&world, id);
    let expected_hunger = 90.0 - 400.0 * 0.0005;
    assert!(
        (entity.hunger.value() - expected_hunger).abs() < 1e-2,
        "сытость расходуется только на активность, = {}",
        entity.hunger.value()
    );
}
