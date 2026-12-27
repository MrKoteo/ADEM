//! Перенос предметов между инвентарями, контейнерами и творческим меню.

use super::*;
use super::helpers::*;
use crate::simulation::items::{STORAGE_SLOT_MAX, STORAGE_SLOTS, StoredStack};
use crate::simulation::objects::ObjectKind;

pub(super) fn apply(
    world: &mut World,
    actor: Option<u64>,
    command: Command,
    dirty: &mut DirtyTiles,
    sched: &mut Scheduler,
    tick: u64,
    book: &CraftBook,
) -> bool {
    match command {
        Command::StationMoveItem { pos, from, to, count } => {
            if !in_bounds(world, pos) {
                return false;
            }
            if station_move_item(world, actor, pos, from, to, count, book) {
                // Слоты изменились.
                dirty.decor(pos);
                containers::wake_station(world, sched, tick, book, pos);
            }
            true
        },
        Command::CrucibleMoveItem {
            crucible_slot,
            from,
            to,
            count,
        } => {
            crucible_move_item(world, actor, crucible_slot, from, to, count);
            true
        },
        Command::ContainerMoveItem { pos, from, to } => {
            if !in_bounds(world, pos) {
                return false;
            }
            if container_move_item(world, pos, from, to) {
                // Слоты изменились.
                dirty.decor(pos);
                containers::wake_station(world, sched, tick, book, pos);
            }
            true
        },
        Command::ContainerDropItem { pos, from } => {
            if !in_bounds(world, pos) {
                return false;
            }
            let Some(kind) = world.object_at(pos).map(|o| o.kind) else {
                return false;
            };
            // Снимок входов до изъятия: выброс входа сбрасывает готовку.
            let inputs_before = containers::container_at(world, pos)
                .map(|c| containers::input_snapshot(kind, c))
                .unwrap_or_default();
            let Some(stack) = containers::container_at_mut(world, pos)
                .and_then(|c| c.take(from))
            else {
                return false;
            };
            if let Some(container) = containers::container_at_mut(world, pos) {
                containers::reset_cooking_if_inputs_changed(kind, container, &inputs_before);
            }
            world.item_entities.drop_stack(
                world.seed,
                WorldPos::of_tile_center(pos),
                stack,
                tick,
            );
            dirty.decor(pos);
            true
        },
        Command::EntityMoveItem { id, from, to } => {
            // Перенос внутри инвентаря существа: правила слотов
            // (слияние/обмен/мусорка) решает `Inventory::transfer`.
            if let Some(m) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.inventory.transfer(from, to);
            }
            true
        },
        Command::EntityDropItem { id, from } => {
            // Позиция существа снимается до мутации инвентаря.
            let Some(pos) = world.entities.get(id).map(|e| e.pos) else {
                return false;
            };
            let Some(stack) = world
                .entities
                .get_mut(id)
                .and_then(|e| e.mind.as_mut())
                .and_then(|m| m.inventory.take(from))
            else {
                return false;
            };
            world.item_entities.drop_stack(world.seed, pos, stack, tick);
            true
        },
        Command::TransferItem { from, to } => {
            if transfer_item(world, from, to) {
                let touched = [container_pos(from), container_pos(to)];
                for (i, pos) in touched.into_iter().enumerate() {
                    let Some(pos) = pos else { continue };
                    if touched[..i].contains(&Some(pos)) {
                        continue;
                    }
                    dirty.decor(pos);
                    containers::wake_station(world, sched, tick, book, pos);
                }
            }
            true
        },
        Command::CreativePlaceItem { target, stack } => {
            if place_creative_item(world, target, stack)
                && let Some(pos) = container_pos(target)
            {
                dirty.decor(pos);
                containers::wake_station(world, sched, tick, book, pos);
            }
            true
        },
        Command::CreativeDiscardItem { from } => {
            if discard_item(world, from)
                && let Some(pos) = container_pos(from)
            {
                dirty.decor(pos);
                containers::wake_station(world, sched, tick, book, pos);
            }
            true
        },
            _ => false,
    }
}

/// Адрес слота при переносе в тигле: слот misc игрока или слот хранилища
/// тигля (всего `STORAGE_SLOTS`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum CrucibleSlot {
    Player(usize),
    Storage(usize),
}

fn decode_crucible_slot(address: (u8, u8)) -> Option<CrucibleSlot> {
    if address.0 == containers::SLOT_AREA_PLAYER_MISC {
        (usize::from(address.1) < MISC_SLOTS).then_some(CrucibleSlot::Player(
            usize::from(address.1),
        ))
    } else {
        let slot = usize::from(address.0);
        (address.1 == 0 && slot < STORAGE_SLOTS).then_some(CrucibleSlot::Storage(slot))
    }
}

