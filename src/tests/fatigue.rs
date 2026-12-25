//! Тесты усталости, восстановления и сна в шалаше.

use crate::simulation::actions;
use crate::simulation::commands::Command;
use crate::simulation::entities::{EntityKind, EntityState};
use crate::simulation::fatigue::{
    FATIGUE_MAX, SLEEP_MAX_TICKS, SLEEP_MIN_FATIGUE, SLEEP_WAKE_FATIGUE, SLEEP_WAKE_HUNGER,
    WORK_FATIGUE, WORK_LOAD_LIGHT,
};
use crate::simulation::hunger::Hunger;
use crate::simulation::items::ItemKind;
use crate::simulation::objects::{BuildingKind, WorldObject};
use crate::simulation::{ControlledTick, Scheduler, TilePos, World, WorldPos, WorldSize};

fn setup() -> (World, u64, TilePos) {
    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 20, y: 20 };
    world.set_terrain(pos, crate::simulation::TileType::Grass);
    world.set_object(pos, Some(WorldObject::building(BuildingKind::Hut)));
    let id = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(pos));
    (world, id, pos)
}

fn entity(world: &World, id: u64) -> &crate::simulation::SimEntity {
    world.entities.get(id).expect("существо существует")
}

fn entity_mut(world: &mut World, id: u64) -> &mut crate::simulation::SimEntity {
    world.entities.get_mut(id).expect("существо существует")
}

fn tick_controlled(world: &mut World, id: u64, tick: u64) {
    world.tick_entities(
        tick,
        Some(ControlledTick {
            actor: id,
            dir: (0.0, 0.0),
        }),
    );
}

/// Восстановление в покое тратит сытость пропорционально снятой усталости.
#[test]
fn rest_recovers_fatigue_and_spends_hunger() {
    let (mut world, id, _) = setup();
    let base_rate = entity(&world, id).metabolism.base_rate();
    entity_mut(&mut world, id).fatigue = crate::simulation::Fatigue::with_value(10.0);
    let base_hunger = crate::simulation::HUNGER_MAX;
    for _ in 0..200 {
        assert!(actions::tick_hunger(&mut world, id, false));
    }
    let e = entity(&world, id);
    let recovered = 10.0 - e.fatigue.value();
    assert!(recovered > 0.0 && recovered < 10.0, "recovered = {recovered}");
    let hunger_loss = base_hunger - e.hunger.value();
    let base_loss = base_rate * 200.0;
    assert!(
        hunger_loss > base_loss + 1e-3,
        "восстановление тратит сытость: loss {hunger_loss}, base {base_loss}"
    );
}

/// Сон в шалаше восстанавливает усталость быстрее, чем бодрствование.
#[test]
fn sleep_recovers_fatigue_faster_than_rest() {
    let (mut awake_world, awake_id, _) = setup();
    let (mut sleep_world, sleep_id, pos) = setup();
    let awake_base_loss = {
        let e = entity(&awake_world, awake_id);
        e.metabolism.drain_per_tick(crate::simulation::hunger::Activity::Idle, false) * 100.0
    };
    let sleep_base_loss = {
        let e = entity(&sleep_world, sleep_id);
        e.metabolism.drain_per_tick(crate::simulation::hunger::Activity::Idle, true) * 100.0
    };
    {
        let e = entity_mut(&mut awake_world, awake_id);
        e.fatigue = crate::simulation::Fatigue::with_value(50.0);
        e.hunger = Hunger::with_value(90.0);
    }
    {
        let e = entity_mut(&mut sleep_world, sleep_id);
        e.fatigue = crate::simulation::Fatigue::with_value(50.0);
        e.hunger = Hunger::with_value(90.0);
    }
    assert!(actions::sleep_in_hut(
        &mut sleep_world,
        sleep_id,
        pos,
        SLEEP_MAX_TICKS
    ));
    for tick in 0..100 {
        tick_controlled(&mut awake_world, awake_id, tick);
        tick_controlled(&mut sleep_world, sleep_id, tick);
    }
    let awake = entity(&awake_world, awake_id);
    let asleep = entity(&sleep_world, sleep_id);
    let awake_recovered = 50.0 - awake.fatigue.value();
    let sleep_recovered = 50.0 - asleep.fatigue.value();
    assert!(awake_recovered > 0.0, "rest recovers fatigue");
    assert!(sleep_recovered > awake_recovered, "sleep recovers faster");
    assert!(asleep.sleeping, "сон ещё не окончен");
    // Расход сытости = метаболизм за тики + доля от восстановленной усталости.
    let awake_loss = 90.0 - awake.hunger.value();
    let sleep_loss = 90.0 - asleep.hunger.value();
    assert!(
        awake_loss > awake_base_loss + 1e-3,
        "awake loss {awake_loss}, base {awake_base_loss}"
    );
    assert!(
        sleep_loss > sleep_base_loss + 1e-3,
        "sleep loss {sleep_loss}, base {sleep_base_loss}"
    );
}

