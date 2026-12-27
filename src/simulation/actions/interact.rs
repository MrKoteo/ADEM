//! Добыча, сбор, пахота, посев и выпас.

use super::*;
use crate::simulation::tile::ResourceKind;

/// Взаимодействие с тайлом (добыча). `false` — действие невозможно:
/// тайл вне мира, дальше радиуса, объект руками не добывается или
/// в инвентаре нет места.
///
/// Порядок: дерево валится топором за несколько ударов; куст и валун
/// добываются сразу; культура на пашне убирается (мотыгой или лопатой —
/// удаляется вместе с посевом, иначе собирается урожай); мотыга в руке
/// пашет траву/землю в пашню; пустой травяной тайл даёт пучок травы
/// пустой рукой или ножом.
/// `tick` нужен повторяемым правилам: сбор травы лишь с вероятностью
/// превращает тайл в землю, и бросок должен меняться от попытки к попытке.
pub fn interact(world: &mut World, actor: u64, pos: TilePos, tick: u64) -> bool {
    if !reachable(world, actor, pos) {
        return false;
    }
    if let Some(obj) = world.object_at(pos).copied() {
        // Деревья валятся топором по ударам, остальные объекты (куст,
        // валун) добываются сразу за одно действие.
        if matches!(obj.kind, ObjectKind::Tree | ObjectKind::AppleTree) {
            return chop_tree(world, actor, pos, obj, tick);
        }
        return harvest_object(world, actor, pos, obj);
    }
    if world.crop_at(pos).is_some() {
        let tool = selected_item(world, actor).filter(|kind| {
            matches!(kind.tool_class(), Some(ToolClass::Hoe | ToolClass::Shovel))
        });
        if let Some(tool) = tool {
            world.set_crop(pos, None);
            add_work_fatigue(world, actor, tool_load(WORK_LOAD_LIGHT, Some(tool)));
            return true;
        }
        return harvest_crop_at(world, actor, pos, tick);
    }
    if let Some(tool) = selected_item(world, actor)
        .filter(|kind| kind.tool_class() == Some(ToolClass::Shovel))
        && let Some((resource, item)) = soft_tile_resource(world.terrain_kind(pos))
    {
        return dig_soft_tile(world, actor, pos, resource, item, tool);
    }
    if selected_item(world, actor).is_some_and(|kind| kind.tool_class() == Some(ToolClass::Hoe)) {
        return plow(world, actor, pos);
    }
    gather_grass(world, actor, pos, tick)
}

/// Ресурс и предмет, которые даёт тайл глины или песка.
fn soft_tile_resource(terrain: TileType) -> Option<(ResourceKind, ItemKind)> {
    match terrain {
        TileType::Clay => Some((ResourceKind::Clay, ItemKind::ClayClod)),
        TileType::Sand => Some((ResourceKind::Sand, ItemKind::DustSand)),
        _ => None,
    }
}

/// Добыча глины или песка лопатой: один предмет за удар. Запас ресурса
/// создаётся при первой добыче; когда он исчерпан, тайл становится землёй.
fn dig_soft_tile(
    world: &mut World,
    actor: u64,
    pos: TilePos,
    resource: ResourceKind,
    item: ItemKind,
    tool: ItemKind,
) -> bool {
    if !mind(world, actor).is_some_and(|m| m.inventory.can_fit(item, 1)) {
        return false;
    }
    let amount = match world.resource_amount(pos, resource) {
        0 => {
            world.set_resource(pos, resource, SOFT_TILE_RESOURCE_AMOUNT);
            SOFT_TILE_RESOURCE_AMOUNT
        }
        amount => amount,
    };
    if let Some(m) = mind_mut(world, actor) {
        let left = m.inventory.add(item, 1);
        debug_assert_eq!(left, 0, "проверка места должна гарантировать предмет");
    }
    if amount <= 1 {
        world.set_resource(pos, resource, 0);
        world.set_terrain(pos, TileType::Dirt);
    } else {
        world.set_resource(pos, resource, amount - 1);
    }
    add_work_fatigue(world, actor, tool_load(WORK_LOAD_LIGHT, Some(tool)));
    true
}