/// Перенос между слотами 2×2 тигля в руке и misc игрока (команда
/// `CrucibleMoveItem`). В хранилище тигля кладутся только сырые руды,
/// не больше `STORAGE_SLOT_MAX` единиц на слот.
fn crucible_move_item(
    world: &mut World,
    actor: Option<u64>,
    crucible_slot: u8,
    from: (u8, u8),
    to: (u8, u8),
    count: u8,
) -> bool {
    let Some(actor) = actor else {
        return false;
    };
    let slot = usize::from(crucible_slot);
    if slot >= MISC_SLOTS {
        return false;
    }
    let (Some(source), Some(target)) = (
        decode_crucible_slot(from),
        decode_crucible_slot(to),
    ) else {
        return false;
    };
    if source == target {
        return false;
    }
    // Окно тигля не должно позволять подменить сам тигель в его горячем слоте.
    for address in [source, target] {
        if matches!(address, CrucibleSlot::Player(index) if index == slot) {
            return false;
        }
    }
    let Some(mind) = mind_of(world, actor) else {
        return false;
    };
    let Some(crucible_stack) = mind.inventory.items[slot] else {
        return false;
    };
    if crucible_stack.kind != ItemKind::CrucibleFired {
        return false;
    }

    // Перенос внутри misc игрока — общие правила инвентаря.
    if let (CrucibleSlot::Player(from_slot), CrucibleSlot::Player(to_slot)) = (source, target)
    {
        return mind.inventory.transfer(
            SlotRef {
                area: SlotArea::Misc,
                index: from_slot,
            },
            SlotRef {
                area: SlotArea::Misc,
                index: to_slot,
            },
        );
    }

    let mut storage = crucible_stack.storage().unwrap_or_default();
    let cap = u32::from(STORAGE_SLOT_MAX);
    let amount = |source_count: u32| -> u32 {
        if count == 0 {
            source_count
        } else {
            u32::from(count).min(source_count)
        }
    };

    match (source, target) {
        (CrucibleSlot::Player(from_slot), CrucibleSlot::Storage(to_slot)) => {
            let Some(source_stack) = mind.inventory.items[from_slot] else {
                return false;
            };
            if !source_stack.kind.is_raw_ore() || source_stack.tag.is_some() {
                return false;
            }
            let moving = amount(source_stack.count);
            if moving == 0 {
                return false;
            }
            match storage.get(to_slot) {
                None => {
                    let moved = moving.min(cap);
                    storage.set(
                        to_slot,
                        Some(StoredStack {
                            kind: source_stack.kind,
                            count: moved as u8,
                        }),
                    );
                    mind.inventory.items[from_slot] = (source_stack.count > moved).then_some(
                        ItemStack {
                            count: source_stack.count - moved,
                            ..source_stack
                        },
                    );
                }
                Some(existing) if existing.kind == source_stack.kind => {
                    let space = cap.saturating_sub(u32::from(existing.count));
                    let moved = moving.min(space);
                    if moved == 0 {
                        return false;
                    }
                    storage.set(
                        to_slot,
                        Some(StoredStack {
                            kind: existing.kind,
                            count: existing.count + moved as u8,
                        }),
                    );
                    mind.inventory.items[from_slot] = (source_stack.count > moved).then_some(
                        ItemStack {
                            count: source_stack.count - moved,
                            ..source_stack
                        },
                    );
                }
                Some(existing) => {
                    if moving != source_stack.count || source_stack.count > cap {
                        return false;
                    }
                    storage.set(
                        to_slot,
                        Some(StoredStack {
                            kind: source_stack.kind,
                            count: source_stack.count as u8,
                        }),
                    );
                    mind.inventory.items[from_slot] = Some(existing.to_stack());
                }
            }
        }
        (CrucibleSlot::Storage(from_slot), CrucibleSlot::Player(to_slot)) => {
            let Some(source_stored) = storage.get(from_slot) else {
                return false;
            };
            let moving = amount(u32::from(source_stored.count));
            if moving == 0 {
                return false;
            }
            let source_stack = source_stored.to_stack();
            let left = source_stored.count - moving as u8;
            let new_source = (left > 0).then_some(StoredStack {
                kind: source_stored.kind,
                count: left,
            });
            match mind.inventory.items[to_slot] {
                None => {
                    storage.set(from_slot, new_source);
                    mind.inventory.items[to_slot] = Some(ItemStack::new(
                        source_stored.kind,
                        moving,
                    ));
                }
                Some(target_stack)
                    if target_stack.kind == source_stored.kind && target_stack.tag.is_none() =>
                {
                    let space = source_stored.kind.max_stack().saturating_sub(target_stack.count);
                    let moved = moving.min(space);
                    if moved == 0 {
                        return false;
                    }
                    let left = source_stored.count - moved as u8;
                    storage.set(
                        from_slot,
                        (left > 0).then_some(StoredStack {
                            kind: source_stored.kind,
                            count: left,
                        }),
                    );
                    mind.inventory.items[to_slot] = Some(ItemStack {
                        count: target_stack.count + moved,
                        ..target_stack
                    });
                }
                Some(target_stack) => {
                    if moving != u32::from(source_stored.count)
                        || !target_stack.kind.is_raw_ore()
                        || target_stack.tag.is_some()
                        || target_stack.count > cap
                    {
                        return false;
                    }
                    storage.set(
                        from_slot,
                        Some(StoredStack {
                            kind: target_stack.kind,
                            count: target_stack.count as u8,
                        }),
                    );
                    mind.inventory.items[to_slot] = Some(source_stack);
                }
            }
        }
        (CrucibleSlot::Storage(from_slot), CrucibleSlot::Storage(to_slot)) => {
            let Some(source_stored) = storage.get(from_slot) else {
                return false;
            };
            let moving = amount(u32::from(source_stored.count));
            if moving == 0 {
                return false;
            }
            match storage.get(to_slot) {
                None => {
                    let moved = moving.min(cap);
                    storage.set(
                        to_slot,
                        Some(StoredStack {
                            kind: source_stored.kind,
                            count: moved as u8,
                        }),
                    );
                    let left = source_stored.count - moved as u8;
                    storage.set(
                        from_slot,
                        (left > 0).then_some(StoredStack {
                            kind: source_stored.kind,
                            count: left,
                        }),
                    );
                }
                Some(existing) if existing.kind == source_stored.kind => {
                    let space = cap.saturating_sub(u32::from(existing.count));
                    let moved = moving.min(space);
                    if moved == 0 {
                        return false;
                    }
                    storage.set(
                        to_slot,
                        Some(StoredStack {
                            kind: existing.kind,
                            count: existing.count + moved as u8,
                        }),
                    );
                    let left = source_stored.count - moved as u8;
                    storage.set(
                        from_slot,
                        (left > 0).then_some(StoredStack {
                            kind: source_stored.kind,
                            count: left,
                        }),
                    );
                }
                Some(existing) => {
                    if moving != u32::from(source_stored.count) {
                        return false;
                    }
                    storage.set(from_slot, Some(existing));
                    storage.set(to_slot, Some(source_stored));
                }
            }
        }
        (CrucibleSlot::Player(_), CrucibleSlot::Player(_)) => unreachable!(),
    }

    let mut updated = crucible_stack;
    updated.set_storage(storage);
    mind.inventory.items[slot] = Some(updated);
    true
}

