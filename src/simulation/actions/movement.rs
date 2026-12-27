//! Движение, голод и еда существа.

use super::*;

/// Проходим ли шаг из `from` в `to` для движения. Правило рельефа —
/// в `movement::can_enter` (вода проходима вплавь, лёд — нет; с
/// непроходимого тайла можно выбраться). Перепад высот — в
/// `movement::blocks_climb`: подъём круче 16 уровней блокирует шаг,
/// спуск разрешён. В пределах одного тайла высота не меняется.
fn passable(world: &World, from: WorldPos, to: WorldPos) -> bool {
    let from_tile = tile_of(from);
    let to_tile = tile_of(to);
    if !super::super::movement::can_enter(
        terrain_at_tile(world, from_tile),
        terrain_at_tile(world, to_tile),
    ) {
        return false;
    }
    if from_tile == to_tile {
        return true;
    }
    !super::super::movement::blocks_climb(world.height(from_tile), world.height(to_tile))
}

/// Шаг движения существа за один тик по направлению ввода контроллера.
/// Направление `dir` — экранные оси (X вправо, Y вверх); нормализуется,
/// чтобы диагональ не была быстрее. Работает и для неразумных (захваченный
/// волк идёт на своей скорости вида).
///
/// По осям движение проверяется отдельно: упираясь в непроходимый тайл
/// (лёд) по одной оси, существо скользит вдоль него по другой. Скорость —
/// по общим правилам мира (`simulation/movement.rs`).
///
/// Контроллер ведёт и внешний вид существа: взгляд по горизонтальной оси
/// ввода и состояния Walking/Standing (FSM захваченного не тикает — см.
/// `EntityStore::update`), чтобы спрайт зеркалился и анимировался.
pub fn step_direction(world: &mut World, actor: u64, dir: (f32, f32)) {
    let len = (dir.0 * dir.0 + dir.1 * dir.1).sqrt();
    let Some(entity) = world.entities.get_mut(actor) else {
        return;
    };
    if len <= f32::EPSILON {
        // Стоим на месте: сегмент интерполяции схлопывается, иначе спрайт
        // каждый тик «доезжал» бы последний сделанный шаг.
        entity.prev_pos = entity.pos;
        // Шаг был, ввод кончился — переход в стояние (анимация покоя).
        if entity.state == EntityState::Walking {
            entity.state = EntityState::Standing;
            entity.state_ticks = 0;
            entity.state_duration = crate::simulation::time::TICKS_PER_SEC as u64;
            entity.stuck_ticks = 0;
        }
        return;
    }
    // Спящее существо просыпается от попытки движения.
    if entity.sleeping {
        entity.wake();
        entity.prev_pos = entity.pos;
        return;
    }
    let pos = entity.pos;
    let base_speed = entity.walk_speed();

    // Взгляд следует за экранной горизонталью ввода: чистое W/S в экранных
    // осях — сеточная диагональ одного знака, при ней взгляд сохраняется.
    if let Some(facing) = crate::simulation::entities::screen_facing(dir.0, dir.1) {
        entity.facing = facing;
    }
    // Движение по вводу — ходьба без срока давности: пока контроллер
    // ведёт, существо идёт (FSM захваченного состояние не меняет).
    if entity.state != EntityState::Walking {
        if entity.state == EntityState::Lying {
            crate::simulation::mine::clear_mine_selection(entity);
        }
        entity.state = EntityState::Walking;
        entity.state_ticks = 0;
        entity.state_duration = u64::MAX;
    }
    // Кадры анимации ходьбы листаются общим `walk_frame` (по state_ticks).
    entity.state_ticks += 1;
    entity.stuck_ticks = 0;

    // Запоминаем позицию до шага: интерполяция рендера идёт между
    // прошлым и текущим тиком.
    entity.prev_pos = entity.pos;

    let max = world.size.tiles() as f32;
    let here = terrain_at(world, pos);
    let speed = super::super::movement::effective_walk_speed(base_speed, here);
    let dx = dir.0 / len * speed;
    let dy = dir.1 / len * speed;

    let try_x = WorldPos {
        x: (pos.x + dx).clamp(0.0, max),
        y: pos.y,
    };
    if passable(world, pos, try_x)
        && let Some(entity) = world.entities.get_mut(actor)
    {
        entity.pos = try_x;
    }
    // Шаг по Y идёт от уже сдвинутой по X позиции: иначе проход по Y
    // (в том числе нулевой) затирал бы сделанный шаг по X. Высота для
    // проверки подъёма тоже берётся от фактического тайла после X.
    let current_x = world
        .entities
        .get(actor)
        .map(|entity| entity.pos.x)
        .unwrap_or(pos.x);
    let from_y = WorldPos { x: current_x, y: pos.y };
    let try_y = WorldPos {
        x: current_x,
        y: (pos.y + dy).clamp(0.0, max),
    };
    if passable(world, from_y, try_y)
        && let Some(entity) = world.entities.get_mut(actor)
    {
        entity.pos = try_y;
    }
    world.entities.refresh_render_index(actor);
}

/// Тик потребности голода существа вне общего FSM (для проверки правил
/// голодом в тестах): списывает сытость по активности, применяет урон и
/// регенерацию. `moving` — двигалось ли существо, `false` — погибло.
#[cfg(test)]
pub fn tick_hunger(world: &mut World, actor: u64, moving: bool) -> bool {
    use crate::simulation::hunger::Activity;
    let swimming = pos_of(world, actor)
        .and_then(|pos| terrain_at(world, pos))
        .is_some_and(TileType::is_water);
    let activity = if swimming {
        Activity::Swimming
    } else if moving {
        Activity::Walking
    } else {
        Activity::Idle
    };
    let Some(entity) = world.entities.get_mut(actor) else {
        // Несуществующий актор не «умирает»: проверка существования
        // остаётся за вызывающей стороной.
        return true;
    };
    let damage = entity.tick_needs(activity);
    if damage > 0.0 {
        entity.hp -= damage;
    }
    // Сытый организм подлечивается (полное HP — скип внутри).
    let kind = entity.kind;
    entity.hunger.regen(&mut entity.hp, kind.max_hp());
    entity.hp > 0.0
}

/// Съесть одну единицу предмета из выбранного слота хотбара: восстанавливает
/// сытость на питательность (`ItemKind::food_value`). `false` — в руке не
/// еда. Есть можно и при полной сытости: излишек пропадает. Кулдаун
/// поедания проверяет вызывающая сторона (команда `PlayerEat`).
pub fn eat_selected(world: &mut World, actor: u64) -> bool {
    // Слота хотбара нет без «ума»: неразумное существо не ест из
    // инвентаря (еда для волка — будущая механика).
    let Some(m) = mind_mut(world, actor) else {
        return false;
    };
    let slot = m.selected_slot.min(MISC_SLOTS - 1);
    let Some(stack) = m.inventory.items[slot] else {
        return false;
    };
    let food = stack.kind.food_value();
    if food <= 0.0 {
        return false;
    }
    if stack.count == 1 {
        m.inventory.items[slot] = None;
    } else {
        m.inventory.items[slot] = Some(ItemStack { count: stack.count - 1, ..stack });
    }
    // Сытость — свойство существа, не ума: восстанавливаем напрямую.
    if let Some(entity) = world.entities.get_mut(actor) {
        entity.hunger.eat(food);
    }
    true
}
