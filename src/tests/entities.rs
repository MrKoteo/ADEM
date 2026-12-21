//! Тесты существ: спавн и HP волков, автомат состояний, анимация ходьбы,
//! поведение в воде, команды Spawn/RemoveEntity.

use crate::simulation::crafts::CraftBook;
use crate::simulation::dirty::DirtyTiles;
use crate::simulation::tile::TileType;
use crate::simulation::world::{TilePos, World, WorldSize};

/// Автомат волка никогда не переходит между ходьбой и лежанием напрямую:
/// между ними обязательно есть стояние. За длинную симуляцию волк должен
/// побывать во всех трёх состояниях.
#[test]
fn wolf_always_stands_between_walking_and_lying() {
    use crate::simulation::entities::{EntityKind, EntityState};
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 7);
    world
        .entities
        .spawn(EntityKind::Wolf, WorldPos { x: 100.5, y: 100.5 });

    let mut previous = world.entities.entities[0].state;
    let mut seen_standing = false;
    let mut seen_walking = false;
    let mut seen_lying = false;

    for tick in 1..=30_000_u64 {
        world.tick_entities(tick, None);
        let state = world.entities.entities[0].state;
        assert!(
            !matches!(
                (previous, state),
                (EntityState::Walking, EntityState::Lying)
                    | (EntityState::Lying, EntityState::Walking)
            ),
            "прямой переход {previous:?} → {state:?} на тике {tick}"
        );
        match state {
            EntityState::Standing => seen_standing = true,
            EntityState::Walking => seen_walking = true,
            EntityState::Lying => seen_lying = true,
        }
        previous = state;
    }

    assert!(seen_standing, "волк ни разу не стоял");
    assert!(seen_walking, "волк ни разу не ходил");
    assert!(seen_lying, "волк ни разу не лежал");
}

/// Волк не заходит в глубокую воду, даже если гуляет рядом с ней.
#[test]
fn wolf_never_enters_deep_water() {
    use crate::simulation::entities::{EntityKind, EntityState};
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 3);
    for y in 0..256 {
        world.set_terrain(TilePos { x: 20, y }, TileType::DeepWater);
    }
    world
        .entities
        .spawn(EntityKind::Wolf, WorldPos { x: 15.5, y: 128.5 });

    let mut seen_walking = false;
    for tick in 1..=5000_u64 {
        world.tick_entities(tick, None);
        let wolf = &world.entities.entities[0];
        assert!(
            wolf.pos.x.floor() < 20.0,
            "волк вошёл в глубокую воду: x={} на тике {tick}",
            wolf.pos.x
        );
        seen_walking |= wolf.state == EntityState::Walking;
    }
    assert!(seen_walking, "волк должен был хотя бы раз пойти");
}

/// Перетаскивание существа командой редактора переносит его в точку,
/// выравнивает интерполяцию и сбрасывает состояние в стояние.
#[test]
fn move_entity_command_places_and_stands() {
    use crate::simulation::commands::{Command, CommandQueue};
    use crate::simulation::entities::{EntityKind, EntityState};
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 1);
    let mut queue = CommandQueue::default();
    let mut sched = crate::simulation::Scheduler::default();
    let id = world.entities.spawn(EntityKind::Wolf, WorldPos { x: 3.5, y: 4.5 });

    let target = WorldPos { x: 12.25, y: 9.75 };
    queue.push(Command::MoveEntity { id, pos: target });
    let mut dirty = DirtyTiles::default();
    queue.apply_all(&mut world, None, &mut dirty, &mut sched, 0, &CraftBook::default());

    let wolf = &world.entities.entities[0];
    assert_eq!(wolf.pos, target);
    assert_eq!(wolf.prev_pos, target, "рендер не должен догонять старое место");
    assert_eq!(wolf.target, target);
    assert_eq!(wolf.state, EntityState::Standing);
    assert!(dirty.is_empty(), "перенос существа не меняет terrain-блок");
}

/// Волк не стоит и не лежит в воде: оказавшись в пруду, он сразу идёт
/// к берегу, а не отдыхает на воде.
#[test]
fn wolf_never_rests_in_water() {
    use crate::simulation::entities::{EntityKind, EntityState};
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 5);
    for y in 50..55 {
        for x in 50..55 {
            world.set_terrain(TilePos { x, y }, TileType::Water);
        }
    }
    world
        .entities
        .spawn(EntityKind::Wolf, WorldPos { x: 52.5, y: 52.5 });

    let mut left_water = false;
    for tick in 1..=3000_u64 {
        world.tick_entities(tick, None);
        let wolf = &world.entities.entities[0];
        let tile = TilePos {
            x: wolf.pos.x.floor() as i32,
            y: wolf.pos.y.floor() as i32,
        };
        if world.terrain_kind(tile).is_water() {
            assert_eq!(
                wolf.state,
                EntityState::Walking,
                "волк отдыхает в воде на тике {tick}"
            );
        } else {
            left_water = true;
        }
    }
    assert!(left_water, "волк так и не выбрался на сушу");
}