/// Перенос стека между слотами станции и misc захваченного существа
/// (команда `StationMoveItem`). Целевой слот занят тем же видом — доливает
/// до предела стака, остаток возвращается в источник; другим предметом —
/// меняет местами, если предмет источника допустим в целевом слоте и
/// наоборот. `true` — содержимое изменилось.
///
/// Контейнер и инвентарь существа — разные поля `World`, поэтому заём
/// берётся заново на каждую мутацию (`container_at_mut` / `get_mut`):
/// долгоживущий заём контейнера блокировал бы доступ к существам.
fn station_move_item(
    world: &mut World,
    actor: Option<u64>,
    pos: TilePos,
    from: (u8, u8),
    to: (u8, u8),
    count: u8,
    book: &CraftBook,
) -> bool {
    // Действия с misc возможны только у существа с «умом».
    let Some(actor) = actor else {
        return false;
    };
    let Some(kind) = world.object_at(pos).map(|o| o.kind) else {
        return false;
    };
    let Some(container) = containers::container_at(world, pos) else {
        // Станции с контейнером нет (верстак/кузнечный стол — их сетка
        // живёт в UI), перенос мимо контейнера невозможен.
        return false;
    };
    // Снимок входов до мутаций: изменение входа сбрасывает идущую готовку.
    let inputs_before = containers::input_snapshot(kind, container);
    // Заём `container` заканчивается на этом утверждении: дальше контейнер
    // берётся заново на каждую мутацию, чтобы не блокировать существ. 

    // Читаем источник.
    let source = if from.0 == containers::SLOT_AREA_PLAYER_MISC {
        let slot = usize::from(from.1);
        if slot >= MISC_SLOTS {
            return false;
        }
        let Some(m) = mind_of(world, actor) else {
            return false;
        };
        m.inventory.items[slot]
    } else {
        match containers::container_at(world, pos) {
            Some(c) => c.get(usize::from(from.0)),
            None => return false,
        }
    };
    let Some(source) = source else {
        return false;
    };
    // Число переносимых единиц: 0 — весь стак.
    let amount = if count == 0 {
        source.count
    } else {
        (count as u32).min(source.count)
    };
    if amount == 0 {
        return false;
    }
    let moving = ItemStack { count: amount, ..source };
    let left_in_source = source.count - amount;

    // Правило целевого слота. Кодировка адреса: misc актора — (0xFF, индекс),
    // слот контейнера — (индекс слота, 0).
    let target_is_player = to.0 == containers::SLOT_AREA_PLAYER_MISC;
    let target_slot = if target_is_player {
        usize::from(to.1)
    } else {
        usize::from(to.0)
    };
    if !target_is_player {
        if !containers::can_put_into(kind, target_slot, moving.kind) {
            return false;
        }
        // Знание проверяется в сетке крафта и при загрузке ингредиента в
        // поварскую станцию (костёр или печь).
        if [containers::CAMPFIRE_INPUT, containers::FURNACE_INPUT].contains(&target_slot)
            && let Some(crafter) = containers::station_crafter(kind)
            && let Some(recipe) = book.cooking_recipe(crafter, moving.kind, moving.tag)
        {
            let known = mind_of(world, actor).map(|m| m.knowledge).unwrap_or_default();
            if !recipe.knowledge_satisfied(&known, &world.knowledge) {
                return false;
            }
        }
        if kind == ObjectKind::Building(BuildingKind::Foundry)
            && matches!(
                target_slot,
                containers::FOUNDRY_CRUCIBLE | containers::FOUNDRY_MOLD
            )
        {
            let Some(container) = containers::container_at(world, pos) else {
                return false;
            };
            let crucible = if target_slot == containers::FOUNDRY_CRUCIBLE {
                Some(moving)
            } else {
                container.get(containers::FOUNDRY_CRUCIBLE)
            };
            let mold = if target_slot == containers::FOUNDRY_MOLD {
                Some(moving)
            } else {
                container.get(containers::FOUNDRY_MOLD)
            };
            if let (Some(crucible), Some(mold)) = (crucible, mold)
                && let Some(recipe) =
                    containers::foundry_recipe_for(book, &crucible, &mold)
            {
                let known = world
                    .entities
                    .get(actor)
                    .and_then(|entity| entity.mind.as_ref())
                    .map(|mind| mind.knowledge)
                    .unwrap_or_default();
                if !recipe.knowledge_satisfied(&known, &world.knowledge) {
                    return false;
                }
            }
        }
    } else if target_slot >= MISC_SLOTS {
        return false;
    }

    // Применяем: сначала снимаем источник (полностью, долив вернём).
    if from.0 == containers::SLOT_AREA_PLAYER_MISC {
        let slot = usize::from(from.1);
        let Some(m) = mind_of(world, actor) else {
            return false;
        };
        m.inventory.items[slot] = None;
    } else if let Some(container) = containers::container_at_mut(world, pos) {
        container.take(usize::from(from.0));
    }
    let mut back_to_source = (left_in_source > 0).then_some(ItemStack {
        count: left_in_source,
        ..source
    });
    let mut changed = true;

    if target_is_player {
        let Some(m) = mind_of(world, actor) else {
            return false;
        };
        let slot = &mut m.inventory.items[target_slot];
        match *slot {
            None => *slot = Some(moving),
            Some(mut existing)
                if existing.kind == moving.kind && existing.tag == moving.tag =>
            {
                let cap = existing.kind.max_stack();
                let free = cap.saturating_sub(existing.count).min(moving.count);
                existing.count += free;
                *slot = Some(existing);
                let unplaced = moving.count - free;
                if unplaced > 0 {
                    back_to_source = Some(ItemStack {
                        count: unplaced,
                        ..moving
                    });
                    changed = free > 0;
                }
            }
            // Обмен: предмет источника всегда допустим в misc.
            Some(existing) => {
                if left_in_source == 0 {
                    back_to_source = Some(existing);
                } else {
                    // Обмен при частичном переносе невозможен: возвращаем.
                    back_to_source = Some(source);
                    changed = false;
                }
            }
        }
    } else {
        let Some(container) = containers::container_at_mut(world, pos) else {
            return false;
        };
        let target_index = target_slot;
        match container.get(target_index) {
            None => {
                container.put(target_index, moving);
            }
            Some(existing) if existing.kind == moving.kind && existing.tag == moving.tag => {
                let cap = existing.kind.max_stack();
                let free = cap.saturating_sub(existing.count).min(moving.count);
                let mut merged = existing;
                merged.count += free;
                container.replace(target_index, merged);
                let unplaced = moving.count - free;
                if unplaced > 0 {
                    back_to_source = Some(ItemStack {
                        count: unplaced,
                        ..moving
                    });
                    changed = free > 0;
                }
            }
            Some(existing) => {
                // Обмен: предмет из станции должен быть допустим в источник.
                let source_ok = if from.0 == containers::SLOT_AREA_PLAYER_MISC {
                    true
                } else {
                    containers::can_put_into(kind, usize::from(from.0), existing.kind)
                };
                if source_ok && left_in_source == 0 {
                    // Слот занят: именно replace, а не put — put кладёт только
                    // в пустой слот, и стек молча терялся (предмет актора
                    // исчезал, а на его место приезжал предмет контейнера).
                    container.replace(target_index, moving);
                    back_to_source = Some(existing);
                } else {
                    back_to_source = Some(source);
                    changed = false;
                }
            }
        }
    }

    // Вход изменился (забрали/заменили) — прогресс жарки сбрасывается;
    // поджиг с новым предметом сделает wake_station вызывающей стороны.
    if let Some(container) = containers::container_at_mut(world, pos) {
        containers::reset_cooking_if_inputs_changed(kind, container, &inputs_before);
    }

    // Возврат остатка в источник.
    if let Some(rest) = back_to_source {
        if from.0 == containers::SLOT_AREA_PLAYER_MISC {
            let slot = usize::from(from.1);
            let Some(m) = mind_of(world, actor) else {
                return false;
            };
            m.inventory.items[slot] = Some(rest);
        } else if let Some(container) = containers::container_at_mut(world, pos) {
            container.put(usize::from(from.0), rest);
        }
    }
    changed
}