/// Уборка зрелой культуры с учётом тика: случайное кол-во семян и плодов в инвентарь,
/// пашня остаётся. `false` — культуры нет, она ещё растёт или в инвентаре нет места.
pub(crate) fn harvest_crop_at(
    world: &mut World,
    actor: u64,
    pos: TilePos,
    tick: u64,
) -> bool {
    let Some(crop) = world.crop_at(pos).copied() else {
        return false;
    };
    if !crop.is_mature() {
        return false;
    }
    let mut rng = harvest_rng(world.seed, actor, pos, tick);
    let yields = crop.kind.harvest_yield(&mut rng);
    // Место проверяется до уборки: урожай не исчезает «в никуда».
    // Проба на копии инвентаря учитывает и общий остаток слотов.
    let fits = mind(world, actor).is_some_and(|m| {
        let mut probe = m.inventory;
        yields
            .iter()
            .all(|stack| stack.count == 0 || probe.add_stack(*stack) == 0)
    });
    if !fits {
        return false;
    }
    if let Some(m) = mind_mut(world, actor) {
        for stack in yields {
            if stack.count > 0 {
                let left = m.inventory.add_stack(stack);
                debug_assert_eq!(left, 0, "проверка места должна гарантировать стаки");
            }
        }
    }
    world.set_crop(pos, None);
    add_work_fatigue(world, actor, WORK_LOAD_LIGHT);
    true
}

/// Посев культуры в пашню предметом из выбранного слота хотбара
/// (семена с тегом культуры, корнеплоды, вишня). Списывает один предмет,
/// кладёт всходы. Задачу роста ставит команда `PlayerSow` — ей доступен
/// планировщик.
pub fn sow(world: &mut World, actor: u64, pos: TilePos) -> bool {
    let Some(seed) = selected_stack(world, actor) else {
        return false;
    };
    let Some(crop_kind) = CropKind::from_seed_item(seed.kind, seed.tag) else {
        return false;
    };
    if !reachable(world, actor, pos) {
        return false;
    }
    // Пашня без объекта, культуры и лежащих предметов.
    if world.terrain_kind(pos) != TileType::Farmland
        || world.object_at(pos).is_some()
        || world.crop_at(pos).is_some()
        || world.item_at(pos).is_some()
    {
        return false;
    }
    let Some(m) = mind_mut(world, actor) else {
        return false;
    };
    let slot = m.selected_slot.min(MISC_SLOTS - 1);
    let Some(stack) = m.inventory.items[slot] else {
        return false;
    };
    if stack.count == 1 {
        m.inventory.items[slot] = None;
    } else {
        m.inventory.items[slot] = Some(ItemStack { count: stack.count - 1, ..stack });
    }
    world.set_crop(pos, Some(Crop::planted(crop_kind)));
    add_work_fatigue(world, actor, WORK_LOAD_LIGHT);
    true
}

/// Пахота мотыгой (ЛКМ): трава, лесная трава и мох сначала превращаются в
/// землю, а земля — в пашню. Тайл с объектом или культурой сюда не попадает
/// (перехвачен `interact`). Вскапывание земли в пашню с редким шансом
/// выкапывает странный клубень. `false` — тайл не пахотный.
fn plow(world: &mut World, actor: u64, pos: TilePos) -> bool {
    let Some(tool) = selected_item(world, actor)
        .filter(|kind| kind.tool_class() == Some(ToolClass::Hoe))
    else {
        return false;
    };
    let plowed = match world.terrain_kind(pos) {
        TileType::Grass | TileType::ForestGrass | TileType::Moss => {
            world.set_terrain(pos, TileType::Dirt);
            true
        }
        TileType::Dirt => {
            world.set_terrain(pos, TileType::Farmland);
            if dig_roll(world.seed, pos) < STRANGE_TUBER_CHANCE
                && let Some(m) = mind_mut(world, actor)
                && m.inventory.can_fit(ItemKind::StrangeTuber, 1)
            {
                m.inventory.add(ItemKind::StrangeTuber, 1);
            }
            true
        }
        _ => false,
    };
    if plowed {
        add_work_fatigue(world, actor, tool_load(WORK_LOAD_HEAVY, Some(tool)));
    }
    plowed
}

/// Обратная пахота мотыгой (ПКМ): пустая пашня превращается обратно в землю.
/// Посев, объект или лежащий предмет не трогаются. `false` — не мотыга,
/// далеко, не пашня или тайл занят.
pub fn unplow(world: &mut World, actor: u64, pos: TilePos) -> bool {
    if !reachable(world, actor, pos) {
        return false;
    }
    let Some(tool) = selected_item(world, actor).filter(|kind| {
        matches!(kind.tool_class(), Some(ToolClass::Hoe | ToolClass::Shovel))
    }) else {
        return false;
    };
    if world.terrain_kind(pos) != TileType::Farmland
        || world.crop_at(pos).is_some()
        || world.object_at(pos).is_some()
    {
        return false;
    }
    world.set_terrain(pos, TileType::Dirt);
    add_work_fatigue(world, actor, tool_load(WORK_LOAD_HEAVY, Some(tool)));
    true
}