/// Нагрузка ускоряет метаболизм: ходьба и плавание расходуют сытость быстрее покоя.
#[test]
fn load_speeds_metabolism() {
    let mut world = World::new(WorldSize::new(256), 1);
    let land = TilePos { x: 20, y: 20 };
    let water = TilePos { x: 21, y: 20 };
    world.set_terrain(land, crate::simulation::TileType::Grass);
    world.set_terrain(water, crate::simulation::TileType::Water);
    let idle = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(land));
    let walking = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(land));
    let swimming = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(water));
    for _ in 0..100 {
        actions::tick_hunger(&mut world, idle, false);
        actions::tick_hunger(&mut world, walking, true);
        actions::tick_hunger(&mut world, swimming, false);
    }
    let idle_loss = crate::simulation::HUNGER_MAX - entity(&world, idle).hunger.value();
    let walking_loss = crate::simulation::HUNGER_MAX - entity(&world, walking).hunger.value();
    let swimming_loss = crate::simulation::HUNGER_MAX - entity(&world, swimming).hunger.value();
    assert!(walking_loss > idle_loss, "walking {walking_loss} > idle {idle_loss}");
    assert!(swimming_loss > walking_loss, "swimming {swimming_loss} > walking {walking_loss}");
}

/// Фактор метаболизма масштабирует и тиковый расход, и расход за работу.
#[test]
fn metabolism_factor_scales_drain_and_work_cost() {
    let (mut world, id, _) = setup();
    let work_pos = TilePos { x: 21, y: 20 };
    world.set_object(work_pos, Some(WorldObject::bush()));

    let normal = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(work_pos));
    let fast = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(work_pos));
    entity_mut(&mut world, fast).metabolism.set_factor(2.0);
    let normal_work = world
        .entities
        .spawn(EntityKind::Human, WorldPos { x: 22.5, y: 20.5 });
    let fast_work = world
        .entities
        .spawn(EntityKind::Human, WorldPos { x: 22.5, y: 20.5 });
    entity_mut(&mut world, fast_work).metabolism.set_factor(2.0);

    for _ in 0..100 {
        actions::tick_hunger(&mut world, normal, false);
        actions::tick_hunger(&mut world, fast, false);
    }
    let normal_loss = crate::simulation::HUNGER_MAX - entity(&world, normal).hunger.value();
    let fast_loss = crate::simulation::HUNGER_MAX - entity(&world, fast).hunger.value();
    assert!(
        (fast_loss / normal_loss - 2.0).abs() < 0.05,
        "normal {normal_loss}, fast {fast_loss}"
    );

    entity_mut(&mut world, normal_work).hunger = Hunger::with_value(100.0);
    entity_mut(&mut world, fast_work).hunger = Hunger::with_value(100.0);
    assert!(actions::interact(&mut world, normal_work, work_pos, 0));
    let bush2 = TilePos { x: 21, y: 20 };
    world.set_object(bush2, Some(WorldObject::bush()));
    assert!(actions::interact(&mut world, fast_work, bush2, 0));
    let normal_cost = 100.0 - entity(&world, normal_work).hunger.value();
    let fast_cost = 100.0 - entity(&world, fast_work).hunger.value();
    assert!(fast_cost > normal_cost, "work cost scales with factor");
    let _ = id;
}

/// Даже при максимальной усталости ходьба продолжает расходовать сытость.
#[test]
fn walking_burns_hunger_at_fatigue_cap() {
    let (mut world, id, _) = setup();
    entity_mut(&mut world, id).fatigue =
        crate::simulation::Fatigue::with_value(FATIGUE_MAX);
    for _ in 0..100 {
        actions::tick_hunger(&mut world, id, true);
    }
    let e = entity(&world, id);
    assert_eq!(e.fatigue.value(), FATIGUE_MAX, "усталость на пределе");
    assert!(
        e.hunger.value() < crate::simulation::HUNGER_MAX - 0.1,
        "ходьба тратит сытость и на пределе усталости: {}",
        e.hunger.value()
    );
}