/// Перенос стека между слотами контейнера станции (команда
/// `ContainerMoveItem`, инспектор постройки). Не требует существа.
/// Целевой слот занят тем же видом — доливает до предела стака; другим —
/// меняет местами, если предмет источника допустим в целевом слоте и
/// наоборот. `true` — содержимое изменилось.
fn container_move_item(world: &mut World, pos: TilePos, from: usize, to: usize) -> bool {
    if from == to {
        return false;
    }
    let Some(kind) = world.object_at(pos).map(|o| o.kind) else {
        return false;
    };
    // Читаем источник/цель и снимок входов до мутации.
    let (source, target, inputs_before) = {
        let Some(container) = containers::container_at(world, pos) else {
            return false;
        };
        let Some(source) = container.get(from) else {
            return false;
        };
        (
            source,
            container.get(to),
            containers::input_snapshot(kind, container),
        )
    };
    let Some(container) = containers::container_at_mut(world, pos) else {
        return false;
    };
    match target {
        None => {
            if !containers::can_put_into(kind, to, source.kind) {
                return false;
            }
            container.put(to, source);
            container.take(from);
        }
        Some(existing) if existing.kind == source.kind && existing.tag == source.tag => {
            if !containers::can_put_into(kind, to, source.kind) {
                return false;
            }
            let free = existing.kind.max_stack().saturating_sub(existing.count);
            let moved = free.min(source.count);
            if moved == 0 {
                return false;
            }
            let mut merged = existing;
            merged.count += moved;
            container.replace(to, merged);
            let left = source.count - moved;
            if left > 0 {
                container.replace(
                    from,
                    ItemStack {
                        count: left,
                        ..source
                    },
                );
            } else {
                container.take(from);
            }
        }
        Some(existing) => {
            // Обмен: предметы должны подходить в оба слота.
            if !containers::can_put_into(kind, to, source.kind)
                || !containers::can_put_into(kind, from, existing.kind)
            {
                return false;
            }
            container.replace(from, existing);
            container.replace(to, source);
        }
    }
    // Вход изменился — прогресс жарки сбрасывается; поджиг сделает `wake_station` вызывающей стороны.
    containers::reset_cooking_if_inputs_changed(kind, container, &inputs_before);
    true
}