/// Сбор плодов с яблони или вишнёвого куста (ПКМ). За одно действие
/// объект отдаёт один плод, как валун — один камень. Последний плод
/// оставляет объект пустым навсегда: `charge = 0` и текстура
/// `apple_tree_empty` / `cherry_bush_empty`. `false` — не плодовый объект,
/// плодов нет, далеко или в инвентаре нет места.
pub fn harvest_fruit(world: &mut World, actor: u64, pos: TilePos) -> bool {
    if !reachable(world, actor, pos) {
        return false;
    }
    let Some(obj) = world.object_at(pos).copied() else {
        return false;
    };
    let Some((fruit, amount)) = obj.fruit_yield() else {
        return false;
    };
    let fits = mind(world, actor).is_some_and(|m| m.inventory.can_fit(fruit, 1));
    if !fits {
        return false;
    }
    if let Some(m) = mind_mut(world, actor) {
        m.inventory.add(fruit, 1);
    }

    // Плодов на объекте на единицу меньше; пустой остаётся объектом.
    let mut object = obj;
    object.charge = amount - 1;
    world.set_object(pos, Some(object));
    add_work_fatigue(world, actor, WORK_LOAD_VERY_LIGHT);
    true
}

/// Удар по дереву топором или пилой. Прогресс копится в `World::tree_chops`:
/// `TREE_CHOP_HITS` ударов с паузой не больше `TREE_CHOP_RESET_TICKS` валят дерево.
///
/// `false` — рубка невозможна в данный момент.
fn chop_tree(world: &mut World, actor: u64, pos: TilePos, obj: WorldObject, tick: u64) -> bool {
    let Some(tool) = selected_item(world, actor).filter(|kind| {
        matches!(kind.tool_class(), Some(ToolClass::Axe | ToolClass::Saw))
    }) else {
        return false;
    };
    let Some(m) = mind_mut(world, actor) else {
        return false;
    };
    if tick < m.attack_ready_tick {
        return false;
    }
    m.attack_ready_tick = tick + TREE_CHOP_COOLDOWN_TICKS;
    add_work_fatigue(world, actor, tool_load(WORK_LOAD_HEAVY, Some(tool)));

    // Счёт непрерывен, пока удары идут с паузой не больше лимита.
    let key = crate::simulation::world::PackedTilePos::from_tile(pos);
    let hits = match world.tree_chops.get(&key) {
        Some(chop) if tick - chop.last_tick <= TREE_CHOP_RESET_TICKS => chop.hits + 1,
        _ => 1,
    };
    if hits < TREE_CHOP_HITS {
        world.tree_chops.insert(
            key,
            crate::simulation::world::TreeChop {
                hits,
                last_tick: tick,
            },
        );
        return false;
    }
    world.tree_chops.remove(&key);

    // Дерево падает: брёвна (и оставшиеся плоды яблони) летят на землю.
    let center = WorldPos::of_tile_center(pos);
    let logs = if obj.kind == ObjectKind::AppleTree {
        APPLE_TREE_LOG_YIELD
    } else {
        TREE_LOG_YIELD
    };
    world.item_entities.drop_stack(
        world.seed,
        center,
        ItemStack {
            kind: ItemKind::TreeLog,
            tag: None,
            count: logs,
        },
        tick,
    );
    if obj.kind == ObjectKind::AppleTree && obj.charge > 0 {
        world.item_entities.drop_stack(
            world.seed,
            center,
            ItemStack {
                kind: ItemKind::Apple,
                tag: None,
                count: obj.charge as u32,
            },
            tick,
        );
    }
    world.set_object(pos, None);
    true
}