/// Для сна нужна усталость строго выше порога; еда и вход в шалаш сами
/// сон не запускают.
#[test]
fn sleep_requires_fatigue_above_threshold() {
    let (mut world, id, pos) = setup();
    entity_mut(&mut world, id).fatigue = crate::simulation::Fatigue::with_value(SLEEP_MIN_FATIGUE);
    assert!(!actions::sleep_in_hut(&mut world, id, pos, SLEEP_MAX_TICKS));
    assert!(!entity(&world, id).sleeping);
    assert!(!entity(&world, id).is_inside_hut(&world));

    entity_mut(&mut world, id).fatigue =
        crate::simulation::Fatigue::with_value(SLEEP_MIN_FATIGUE + 0.1);
    assert!(actions::sleep_in_hut(&mut world, id, pos, SLEEP_MAX_TICKS));
    assert!(entity(&world, id).sleeping);
    assert_eq!(world.hut_residents(pos), [id, 0]);
}

/// Сон прерывается отдохнувшим существом (усталость ниже порога), но
/// существо остаётся внутри шалаша.
#[test]
fn sleepy_wakes_when_rested_and_stays_inside() {
    let (mut world, id, pos) = setup();
    entity_mut(&mut world, id).fatigue = crate::simulation::Fatigue::with_value(30.0);
    assert!(actions::sleep_in_hut(&mut world, id, pos, SLEEP_MAX_TICKS));
    entity_mut(&mut world, id).fatigue =
        crate::simulation::Fatigue::with_value(SLEEP_WAKE_FATIGUE + 0.005);
    tick_controlled(&mut world, id, 0);
    let e = entity(&world, id);
    assert!(!e.sleeping, "отдохнувший просыпается");
    assert_eq!(e.sleep_ticks, 0);
    assert!(e.is_inside_hut(&world), "после пробуждения остаётся в шалаше");
    assert_eq!(e.state, EntityState::Lying);
}

/// Сон прерывается, если голод опустился ниже 20 пунктов.
#[test]
fn sleep_wakes_when_hunger_below_threshold() {
    let (mut world, id, pos) = setup();
    {
        let e = entity_mut(&mut world, id);
        e.fatigue = crate::simulation::Fatigue::with_value(60.0);
        e.hunger = Hunger::with_value(SLEEP_WAKE_HUNGER + 0.01);
    }
    assert!(actions::sleep_in_hut(&mut world, id, pos, SLEEP_MAX_TICKS));
    for tick in 0..50 {
        tick_controlled(&mut world, id, tick);
        if !entity(&world, id).sleeping {
            break;
        }
    }
    let e = entity(&world, id);
    assert!(!e.sleeping, "голодный просыпается");
    assert!(e.is_inside_hut(&world));
}

/// Сессия сна ограничена восемью игровыми часами.
#[test]
fn sleep_wakes_after_max_duration() {
    let (mut world, id, pos) = setup();
    {
        let e = entity_mut(&mut world, id);
        e.fatigue = crate::simulation::Fatigue::with_value(FATIGUE_MAX);
        e.hunger = Hunger::with_value(100.0);
    }
    assert!(actions::sleep_in_hut(&mut world, id, pos, SLEEP_MAX_TICKS));
    entity_mut(&mut world, id).sleep_ticks = SLEEP_MAX_TICKS - 1;
    tick_controlled(&mut world, id, 0);
    let e = entity(&world, id);
    assert!(!e.sleeping, "через восемь часов сон заканчивается");
    assert!(e.is_inside_hut(&world));
}

/// Движение будит спящего, но в этот тик не выводит его из шалаша.
#[test]
fn movement_wakes_sleeper_inside_hut() {
    let (mut world, id, pos) = setup();
    entity_mut(&mut world, id).fatigue = crate::simulation::Fatigue::with_value(50.0);
    assert!(actions::sleep_in_hut(&mut world, id, pos, SLEEP_MAX_TICKS));
    let before = entity(&world, id).pos;
    world.tick_entities(
        0,
        Some(ControlledTick {
            actor: id,
            dir: (1.0, 0.0),
        }),
    );
    let e = entity(&world, id);
    assert!(!e.sleeping, "движение будит");
    assert!(e.is_inside_hut(&world), "в этот тик существо остаётся внутри");
    assert_eq!(e.pos, before);
}

/// Рабочие действия и крафт пишут долг в усталость.
#[test]
fn work_and_craft_add_fatigue() {
    let mut world = World::new(WorldSize::new(256), 1);
    let pos = TilePos { x: 20, y: 20 };
    world.set_object(pos, Some(WorldObject::bush()));
    let id = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(TilePos { x: 20, y: 21 }));
    assert!(actions::interact(&mut world, id, pos, 0));
    let after_work = entity(&world, id).fatigue.value();
    let work_cost = WORK_FATIGUE * WORK_LOAD_LIGHT;
    assert!((after_work - work_cost).abs() < 1e-4, "fatigue = {after_work}");

    let mut queue = crate::simulation::commands::CommandQueue::default();
    queue.push(Command::PlayerCraft { count: 2 });
    let mut dirty = crate::simulation::DirtyTiles::default();
    let mut sched = Scheduler::default();
    queue.apply_all(
        &mut world,
        Some(id),
        &mut dirty,
        &mut sched,
        0,
        &crate::simulation::CraftBook::default(),
    );
    let after_craft = entity(&world, id).fatigue.value();
    assert!(
        (after_craft - work_cost * 3.0).abs() < 1e-4,
        "fatigue = {after_craft}"
    );
}