/// Тайл контейнера для адреса слота (если слот — контейнерный).
fn container_pos(address: SlotAddress) -> Option<TilePos> {
    match address {
        SlotAddress::Container { pos, .. } => Some(pos),
        SlotAddress::Entity { .. } => None,
    }
}

/// Записывает стек в слот инвентаря (или очищает его). Границы проверены
/// вызывающей стороной.
fn set_inventory_slot(inventory: &mut Inventory, slot: SlotRef, stack: Option<ItemStack>) {
    if let Some(cell) = inventory.area_mut(slot.area).get_mut(slot.index) {
        *cell = stack;
    }
}

/// Перенос между слотами разных владельцев. Возвращает `true`, если
/// содержимое изменилось. Снимки входов контейнеров сбрасывают готовку,
/// как и остальные операции с контейнерами.
fn transfer_item(world: &mut World, from: SlotAddress, to: SlotAddress) -> bool {
    if from == to {
        return false;
    }
    match (from, to) {
        (
            SlotAddress::Entity { id: from_id, slot: from_slot },
            SlotAddress::Entity { id: to_id, slot: to_slot },
        ) => {
            if from_id == to_id {
                return world
                    .entities
                    .get_mut(from_id)
                    .and_then(|entity| entity.mind.as_mut())
                    .is_some_and(|mind| mind.inventory.transfer(from_slot, to_slot));
            }
            transfer_entity_to_entity(world, from_id, from_slot, to_id, to_slot)
        }
        (
            SlotAddress::Container { pos: from_pos, slot: from_slot },
            SlotAddress::Container { pos: to_pos, slot: to_slot },
        ) => {
            if from_pos == to_pos {
                container_move_item(world, from_pos, from_slot, to_slot)
            } else {
                transfer_container_to_container(
                    world, from_pos, from_slot, to_pos, to_slot,
                )
            }
        }
        (
            SlotAddress::Entity { id, slot },
            SlotAddress::Container { pos, slot: to_slot },
        ) => transfer_entity_to_container(world, id, slot, pos, to_slot),
        (
            SlotAddress::Container { pos, slot },
            SlotAddress::Entity { id, slot: to_slot },
        ) => transfer_container_to_entity(world, pos, slot, id, to_slot),
    }
}

