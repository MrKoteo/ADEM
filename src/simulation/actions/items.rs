//! Предметы в руках и на земле: выкладывание, подбор и метание.

use super::*;

/// Выкладывает весь стек из выбранного слота на тайл. `false` — тайл вне
/// мира, далеко или занят; стек остаётся в инвентаре.
pub fn drop_item(world: &mut World, actor: u64, pos: TilePos) -> bool {
    if !in_bounds(world, pos) {
        // вне мира — пропускаем.
        return false;
    }
    if !reachable(world, actor, pos) {
        // Выкладывать можно только в радиусе взаимодействия (как для
        // добычи): «телепорт» предметов на дальние тайлы невозможен.
        return false;
    }
    let stack = mind_mut(world, actor)
        .and_then(|m| {
            let slot = m.selected_slot.min(MISC_SLOTS - 1);
            let stack = m.inventory.items[slot];
            if stack.is_some() {
                m.inventory.items[slot] = None;
            }
            stack
        });
    let Some(stack) = stack else {
        return false;
    };
    if crate::simulation::commands::try_place_item(world, pos, stack) {
        true
    } else {
        // Не поместилось: возвращаем стек в инвентарь.
        if let Some(m) = mind_mut(world, actor) {
            let slot = m.selected_slot.min(MISC_SLOTS - 1);
            m.inventory.items[slot] = Some(stack);
        }
        false
    }
}

/// Подбирает лежащую стопку предметов с тайла в инвентарь. `false` —
/// далеко, не влезает или подбирать нечего.
pub fn pickup_item(world: &mut World, actor: u64, pos: TilePos) -> bool {
    if !in_bounds(world, pos) {
        return false;
    }
    let Some(stack) = world.item_at(pos).copied() else {
        return false;
    };
    if !reachable(world, actor, pos) {
        // Подобрать можно только в радиусе взаимодействия, как и всё
        // остальное: «телепорт» стека с дальнего края экрана запрещён.
        return false;
    }
    let fits = mind(world, actor)
        .is_some_and(|m| m.inventory.can_fit_stack(stack));
    if !fits {
        return false;
    }
    if let Some(m) = mind_mut(world, actor) {
        let left = m.inventory.add_stack(stack);
        debug_assert_eq!(left, 0, "проверка места должна гарантировать стак");
    }
    world.set_item(pos, None);
    true
}

/// Бросает один предмет из выбранного слота к точке под курсором (бинд
/// «Бросить предмет»). Предмет «пролетает» до `THROW_DISTANCE_TILES`.
pub fn throw_selected(world: &mut World, actor: u64, target: WorldPos, tick: u64) {
    let Some(origin) = pos_of(world, actor) else {
        return;
    };
    let stack = mind_mut(world, actor)
        .and_then(|m| {
            let slot = m.selected_slot.min(MISC_SLOTS - 1);
            let stack = m.inventory.items[slot];
            // Бросается один предмет; слот опустевает полностью.
            if let Some(s) = stack {
                m.inventory.items[slot] =
                    (s.count > 1).then_some(ItemStack { count: s.count - 1, ..s });
            }
            stack
        });
    let Some(stack) = stack else {
        return;
    };
    throw_items(world, origin, ItemStack { count: 1, ..stack }, target, tick);
}

/// Бросает весь стек из слота misc к точке под курсором (перетаскивание за
/// пределы окна GUI). Стек списывается из слота.
pub fn throw_stack(world: &mut World, actor: u64, slot: u8, target: WorldPos, tick: u64) {
    let Some(origin) = pos_of(world, actor) else {
        return;
    };
    let slot = usize::from(slot);
    if slot >= MISC_SLOTS {
        return;
    }
    let stack = mind_mut(world, actor).and_then(|m| {
        let stack = m.inventory.items[slot];
        m.inventory.items[slot] = None;
        stack
    });
    let Some(stack) = stack else {
        return;
    };
    throw_items(world, origin, stack, target, tick);
}

/// Бросок стека предметов к точке под курсором: предмет «пролетает» до
/// `THROW_DISTANCE_TILES` (или до цели, если она ближе) и остаётся лежать
/// дроп-сущностью в свободной точке тайла с задержкой автоподбора.
/// Точка приземления зажимается в мир.
pub fn throw_items(world: &mut World, from: WorldPos, stack: ItemStack, target: WorldPos, tick: u64) {
    let (dx, dy) = (target.x - from.x, target.y - from.y);
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < f32::EPSILON {
        // Цель под ногами: направление неизвестно — бросок не имеет смысла.
        return;
    }
    let fly = dist.min(crate::simulation::item_entity::THROW_DISTANCE_TILES);
    let side = world.size.tiles() as f32;
    let landing = WorldPos {
        x: (from.x + dx / dist * fly).clamp(0.0, side),
        y: (from.y + dy / dist * fly).clamp(0.0, side),
    };
    world.item_entities.throw(from, stack, tick, landing);
}
