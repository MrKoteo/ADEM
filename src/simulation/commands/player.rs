//! Команды захваченного существа: действия игрока.

use super::*;
use super::helpers::*;

pub(super) fn apply(
    world: &mut World,
    actor: Option<u64>,
    command: Command,
    dirty: &mut DirtyTiles,
    sched: &mut Scheduler,
    tick: u64,
) -> bool {
    // Спящее существо не действует: пока сон не прерван, команды кроме
    // пробуждения и засыпания игнорируются.
    if let Some(actor_id) = actor
        && world
            .entities
            .get(actor_id)
            .is_some_and(|entity| entity.sleeping)
        && !matches!(command, Command::PlayerWake | Command::PlayerSleepInHut { .. })
    {
        return false;
    }
    match command {
        Command::PlayerInteract { pos } => {
            let Some(actor) = actor else { return false };
            // Под прицелом существо — удар (кулдаун и дальность
            // проверяет боевая система). Мимо существа — обычная
            // добыча: оружие не мешает собирать траву и камни.
            // Исключение — лук: им нельзя ничего ломать.
            let can_harvest = actions::selected_item(world, actor) != Some(ItemKind::Bow);
            // Добыча меняет либо объект (куст, валун), либо рельеф
            // (сбор травы иногда превращает тайл в землю) — но не
            // оба сразу. Культура меняет только декор. Канал dirty
            // определяется по фактическим изменениям: сбор травы
            // с шансом оставляет тайл прежним, и пересобирать меш
            // блока в этом случае не нужно.
            let had_object = world.object_at(pos).is_some();
            let had_crop = world.crop_at(pos).is_some();
            let terrain_before = world.terrain_kind(pos);
            if !combat::try_melee_attack(world, actor, pos, tick)
                && can_harvest && actions::interact(world, actor, pos, tick)
            {
                let terrain_changed = world.terrain_kind(pos) != terrain_before;
                if had_object || had_crop {
                    dirty.decor(pos);
                } else if terrain_changed {
                    dirty.terrain(pos);
                }
                // Пахота или уборка урожая: пашня может остаться
                // пустой — ставим месячную проверку. Если тайл не
                // изменился, растительности перезапускать нечего.
                if had_object || had_crop || terrain_changed {
                    schedule_farmland_revert(world, sched, tick, pos);
                    vegetation::after_tile_changed(world, sched, tick, pos);
                }
            }
            true
        },
        Command::PlayerBite { pos } => {
            let Some(actor) = actor else { return false };
            // Укус — единственное боевое действие ЛКМ неразумного
            // существа: только бой, никаких ломаний и добычи.
            combat::wolf_bite(world, actor, pos, tick);
            true
        },
        Command::PlayerGraze { pos } => {
            let Some(actor) = actor else { return false };
            // Выпас меняет только сытость существа: рельеф, декор
            // и растительность не трогаются, dirty-канал не нужен.
            actions::graze(world, actor, pos, tick);
            true
        },
        Command::PlayerHarvestFruit { pos } => {
            let Some(actor) = actor else { return false };
            if actions::harvest_fruit(world, actor, pos) {
                dirty.decor(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
            }
            true
        },
        Command::PlayerUseHut { pos } => {
            let Some(actor) = actor else { return false };
            // Смена состояния существа: декор тайла не меняется,
            // рендер сам скроет/покажет спрайт по `is_inside_hut`.
            actions::use_hut(world, actor, pos, actions::HUT_STAY_TICKS);
            true
        },
        Command::PlayerUseMine { pos } => {
            let Some(actor) = actor else { return false };
            crate::simulation::mine::use_mine(world, actor, pos);
            true
        },
        Command::PlayerSelectMineSection { pos } => {
            let Some(actor) = actor else { return false };
            crate::simulation::mine::select_mine_section(world, actor, pos);
            true
        },
        Command::PlayerExpandMine { pos } => {
            let Some(actor) = actor else { return false };
            crate::simulation::mine::expand_mine(world, actor, pos);
            true
        },
        Command::PlayerMine => {
            let Some(actor) = actor else { return false };
            crate::simulation::mine::mine_extract(world, actor, tick);
            true
        },
        Command::PlayerProspect { pos } => {
            let Some(actor) = actor else { return false };
            crate::simulation::prospecting::prospect(world, actor, pos, tick);
            true
        },
        Command::PlayerDropItem { pos } => {
            let Some(actor) = actor else { return false };
            if actions::drop_item(world, actor, pos) {
                dirty.decor(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
            }
            true
        },
        Command::PlayerDropStack { pos, stack } => {
            if in_bounds(world, pos) {
                world.item_entities.drop_stack(
                    world.seed,
                    WorldPos::of_tile_center(pos),
                    stack,
                    tick,
                );
            }
            true
        },
        Command::PlayerThrowItem { target } => {
            let Some(actor) = actor else { return false };
            actions::throw_selected(world, actor, target, tick);
            true
        },
        Command::PlayerThrowStack { target, slot } => {
            let Some(actor) = actor else { return false };
            actions::throw_stack(world, actor, slot, target, tick);
            true
        },
        Command::PlayerThrowLooseStack { target, stack } => {
            let Some(actor) = actor else { return false };
            let Some(origin) = actions::pos_of(world, actor) else {
                return false;
            };
            actions::throw_items(world, origin, stack, target, tick);
            true
        },
        Command::PlayerPickupItem { pos } => {
            let Some(actor) = actor else { return false };
            if actions::pickup_item(world, actor, pos) {
                dirty.decor(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
            }
            true
        },
        Command::PlayerBuild { pos, kind } => {
            let Some(actor) = actor else { return false };
            if actions::build(world, actor, pos, kind) {
                dirty.decor(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
            }
            true
        },
        Command::PlayerSow { pos } => {
            let Some(actor) = actor else { return false };
            if !in_bounds(world, pos) {
                return false;
            }
            // Вид культуры берём из предмета в руке до посева:
            // после списания слот может опустеть.
            let Some(crop_kind) = actions::selected_stack(world, actor)
                .and_then(|stack| CropKind::from_seed_item(stack.kind, stack.tag))
            else {
                return false;
            };
            if actions::sow(world, actor, pos) {
                dirty.decor(pos);
                // Цепочка роста: событие следующей стадии.
                let (chunk, local_index) = split_tile(pos);
                sched.schedule_at(
                    tick + crop_kind.stage_interval_ticks(),
                    TaskKind::CropGrowth { chunk, local_index },
                );
            }
            true
        },
        Command::PlayerUnplow { pos } => {
            let Some(actor) = actor else { return false };
            if actions::unplow(world, actor, pos) {
                dirty.terrain(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
            }
            true
        },
        Command::PlayerBreakBuilding { pos } => {
            let Some(actor) = actor else { return false };
            if actions::break_building(world, actor, pos, tick) {
                dirty.decor(pos);
                vegetation::after_tile_changed(world, sched, tick, pos);
            }
            true
        },
        Command::PlayerThrowSpear { target } => {
            let Some(actor) = actor else { return false };
            let Some(origin) = actions::pos_of(world, actor) else { return false };
            let slot = mind_of(world, actor)
                .and_then(|m| {
                    let slot = m.selected_slot.min(MISC_SLOTS - 1);
                    m.inventory.items[slot].map(|stack| (slot, stack))
                });
            // Бросается копьё из руки: пустой слот или другой предмет — команда бессмысленна.
            let Some((slot, _)) = slot.filter(|(_, stack)| {
                stack.kind.tool_class() == Some(crate::simulation::ToolClass::Spear)
            }) else {
                return false;
            };
            if !in_bounds(world, target) {
                return false;
            }
            if let Some(m) = mind_of(world, actor) {
                m.inventory.items[slot] = None;
            }
            // Точка прицела за пределами дальности — цель ужимается
            // к максимальной дальности по тому же направлению.
            let target = clamp_target(
                origin,
                WorldPos::of_tile_center(target),
                combat::SPEAR_THROW_RANGE_TILES,
            );
            world.spawn_projectile(combat::ProjectileKind::ThrownSpear, origin, target, actor);
            actions::add_work_fatigue(world, actor, crate::simulation::fatigue::WORK_LOAD_NORMAL);
            true
        },
        Command::PlayerShootBow { target } => {
            let Some(actor) = actor else { return false };
            let Some(origin) = actions::pos_of(world, actor) else { return false };
            if actions::selected_item(world, actor) != Some(ItemKind::Bow) {
                return false;
            }
            if !in_bounds(world, target) {
                return false;
            }
            // Кулдаун выстрела — общий с ближним боем.
            if tick < mind_of(world, actor).map_or(u64::MAX, |m| m.attack_ready_tick) {
                return false;
            }
            // Стрелы пока не расходуются (решение автора на время
            // отладки): экономика боеприпасов появится вместе с
            // производством. `take_items(Arrow, 1)` вернётся сюда.
            if let Some(m) = mind_of(world, actor) {
                m.attack_ready_tick = tick + combat::BOW_COOLDOWN_TICKS;
            }
            let target = clamp_target(
                origin,
                WorldPos::of_tile_center(target),
                combat::BOW_RANGE_TILES,
            );
            world.spawn_projectile(combat::ProjectileKind::Arrow, origin, target, actor);
            actions::add_work_fatigue(world, actor, crate::simulation::fatigue::WORK_LOAD_NORMAL);
            true
        },
        Command::PlayerUseRod { target } => {
            let Some(actor) = actor else { return false };
            crate::simulation::fishing::use_rod(world, actor, target, tick);
            true
        },
        Command::PlayerEat => {
            let Some(actor) = actor else { return false };
            // Кулдаун поедания: ранняя команда игнорируется целиком.
            if tick < mind_of(world, actor).map_or(u64::MAX, |m| m.eat_ready_tick) {
                return false;
            }
            // Еда только из выбранного слота: пусто или не еда — нет.
            // Кулдаун тикает только от удачного поедания.
            if actions::eat_selected(world, actor)
                && let Some(m) = mind_of(world, actor)
            {
                m.eat_ready_tick = tick + crate::simulation::hunger::EAT_COOLDOWN_TICKS;
            }
            true
        },
        Command::PlayerSleepInHut { pos } => {
            let Some(actor) = actor else { return false };
            actions::sleep_in_hut(
                world,
                actor,
                pos,
                crate::simulation::fatigue::SLEEP_MAX_TICKS,
            );
            true
        },
        Command::PlayerWake => {
            let Some(actor) = actor else { return false };
            let Some(entity) = world.entities.get_mut(actor) else {
                return false;
            };
            if entity.sleeping {
                entity.wake();
                true
            } else {
                false
            }
        },
        Command::PlayerCraft { count } => {
            let Some(actor) = actor else { return false };
            if count == 0 {
                return false;
            }
            actions::add_craft_fatigue(world, actor, count);
            true
        },
        Command::PlayerManualProcessing { slot, pattern } => {
            let Some(actor) = actor else { return false };
            let slot = usize::from(slot);
            if slot >= MISC_SLOTS {
                return false;
            }
            let Some(stack) = world
                .entities
                .get(actor)
                .and_then(|entity| entity.mind.as_ref())
                .and_then(|mind| mind.inventory.items.get(slot).copied().flatten())
            else {
                return false;
            };
            let Some(material) = crate::simulation::crafts::ManualProcessingMaterial::from_blank_item(stack.kind) else {
                return false;
            };
            let Some(recipe) = world
                .craft_book
                .manual_processing_recipe(material, &pattern)
                .map(|recipe| recipe.result)
            else {
                return false;
            };
            let Some(mind) = mind_of(world, actor) else { return false };
            let mut probe = mind.inventory;
            let left_blank = stack.count - 1;
            probe.items[slot] = (left_blank > 0).then_some(ItemStack {
                count: left_blank,
                ..stack
            });
            if probe.add_stack(recipe) != 0 {
                return false;
            }
            let Some(mind) = mind_of(world, actor) else { return false };
            let left_blank = stack.count - 1;
            mind.inventory.items[slot] = (left_blank > 0).then_some(ItemStack {
                count: left_blank,
                ..stack
            });
            let left = mind.inventory.add_stack(recipe);
            debug_assert_eq!(left, 0, "проверка места должна гарантировать стак");
            actions::add_craft_fatigue(world, actor, 1);
            true
        },
        _ => false,
    }
}