/// Существо → существо (разные id). Те же правила, что у `Inventory::transfer`:
/// долив одинакового стека, обмен при совместимости слотов, мусорка съедает
/// старое содержимое.
fn transfer_entity_to_entity(
    world: &mut World,
    from_id: u64,
    from_slot: SlotRef,
    to_id: u64,
    to_slot: SlotRef,
) -> bool {
    let (source, target) = {
        let Some(mind) = world.entities.get(from_id).and_then(|e| e.mind.as_ref()) else {
            return false;
        };
        let Some(source) = mind.inventory.get(from_slot) else {
            return false;
        };
        let Some(to_mind) = world.entities.get(to_id).and_then(|e| e.mind.as_ref()) else {
            return false;
        };
        (source, to_mind.inventory.get(to_slot))
    };
    if to_slot.index >= to_slot.area.slots_count()
        || !Inventory::accepts(source.kind, to_slot.area, to_slot.index)
    {
        return false;
    }
    if to_slot.area == SlotArea::Trash {
        let Some(mind) = world.entities.get_mut(from_id).and_then(|e| e.mind.as_mut()) else {
            return false;
        };
        set_inventory_slot(&mut mind.inventory, from_slot, None);
        let Some(mind) = world.entities.get_mut(to_id).and_then(|e| e.mind.as_mut()) else {
            return false;
        };
        set_inventory_slot(&mut mind.inventory, to_slot, Some(source));
        return true;
    }
    let (new_from, new_to) = match target {
        None => (None, Some(source)),
        Some(existing) if existing.kind == source.kind && existing.tag == source.tag => {
            let free = existing.kind.max_stack().saturating_sub(existing.count);
            let moved = free.min(source.count);
            if moved == 0 {
                return false;
            }
            let left = source.count - moved;
            let from = (left > 0).then_some(ItemStack { count: left, ..source });
            (
                from,
                Some(ItemStack {
                    count: existing.count + moved,
                    ..existing
                }),
            )
        }
        Some(existing) => {
            if !Inventory::accepts(existing.kind, from_slot.area, from_slot.index) {
                return false;
            }
            (Some(existing), Some(source))
        }
    };
    let Some(mind) = world.entities.get_mut(from_id).and_then(|e| e.mind.as_mut()) else {
        return false;
    };
    set_inventory_slot(&mut mind.inventory, from_slot, new_from);
    let Some(mind) = world.entities.get_mut(to_id).and_then(|e| e.mind.as_mut()) else {
        return false;
    };
    set_inventory_slot(&mut mind.inventory, to_slot, new_to);
    true
}

/// Контейнер → контейнер (разные тайлы). Правила слотов проверяются
/// `containers::can_put_into` в обе стороны при обмене.
fn transfer_container_to_container(
    world: &mut World,
    from_pos: TilePos,
    from_slot: usize,
    to_pos: TilePos,
    to_slot: usize,
) -> bool {
    let (from_kind, to_kind) = {
        let Some(from_kind) = world.object_at(from_pos).map(|object| object.kind) else {
            return false;
        };
        let Some(to_kind) = world.object_at(to_pos).map(|object| object.kind) else {
            return false;
        };
        (from_kind, to_kind)
    };
    let (source, target, from_before, to_before) = {
        let (Some(from_container), Some(to_container)) = (
            containers::container_at(world, from_pos),
            containers::container_at(world, to_pos),
        ) else {
            return false;
        };
        let Some(source) = from_container.get(from_slot) else {
            return false;
        };
        (
            source,
            to_container.get(to_slot),
            containers::input_snapshot(from_kind, from_container),
            containers::input_snapshot(to_kind, to_container),
        )
    };
    if !containers::can_put_into(to_kind, to_slot, source.kind) {
        return false;
    }
    let target_occupied = target.is_some();
    let (from_new, to_new) = match target {
        None => (None, Some(source)),
        Some(existing) if existing.kind == source.kind && existing.tag == source.tag => {
            let free = existing.kind.max_stack().saturating_sub(existing.count);
            let moved = free.min(source.count);
            if moved == 0 {
                return false;
            }
            let left = source.count - moved;
            let from = (left > 0).then_some(ItemStack { count: left, ..source });
            (
                from,
                Some(ItemStack {
                    count: existing.count + moved,
                    ..existing
                }),
            )
        }
        Some(existing) => {
            if !containers::can_put_into(from_kind, from_slot, existing.kind) {
                return false;
            }
            (Some(existing), Some(source))
        }
    };
    if let Some(container) = containers::container_at_mut(world, from_pos) {
        match from_new {
            Some(stack) => container.replace(from_slot, stack),
            None => container.take(from_slot).is_some(),
        };
        containers::reset_cooking_if_inputs_changed(from_kind, container, &from_before);
    }
    if let Some(container) = containers::container_at_mut(world, to_pos) {
        match to_new {
            Some(stack) if target_occupied => container.replace(to_slot, stack),
            Some(stack) => container.put(to_slot, stack),
            None => false,
        };
        containers::reset_cooking_if_inputs_changed(to_kind, container, &to_before);
    }
    true
}

