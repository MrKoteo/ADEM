//! Строительство, разрушение и шалаши.

use super::*;

/// Строит постройку на тайле: проверяет место и радиус, списывает плату.
/// Контейнер станции создаётся вместе с постройкой. `false` — нет цены,
/// места, далеко или не хватает предметов.
pub fn build(world: &mut World, actor: u64, pos: TilePos, kind: BuildingKind) -> bool {
    let Some(cost) = crate::simulation::objects::build_cost(kind) else {
        return false;
    };
    if !reachable(world, actor, pos) || !crate::simulation::commands::buildable_at(world, pos) {
        return false;
    }

    let tool = selected_item(world, actor).filter(|kind| kind.tool_class() == Some(ToolClass::Hammer));
    let paid = mind_mut(world, actor).is_some_and(|m| m.inventory.take_cost(cost));
    if !paid {
        return false;
    }
    if world.crop_at(pos).is_some() {
        world.set_crop(pos, None);
    }
    world.set_object_with_container(pos, Some(WorldObject::building(kind)));
    add_work_fatigue(world, actor, tool_load(WORK_LOAD_HEAVY, tool));
    // Костёр основывает поселение; строитель сразу становится его жителем.
    if kind == BuildingKind::Campfire {
        let settlement = match world.settlements.at_center(pos) {
            Some(existing) => existing.id,
            None => world.settlements.create(pos),
        };
        if let Some(settlement) = world.settlements.get_mut(settlement) {
            settlement.add_member(actor);
        }
        if let Some(m) = mind(world, actor) {
            let known = m.knowledge;
            if let Some(settlement) = world.settlements.get_mut(settlement) {
                known.for_each(|index| {
                    settlement.shared_knowledge.insert(index);
                });
            }
        }
    }
    true
}

/// Ломание постройки зажатием ЛКМ (любым предметом, включая лук —
/// «разбирать» можно чем угодно). Ввод шлёт команду каждый кадр зажатия;
/// прогресс копит тики непрерывного зажатия (зазор больше
/// `BUILDING_BREAK_RESET_TICKS` — зажатие прервано, счёт с нуля).
/// Набралось `BUILDING_BREAK_TICKS` — постройка разрушается: на землю
/// падают предметы цены (если задана) и всё содержимое контейнера станции.
/// `false` — ломать нечего, далеко или прогресс ещё не набран.
pub fn break_building(world: &mut World, actor: u64, pos: TilePos, tick: u64) -> bool {
    let Some(obj) = world.object_at(pos) else {
        return false;
    };
    let ObjectKind::Building(kind) = obj.kind else {
        return false;
    };
    if !reachable(world, actor, pos) {
        return false;
    }
    let tool = selected_item(world, actor).filter(|kind| kind.tool_class() == Some(ToolClass::Hammer));

    // Непрерывность зажатия: накопленное живёт, пока удары идут подряд.
    // Усталость списывается один раз за серию удержания ЛКМ.
    let key = crate::simulation::world::PackedTilePos::from_tile(pos);
    let (progress, new_hold) = match world.building_breaks.get_mut(&key) {
        Some(break_state) if tick - break_state.last_tick <= BUILDING_BREAK_RESET_TICKS => {
            (
                break_state.progress as u64 + (tick - break_state.last_tick),
                false,
            )
        }
        _ => (0, true),
    };
    if new_hold {
        add_work_fatigue(world, actor, tool_load(WORK_LOAD_VERY_HEAVY, tool));
    }
    if progress < BUILDING_BREAK_TICKS {
        world.building_breaks.insert(
            key,
            crate::simulation::world::BuildingBreak {
                progress: progress.min(u16::MAX as u64) as u16,
                last_tick: tick,
            },
        );
        return false;
    }
    world.building_breaks.remove(&key);

    // Дроп: цена постройки (если задана) и содержимое контейнера.
    // Стеки снимаются до удаления объекта: контейнер исчезает вместе с ним.
    let center = WorldPos::of_tile_center(pos);
    let contents: Vec<ItemStack> = world
        .container_at(pos)
        .map(|c| c.slots.iter().flatten().copied().collect())
        .unwrap_or_default();
    if let Some(cost) = crate::simulation::objects::build_cost(kind) {
        for &(item, count) in cost {
            world
                .item_entities
                .drop_stack(world.seed, center, ItemStack::new(item, count), tick);
        }
    }

    for stack in contents {
        world.item_entities.drop_stack(world.seed, center, stack, tick);
    }
    world.set_object_with_container(pos, None);
    // Постройка могла быть центром/складом поселения.
    if kind == BuildingKind::Campfire
        && let Some(settlement) = world.settlements.at_center(pos)
    {
        let id = settlement.id;
        world.settlements.remove(id);
    }
    if kind == BuildingKind::Storage {
        for settlement in world.settlements.iter_mut() {
            if settlement.storage == Some(pos) {
                settlement.storage = None;
            }
        }
    }
    true
}

