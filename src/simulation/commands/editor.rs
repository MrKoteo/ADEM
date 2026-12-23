//! Команды редактора и творца: рельеф, объекты, существа, роли, изучение.

use super::*;
use super::helpers::*;

pub(super) fn apply(
    world: &mut World,
    command: Command,
    dirty: &mut DirtyTiles,
    sched: &mut Scheduler,
    tick: u64,
) -> bool {
    match command {
        Command::SetTerrain { pos, kind } => {
            if in_bounds(world, pos) {
                world.set_terrain(pos, kind);
                // Рельеф перестал быть пашней (или тайл перекрашен) —
                // культура на нём не выживает; её цепочка роста
                // погаснет сама, не найдя культуры.
                if kind != TileType::Farmland && world.crop_at(pos).is_some() {
                    world.set_crop(pos, None);
                    dirty.decor(pos);
                }
                dirty.terrain(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
                // Новая пашня редактором — месячная проверка пустоты.
                schedule_farmland_revert(world, sched, tick, pos);
            }
            true
        },
        Command::AddHeight { pos, delta } => {
            if in_bounds(world, pos) {
                let current = i32::from(world.height(pos).unwrap_or(SEA_LEVEL));
                let next = current
                    .saturating_add(delta)
                    .clamp(0, i32::from(HEIGHT_MAX)) as u8;
                if world.set_height(pos, next) {
                    dirty.terrain(pos);
                }
            }
            true
        },
        Command::SmoothHeight { pos } => {
            if in_bounds(world, pos) {
                let mut sum = 0_i32;
                let mut count = 0_i32;
                for (dx, dy) in [
                    (0, -1), (1, 0),
                    (0, 1), (-1, 0),
                    (1, 1), (-1, -1),
                    (1, -1), (-1, 1),
                ] {
                    if let Some(height) = world.height(TilePos { x: pos.x + dx, y: pos.y + dy }) {
                        sum += i32::from(height);
                        count += 1;
                    }
                }
                if count > 0 {
                    let next = ((sum + count / 2) / count)
                        .clamp(0, i32::from(HEIGHT_MAX)) as u8;
                    if world.set_height(pos, next) {
                        dirty.terrain(pos);
                    }
                }
            }
            true
        },
        Command::SetObject { pos, object } => {
            if in_bounds(world, pos) {
                // Объект занимает тайл целиком: культура под ним
                // погибает; контейнер станции появляется/удаляется
                // вместе с объектом.
                if object.is_some() && world.crop_at(pos).is_some() {
                    world.set_crop(pos, None);
                }
                // Прогресс ломания привязан к постройке на тайле:
                // новая/убранная постройка начинается с нуля.
                let key = crate::simulation::PackedTilePos::from_tile(pos);
                world.building_breaks.remove(&key);
                // То же для рубки: счёт ударов принадлежит дереву.
                world.tree_chops.remove(&key);
                world.set_object_with_container(pos, object);
                dirty.decor(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
                // Объект убран, а пашня осталась — пустая пашня
                // возвращается в землю (с объектом не считается пустой).
                schedule_farmland_revert(world, sched, tick, pos);
            }
            true
        },
        Command::SpawnEntity { kind, pos } => {
            if in_bounds(world, pos) {
                // Существо рисуется отдельным динамическим спрайтом,
                // поэтому terrain-блок не помечается грязным.
                world
                    .entities
                    .spawn(kind, WorldPos::of_tile_center(pos));
            }
            true
        },
        Command::RemoveEntity { id } => {
            // Спрайт удалённого существа рендер убирает сам: он
            // сверяет список живых существ с картой спрайтов.
            world.entities.remove(id);
            world.settlements.remove_member_everywhere(id);
            world.release_hut_claims(id);
            true
        },
        Command::MoveEntity { id, pos } => {
            // Перетаскивание в редакторе.
            world.entities.move_to(id, pos);
            true
        },
        Command::SetRole { id, role } => {
            if let Some(m) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.social_role = role;
                // Смена роли — повод пересмотреть цель на ближайшем «обдумывании».
                m.next_think_tick = m.next_think_tick.min(tick);
            }
            true
        },
        Command::Study { id, knowledge } => {
            world.start_study(id, knowledge, tick);
            true
        },
            _ => false,
    }
}