/// Существо → контейнер.
fn transfer_entity_to_container(
    world: &mut World,
    id: u64,
    from_slot: SlotRef,
    pos: TilePos,
    to_slot: usize,
) -> bool {
    let Some(kind) = world.object_at(pos).map(|object| object.kind) else {
        return false;
    };
    let (source, target, before) = {
        let Some(mind) = world.entities.get(id).and_then(|e| e.mind.as_ref()) else {
            return false;
        };
        let Some(source) = mind.inventory.get(from_slot) else {
            return false;
        };
        let Some(container) = containers::container_at(world, pos) else {
            return false;
        };
        (
            source,
            container.get(to_slot),
            containers::input_snapshot(kind, container),
        )
    };
    if !containers::can_put_into(kind, to_slot, source.kind) {
        return false;
    }
    let target_occupied = target.is_some();
    let (from_new, to_new) = match target {
        None => (None, Some(source)),
        Some(existing) if existing.kind == source.kind && existing.tag == source.tag => {
            let free = existing.kind.max_stack().saturating_sub(existing.count);
            let moved = free.min(source.count);
            if moved == 0 {
                return false;
            }
            let left = source.count - moved;
            let from = (left > 0).then_some(ItemStack { count: left, ..source });
            (
                from,
                Some(ItemStack {
                    count: existing.count + moved,
                    ..existing
                }),
            )
        }
        Some(existing) => {
            if !Inventory::accepts(existing.kind, from_slot.area, from_slot.index) {
                return false;
            }
            (Some(existing), Some(source))
        }
    };
    if let Some(mind) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
        set_inventory_slot(&mut mind.inventory, from_slot, from_new);
    }
    if let Some(container) = containers::container_at_mut(world, pos) {
        match to_new {
            Some(stack) if target_occupied => container.replace(to_slot, stack),
            Some(stack) => container.put(to_slot, stack),
            None => false,
        };
        containers::reset_cooking_if_inputs_changed(kind, container, &before);
    }
    true
}

/// Контейнер → существо.
fn transfer_container_to_entity(
    world: &mut World,
    pos: TilePos,
    from_slot: usize,
    id: u64,
    to_slot: SlotRef,
) -> bool {
    let Some(kind) = world.object_at(pos).map(|object| object.kind) else {
        return false;
    };
    let (source, target, before) = {
        let Some(container) = containers::container_at(world, pos) else {
            return false;
        };
        let Some(source) = container.get(from_slot) else {
            return false;
        };
        let Some(mind) = world.entities.get(id).and_then(|e| e.mind.as_ref()) else {
            return false;
        };
        (
            source,
            mind.inventory.get(to_slot),
            containers::input_snapshot(kind, container),
        )
    };
    if to_slot.index >= to_slot.area.slots_count()
        || !Inventory::accepts(source.kind, to_slot.area, to_slot.index)
    {
        return false;
    }
    if to_slot.area == SlotArea::Trash {
        let Some(container) = containers::container_at_mut(world, pos) else {
            return false;
        };
        container.take(from_slot);
        containers::reset_cooking_if_inputs_changed(kind, container, &before);
        let Some(mind) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
            return false;
        };
        set_inventory_slot(&mut mind.inventory, to_slot, Some(source));
        return true;
    }
    let (from_new, to_new) = match target {
        None => (None, Some(source)),
        Some(existing) if existing.kind == source.kind && existing.tag == source.tag => {
            let free = existing.kind.max_stack().saturating_sub(existing.count);
            let moved = free.min(source.count);
            if moved == 0 {
                return false;
            }
            let left = source.count - moved;
            let from = (left > 0).then_some(ItemStack { count: left, ..source });
            (
                from,
                Some(ItemStack {
                    count: existing.count + moved,
                    ..existing
                }),
            )
        }
        Some(existing) => {
            if !containers::can_put_into(kind, from_slot, existing.kind) {
                return false;
            }
            (Some(existing), Some(source))
        }
    };
    if let Some(container) = containers::container_at_mut(world, pos) {
        match from_new {
            Some(stack) => container.replace(from_slot, stack),
            None => container.take(from_slot).is_some(),
        };
        containers::reset_cooking_if_inputs_changed(kind, container, &before);
    }
    if let Some(mind) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
        set_inventory_slot(&mut mind.inventory, to_slot, to_new);
    }
    true
}