/// Вход в шалаш и/или сон Проверяет, что на тайле шалаш,
/// существо разумно и тайл в радиусе взаимодействия; занимает место жителя,
/// если оно свободно. Уже лежащий в шалаше может сразу начать спать.
fn enter_hut_with_state(
    world: &mut World,
    actor: u64,
    pos: TilePos,
    stay_ticks: u64,
    sleeping: bool,
) -> bool {
    let Some(entity) = world.entities.get(actor) else {
        return false;
    };
    if !entity.kind.is_sentient() {
        return false;
    }
    if entity.is_inside_hut(world) {
        if !sleeping || entity.pos.tile() != pos {
            return false;
        }
        let Some(entity) = world.entities.get_mut(actor) else {
            return false;
        };
        entity.sleeping = true;
        entity.sleep_ticks = 0;
        entity.state_ticks = 0;
        entity.state_duration = stay_ticks.max(1);
        return true;
    }
    if !world
        .object_at(pos)
        .is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Hut))
    {
        return false;
    }
    if !reachable(world, actor, pos) {
        return false;
    }
    if !world.hut_is_resident(pos, actor) && !world.claim_hut(pos, actor) {
        return false;
    }

    let center = WorldPos::of_tile_center(pos);
    let Some(entity) = world.entities.get_mut(actor) else {
        return false;
    };
    if let Some(facing) = crate::simulation::entities::screen_facing(center.x - entity.pos.x, center.y - entity.pos.y) {
        entity.facing = facing;
    }
    entity.state = EntityState::Lying;
    entity.state_ticks = 0;
    entity.state_duration = stay_ticks.max(1);
    entity.pos = center;
    entity.prev_pos = center;
    entity.target = center;
    entity.stuck_ticks = 0;
    entity.sleeping = sleeping;
    entity.sleep_ticks = 0;
    if let Some(mind) = entity.mind.as_mut() {
        mind.known_hut = Some(crate::simulation::world::PackedTilePos::from_tile(pos));
    }
    world.entities.refresh_render_index(actor);
    true
}

/// Вход в шалаш без сна: существо скрывается внутри. `stay_ticks` — срок
/// лежания для FSM. `false` — вход невозможен.
pub fn enter_hut(world: &mut World, actor: u64, pos: TilePos, stay_ticks: u64) -> bool {
    enter_hut_with_state(world, actor, pos, stay_ticks, false)
}

/// Сон в шалаше для существа под управлением игрока: доступен только при
/// усталости выше `SLEEP_MIN_FATIGUE`.
pub fn sleep_in_hut(world: &mut World, actor: u64, pos: TilePos, stay_ticks: u64) -> bool {
    if !world
        .entities
        .get(actor)
        .is_some_and(|entity| entity.fatigue.can_sleep())
    {
        return false;
    }
    enter_hut_with_state(world, actor, pos, stay_ticks, true)
}

/// Порог усталости не проверяется, человек ложится по расписанию до утра.
pub(crate) fn ai_sleep_in_hut(
    world: &mut World,
    actor: u64,
    pos: TilePos,
    stay_ticks: u64,
) -> bool {
    enter_hut_with_state(world, actor, pos, stay_ticks, true)
}

/// Выход из шалаша. Заявка на дом сохраняется: жилец может находиться
/// снаружи и вернуться к своему шалашу позже.
pub fn exit_hut(world: &mut World, actor: u64) -> bool {
    let Some(entity) = world.entities.get(actor) else {
        return false;
    };
    if !entity.is_inside_hut(world) {
        return false;
    }
    {
        let Some(entity) = world.entities.get_mut(actor) else {
            return false;
        };
        entity.wake();
        entity.state = EntityState::Standing;
        entity.state_ticks = 0;
        entity.state_duration = crate::simulation::time::TICKS_PER_SEC as u64;
        entity.target = entity.pos;
        entity.stuck_ticks = 0;
    }
    true
}

pub fn use_hut(world: &mut World, actor: u64, pos: TilePos, stay_ticks: u64) -> bool {
    let inside_this = world
        .entities
        .get(actor)
        .is_some_and(|entity| entity.is_inside_hut(world) && entity.pos.tile() == pos);
    if inside_this {
        exit_hut(world, actor)
    } else {
        enter_hut(world, actor, pos, stay_ticks)
    }
}