/// После долгого плавания волк бросает прежнюю водную цель и идёт
/// кратчайшим путём к ближайшей суше.
#[test]
fn wolf_water_panic_retargets_nearest_land() {
    use crate::simulation::entities::{EntityKind, EntityState};
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 5);
    for y in 50..55 {
        for x in 50..55 {
            world.set_terrain(TilePos { x, y }, TileType::Water);
        }
    }
    world
        .entities
        .spawn(EntityKind::Wolf, WorldPos { x: 52.5, y: 52.5 });
    {
        let wolf = &mut world.entities.entities[0];
        wolf.state = EntityState::Walking;
        wolf.state_ticks = 0;
        wolf.state_duration = 10_000;
        wolf.target = WorldPos { x: 53.5, y: 53.5 };
        wolf.water_ticks = u16::MAX;
    }

    world.tick_entities(1, None);
    let wolf = &world.entities.entities[0];
    let target = TilePos {
        x: wolf.target.x.floor() as i32,
        y: wolf.target.y.floor() as i32,
    };
    assert!(!world.terrain_kind(target).is_water(), "цель должна быть на суше");
    assert_eq!(wolf.state, EntityState::Walking, "волк должен плыть к берегу");
}

// Модификаторы рельефа — общие правила мира: существа замедляются на горе
// вдвое и на мелководье втрое, как и игрок.
//#[test]

/// Голодный кролик ест траву под собой: +15 сытости, затем кулдаун
/// 50 тиков, в течение которого повторного поедания нет.
#[test]
fn rabbit_grazes_on_grass_with_cooldown() {
    use crate::simulation::entities::{EntityKind, EntityState};
    use crate::simulation::hunger::Hunger;
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 1);
    let tile = TilePos { x: 10, y: 10 };
    world.set_terrain(tile, TileType::Grass);
    let rabbit = world
        .entities
        .spawn(EntityKind::Rabbit, WorldPos::of_tile_center(tile));
    {
        let entity = world.entities.get_mut(rabbit).unwrap();
        entity.hunger = Hunger::with_value(50.0);
        entity.state = EntityState::Standing;
        entity.state_duration = u64::MAX;
    }

    world.tick_entities(1, None);
    let after_first = world.entities.get(rabbit).unwrap();
    let first_hunger = after_first.hunger.value();
    assert!(
        (64.9..65.1).contains(&first_hunger),
        "после поедания должно быть ~65, а не {first_hunger}"
    );
    assert_eq!(after_first.next_graze_tick, 51, "кулдаун 50 тиков");

    // Внутри кулдауна кролик не ест: сытость только тратится.
    world.tick_entities(2, None);
    let second_hunger = world.entities.get(rabbit).unwrap().hunger.value();
    assert!(
        second_hunger < first_hunger,
        "внутри кулдауна не должно быть прибавки"
    );

    // На границе кулдауна — снова ест.
    world.tick_entities(51, None);
    let third_hunger = world.entities.get(rabbit).unwrap().hunger.value();
    assert!(
        third_hunger > 79.0,
        "на тике 51 кролик должен снова поесть, а не {third_hunger}"
    );
}

/// Пол, возраст и индивидуальная продолжительность жизни разыгрываются при
/// спавне: возраст — 20–80% жизни, сама жизнь — номинал вида ±10%.
#[test]
fn spawned_entities_get_age_gender_and_lifespan() {
    use crate::simulation::entities::{EntityKind, Gender};
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 1);
    let id = world
        .entities
        .spawn(EntityKind::Human, WorldPos { x: 10.5, y: 10.5 });
    let entity = world.entities.get(id).unwrap();

    assert!(matches!(entity.gender, Gender::Male | Gender::Female));
    let nominal = EntityKind::Human.nominal_lifespan_ticks();
    assert!(
        entity.lifetime_ticks >= nominal * 9 / 10 && entity.lifetime_ticks <= nominal * 11 / 10,
        "продолжительность жизни вне ±10%: {} из {nominal}",
        entity.lifetime_ticks
    );
    assert!(
        entity.age_ticks >= entity.lifetime_ticks * 2 / 10
            && entity.age_ticks <= entity.lifetime_ticks * 8 / 10,
        "стартовый возраст вне 20–80%"
    );
    assert!(entity.age_years() <= entity.lifespan_years());
}

/// Достигнув индивидуальной продолжительности жизни, существо умирает
/// обычной смертью (удаляется из мира и оставляет лут).
#[test]
fn entity_dies_of_old_age() {
    use crate::simulation::entities::EntityKind;
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 1);
    let id = world
        .entities
        .spawn(EntityKind::Rabbit, WorldPos { x: 10.5, y: 10.5 });
    {
        let entity = world.entities.get_mut(id).unwrap();
        entity.age_ticks = entity.lifetime_ticks - 1;
    }
    world.tick_entities(1, None);
    assert!(
        world.entities.get(id).is_none(),
        "существо должно умереть от старости"
    );
}

/// Существа подчиняются общему правилу высоты: волк не поднимается на
/// обрыв круче 16 уровней, даже если цель брожения лежит за ним.
#[test]
fn wandering_wolf_cannot_climb_steep_cliff() {
    use crate::simulation::entities::{EntityKind, EntityState};
    use crate::simulation::world::WorldPos;

    let mut world = World::new(WorldSize::new(256), 1);
    world.set_height(TilePos { x: 10, y: 10 }, 0);
    world.set_height(TilePos { x: 11, y: 10 }, 40);
    let id = world
        .entities
        .spawn(EntityKind::Wolf, WorldPos { x: 10.5, y: 10.5 });
    {
        let wolf = world.entities.get_mut(id).unwrap();
        wolf.state = EntityState::Walking;
        wolf.state_ticks = 0;
        wolf.state_duration = u64::MAX;
        wolf.target = WorldPos { x: 12.5, y: 10.5 };
        wolf.stuck_ticks = 0;
    }
    for tick in 1..=5 {
        world.tick_entities(tick, None);
    }
    let x = world.entities.get(id).unwrap().pos.x;
    assert!(x < 11.0, "волк не поднялся на обрыв: x = {x}");
}