/// Виды различаются базовым метаболизмом, а особи — стабильным разбросом
/// ±10% от вида.
#[test]
fn species_metabolism_and_individual_variation() {
    assert!(
        EntityKind::Rabbit.base_metabolism_rate() > EntityKind::Wolf.base_metabolism_rate()
    );
    assert!(
        EntityKind::Wolf.base_metabolism_rate() > EntityKind::Human.base_metabolism_rate()
    );
    let base = EntityKind::Human.base_metabolism_rate();
    let mut first_world = World::new(WorldSize::new(256), 1);
    let mut second_world = World::new(WorldSize::new(256), 1);
    for _ in 0..8 {
        let a = first_world
            .entities
            .spawn(EntityKind::Human, WorldPos { x: 5.5, y: 5.5 });
        let b = second_world
            .entities
            .spawn(EntityKind::Human, WorldPos { x: 5.5, y: 5.5 });
        let rate = entity(&first_world, a).metabolism.base_rate();
        assert_eq!(rate, entity(&second_world, b).metabolism.base_rate());
        assert!(
            rate >= base * 0.899 && rate <= base * 1.101,
            "rate = {rate}, base = {base}"
        );
    }
}

/// Эффективность инструмента задаёт порядок copper > primal и saw > axe,
/// а нагрузка действия делится на эффективность.
#[test]
fn tools_reduce_work_load_by_efficiency() {
    assert!(ItemKind::PickaxeCopper.tool_efficiency() > ItemKind::PickaxePrimal.tool_efficiency());
    assert!(ItemKind::AxeCopper.tool_efficiency() > ItemKind::AxePrimal.tool_efficiency());
    assert!(ItemKind::SawCopper.tool_efficiency() > ItemKind::AxeCopper.tool_efficiency());

    let mut world = World::new(WorldSize::new(256), 1);
    let tree_axe = TilePos { x: 10, y: 10 };
    let tree_saw = TilePos { x: 20, y: 10 };
    world.set_object(tree_axe, Some(WorldObject::tree()));
    world.set_object(tree_saw, Some(WorldObject::tree()));
    let axe_actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(TilePos { x: 11, y: 11 }));
    world.entities.get_mut(axe_actor).unwrap().mind.as_mut().unwrap().inventory.add(ItemKind::AxePrimal, 1);
    let saw_actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(TilePos { x: 21, y: 11 }));
    world.entities.get_mut(saw_actor).unwrap().mind.as_mut().unwrap().inventory.add(ItemKind::SawCopper, 1);

    assert!(!actions::interact(&mut world, axe_actor, tree_axe, 0));
    assert!(!actions::interact(&mut world, saw_actor, tree_saw, 0));
    let axe_fatigue = entity(&world, axe_actor).fatigue.value();
    let saw_fatigue = entity(&world, saw_actor).fatigue.value();
    assert!(axe_fatigue > 0.0);
    assert!(
        saw_fatigue < axe_fatigue,
        "saw {saw_fatigue} < axe {axe_fatigue}"
    );

    let rock_primal = TilePos { x: 5, y: 5 };
    let rock_copper = TilePos { x: 6, y: 5 };
    world.set_object(rock_primal, Some(WorldObject::rock(5)));
    world.set_object(rock_copper, Some(WorldObject::rock(5)));
    let primal_actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(TilePos { x: 5, y: 6 }));
    world.entities.get_mut(primal_actor).unwrap().mind.as_mut().unwrap().inventory.add(ItemKind::PickaxePrimal, 1);
    let copper_actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(TilePos { x: 6, y: 6 }));
    world.entities.get_mut(copper_actor).unwrap().mind.as_mut().unwrap().inventory.add(ItemKind::PickaxeCopper, 1);
    assert!(actions::interact(&mut world, primal_actor, rock_primal, 0));
    assert!(actions::interact(&mut world, copper_actor, rock_copper, 0));
    let primal_fatigue = entity(&world, primal_actor).fatigue.value();
    let copper_fatigue = entity(&world, copper_actor).fatigue.value();
    assert!(
        copper_fatigue < primal_fatigue,
        "copper {copper_fatigue} < primal {primal_fatigue}"
    );
}