/// Добыча объекта над тайлом (куст, валун). Отдельная функция, чтобы
/// `interact` оставался коротким и не смешивал правила объектов и травы.
fn harvest_object(world: &mut World, actor: u64, pos: TilePos, obj: WorldObject) -> bool {
    let Some((resource, amount)) = obj.harvest_yield() else {
        return false;
    };
    let selected = selected_item(world, actor);

    if obj.kind == ObjectKind::Rock {
        let ok = matches!(
            selected,
            Some(ItemKind::Stick) | Some(ItemKind::Rock)
        ) || selected
            .and_then(|kind| kind.tool_class())
            .is_some_and(|class| class == ToolClass::Pickaxe);
        if !ok {
            return false;
        }
    }
    let Some(item) = ItemKind::from_resource(resource) else {
        return false;
    };
    // Вишнёвый куст при добыче теряет половину плодов: подобранное уходит
    // в инвентарь вместе с палками (остальное пропадает).
    let half_fruit = (obj.kind == ObjectKind::CherryBush)
        .then_some(u32::from(obj.charge / 2))
        .filter(|count| *count > 0);
    let fits = mind(world, actor).is_some_and(|m| {
        m.inventory.can_fit(item, u32::from(amount))
            && half_fruit
                .is_none_or(|count| m.inventory.can_fit(ItemKind::Cherry, count))
    });
    if !fits {
        return false;
    }
    if let Some(m) = mind_mut(world, actor) {
        m.inventory.add(item, u32::from(amount));
        if let Some(count) = half_fruit {
            m.inventory.add(ItemKind::Cherry, count);
        }
    }

    // Применяем добычу к объекту: куст ломается, у валуна падает запас.
    match obj.kind {
        ObjectKind::Bush | ObjectKind::CherryBush => world.set_object(pos, None),
        ObjectKind::Rock => {
            let mut rock = obj;
            rock.charge = rock.charge.saturating_sub(amount);
            world.set_object(pos, (rock.charge > 0).then_some(rock));
        }
        // Остальные объекты руками не добываются (harvest_yield = None).
        _ => return false,
    }
    let load = if obj.kind == ObjectKind::Rock {
        let tool = selected.filter(|kind| kind.tool_class() == Some(ToolClass::Pickaxe));
        tool_load(WORK_LOAD_HEAVY, tool)
    } else {
        tool_load(WORK_LOAD_LIGHT, selected)
    };
    add_work_fatigue(world, actor, load);
    true
}

/// Сбор травы пустой рукой или ножом: тайл даёт один пучок, а в землю
/// превращается лишь с вероятностью `GRASS_TO_DIRT_CHANCE` (10%). Поэтому
/// один тайл травы в среднем приносит ~10 пучков. Другие предметы в руке
/// траву не берут.
fn gather_grass(world: &mut World, actor: u64, pos: TilePos, tick: u64) -> bool {
    if !matches!(
        world.terrain_kind(pos),
        TileType::Grass | TileType::ForestGrass
    ) {
        return false;
    }
    let amount = GRASS_YIELD_PER_TILE;
    let selected = selected_item(world, actor);
    // Пучок травы в руке не мешает: первый же собранный пучок автоматически
    // попадает в выбранный слот.
    {
        let Some(m) = mind_mut(world, actor) else {
            return false;
        };
        let allowed = matches!(
            selected,
            None | Some(ItemKind::KnifePrimal) | Some(ItemKind::GrassBunch)
        );
        if !allowed || !m.inventory.can_fit(ItemKind::GrassBunch, amount) {
            return false;
        }
        m.inventory.add(ItemKind::GrassBunch, amount);
    }
    let seed = world.seed;
    // Бросок от (seed, тайл, тик): повторный сбор на том же тике не
    // «застревает» на одном результате, а сохранение/загрузка его не меняет.
    if action_roll(seed, pos, tick, GRASS_GATHER_ROLL_SALT) < GRASS_TO_DIRT_CHANCE {
        world.set_terrain(pos, TileType::Dirt);
    }
    add_work_fatigue(world, actor, tool_load(WORK_LOAD_VERY_LIGHT, selected));
    true
}

/// Выпас захваченного кролика (ЛКМ по траве): восстанавливает сытость,
/// рельеф не меняется — как у автономного выпаса.
/// `false` — не кролик, далеко, не трава или кулдаун ещё не вышел.
pub fn graze(world: &mut World, actor: u64, pos: TilePos, tick: u64) -> bool {
    let Some(entity) = world.entities.get(actor) else {
        return false;
    };
    if entity.kind != EntityKind::Rabbit || tick < entity.next_graze_tick {
        return false;
    }
    if !reachable(world, actor, pos) || !matches!( world.terrain_kind(pos), TileType::Grass | TileType::ForestGrass ) {
        return false;
    }
    let Some(entity) = world.entities.get_mut(actor) else {
        return false;
    };
    entity.hunger.eat(RABBIT_GRAZE_AMOUNT);
    entity.next_graze_tick = tick + RABBIT_GRAZE_COOLDOWN_TICKS;
    true
}