/// Творческое меню: положить стек из бесконечного источника в слот.
/// Пустой слот занимается стеком, одинаковый доливается, другой заменяется
/// (старое содержимое уходит в «источник» творческого меню).
fn place_creative_item(world: &mut World, target: SlotAddress, stack: ItemStack) -> bool {
    if stack.count == 0 {
        return false;
    }
    match target {
        SlotAddress::Entity { id, slot } => {
            if slot.index >= slot.area.slots_count()
                || !Inventory::accepts(stack.kind, slot.area, slot.index)
            {
                return false;
            }
            let Some(mind) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
                return false;
            };
            let existing = mind.inventory.get(slot);
            let want = match existing {
                Some(existing) if existing.kind == stack.kind && existing.tag == stack.tag => {
                    let free = stack.kind.max_stack().saturating_sub(existing.count);
                    let add = free.min(stack.count);
                    if add == 0 {
                        return false;
                    }
                    ItemStack {
                        count: existing.count + add,
                        ..existing
                    }
                }
                _ => stack,
            };
            set_inventory_slot(&mut mind.inventory, slot, Some(want));
            true
        }
        SlotAddress::Container { pos, slot } => {
            let Some(kind) = world.object_at(pos).map(|object| object.kind) else {
                return false;
            };
            if !containers::can_put_into(kind, slot, stack.kind) {
                return false;
            }
            let Some(container) = containers::container_at(world, pos) else {
                return false;
            };
            let existing = container.get(slot);
            let before = containers::input_snapshot(kind, container);
            let want = match existing {
                Some(existing) if existing.kind == stack.kind && existing.tag == stack.tag => {
                    let free = stack.kind.max_stack().saturating_sub(existing.count);
                    let add = free.min(stack.count);
                    if add == 0 {
                        return false;
                    }
                    ItemStack {
                        count: existing.count + add,
                        ..existing
                    }
                }
                _ => stack,
            };
            let Some(container) = containers::container_at_mut(world, pos) else {
                return false;
            };
            let placed = match existing {
                Some(_) => container.replace(slot, want),
                None => container.put(slot, want),
            };
            if !placed {
                return false;
            }
            containers::reset_cooking_if_inputs_changed(kind, container, &before);
            true
        }
    }
}

/// Удаляет стек из слота инспектора (возврат в творческое меню).
/// Возвращает `true`, если слот был непустым.
fn discard_item(world: &mut World, from: SlotAddress) -> bool {
    match from {
        SlotAddress::Entity { id, slot } => {
            let Some(mind) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
                return false;
            };
            mind.inventory
                .area_mut(slot.area)
                .get_mut(slot.index)
                .is_some_and(|cell| cell.take().is_some())
        }
        SlotAddress::Container { pos, slot } => {
            let Some(kind) = world.object_at(pos).map(|object| object.kind) else {
                return false;
            };
            let Some(container) = containers::container_at(world, pos) else {
                return false;
            };
            let before = containers::input_snapshot(kind, container);
            let Some(container) = containers::container_at_mut(world, pos) else {
                return false;
            };
            if container.take(slot).is_none() {
                return false;
            }
            containers::reset_cooking_if_inputs_changed(kind, container, &before);
            true
        }
    }
}

/// Кладёт стек предметов на тайл: в пустой — целиком, в стек того же вида —
/// доливает. `false` — тайл вне мира или занят другим предметом/переполнен.
pub(crate) fn try_place_item(world: &mut World, pos: TilePos, stack: ItemStack) -> bool {
    if !in_bounds(world, pos) || stack.count == 0 || stack.count > MAX_STACK {
        return false;
    }
    match world.item_at(pos).copied() {
        None => {
            world.set_item(pos, Some(stack));
            true
        }
        Some(existing)
            if existing.kind == stack.kind
                && existing.tag == stack.tag
                && existing.count + stack.count <= stack.kind.max_stack() =>
        {
            let mut merged = existing;
            merged.count += stack.count;
            world.set_item(pos, Some(merged));
            true
        }
        _ => false,
    }
}


