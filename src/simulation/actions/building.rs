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

    let paid = mind_mut(world, actor).is_some_and(|m| m.inventory.take_cost(cost));
    if !paid {
        return false;
    }
    if world.crop_at(pos).is_some() {
        world.set_crop(pos, None);
    }
    world.set_object_with_container(pos, Some(WorldObject::building(kind)));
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

    // Непрерывность зажатия: накопленное живёт, пока удары идут подряд.
    let key = crate::simulation::world::PackedTilePos::from_tile(pos);
    let progress = match world.building_breaks.get_mut(&key) {
        Some(break_state) if tick - break_state.last_tick <= BUILDING_BREAK_RESET_TICKS => {
            break_state.progress as u64 + (tick - break_state.last_tick)
        }
        _ => 0,
    };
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

/// Вход в шалаш. Проверяет, что на тайле шалаш, существо
/// разумно и тайл в радиусе взаимодействия; занимает место жителя, если
/// оно свободно. Позиция прижимается к центру тайла, состояние — `Lying`:
/// рендер такие существа скрывает (`SimEntity::is_inside_hut`), поэтому
/// человек визуально «пропадает» внутри. `stay_ticks` — срок лежания для
/// FSM (у контроллера оно не тикает, у ИИ — до утра). `false` — вход
/// невозможен (не шалаш, далеко, мест нет или уже внутри).
pub fn enter_hut(world: &mut World, actor: u64, pos: TilePos, stay_ticks: u64) -> bool {
    let Some(entity) = world.entities.get(actor) else {
        return false;
    };
    if !entity.kind.is_sentient() || entity.is_inside_hut(world) {
        return false;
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
    if let Some(mind) = entity.mind.as_mut() {
        mind.known_hut = Some(crate::simulation::world::PackedTilePos::from_tile(pos));
    }
    world.entities.refresh_render_index(actor);
    true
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
