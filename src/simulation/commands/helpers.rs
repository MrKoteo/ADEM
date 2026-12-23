//! Общие проверки и прицеливание для применения команд.

use super::*;

/// Ум актора (мутабельно); `None` — захвата нет или существо неразумное.
pub(super) fn mind_of(world: &mut World, actor: u64) -> Option<&mut HumanMind> {
    world.entities.get_mut(actor)?.mind.as_deref_mut()
}

/// Лежит ли тайл внутри мира.
pub(super) fn in_bounds(world: &World, pos: TilePos) -> bool {
    world.contains_tile(pos)
}

/// Прицел дальше максимальной дальности — точка падения ужимается к ней
/// по тому же направлению: снаряд всегда летит «в сторону курсора».
pub(super) fn clamp_target(origin: WorldPos, target: WorldPos, max_range: f32) -> WorldPos {
    let distance = origin.dist(target);
    if distance <= max_range || distance <= f32::EPSILON {
        return target;
    }
    let k = max_range / distance;
    WorldPos {
        x: origin.x + (target.x - origin.x) * k,
        y: origin.y + (target.y - origin.y) * k,
    }
}

/// Ставит месячную задачу возврата пустой пашни в землю: пашня без
/// культуры и без объекта считается неиспользуемой. Повторная постановка
/// безопасна: задача идемпотентна (гаснет, если состояние не то).
pub(super) fn schedule_farmland_revert(world: &World, sched: &mut Scheduler, tick: u64, pos: TilePos) {
    if world.terrain_kind(pos) != TileType::Farmland
        || world.crop_at(pos).is_some() || world.object_at(pos).is_some()
    {
        return;
    }
    let (chunk, local) = split_tile(pos);
    sched.schedule_at(
        tick + crate::simulation::time::TICKS_PER_MONTH,
        TaskKind::FarmlandRevert { chunk, local_index: local },
    );
}

/// Можно ли занять тайл постройкой: тайл внутри мира, рельеф не водный,
/// на тайле нет объекта и лежащих предметов. Общая проверка команды
/// строительства и голограммы в рендере.
pub fn buildable_at(world: &World, pos: TilePos) -> bool {
    if !in_bounds(world, pos) {
        return false;
    }
    if world.terrain_kind(pos).is_water() {
        return false;
    }
    world.object_at(pos).is_none()  &&  world.item_at(pos).is_none()  &&  world.crop_at(pos).is_none()
}
