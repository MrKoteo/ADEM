//! Хелперы ИИ для работы с предметами, едой и инструментами.

use super::*;

impl World {
    pub(super) fn has_tool_class(&self, id: u64, class: ToolClass) -> bool {
        self.entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .is_some_and(|m| inventory_has_tool_class(&m.inventory, class))
    }
}

pub(super) fn is_raw_meat(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::MeatBirdRaw | ItemKind::MeatHerbivoreRaw | ItemKind::MeatPredatorRaw
    )
}

pub(super) fn is_cooked_meat(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::MeatBirdCooked | ItemKind::MeatHerbivoreCooked | ItemKind::MeatPredatorCooked
    )
}

pub(super) fn inventory_has_raw_meat(inventory: &crate::simulation::items::Inventory) -> bool {
    inventory
        .items
        .iter()
        .flatten()
        .any(|stack| is_raw_meat(stack.kind))
}

pub(super) fn inventory_has_tool_class(inventory: &crate::simulation::items::Inventory, class: ToolClass) -> bool {
    inventory
        .items
        .iter()
        .flatten()
        .any(|stack| stack.kind.tool_class() == Some(class))
}

pub(super) fn first_item(
    inventory: &crate::simulation::items::Inventory,
    accept: fn(ItemKind) -> bool,
) -> Option<ItemKind> {
    inventory
        .items
        .iter()
        .flatten()
        .map(|stack| stack.kind)
        .find(|&kind| accept(kind))
}

pub(super) fn tool_for_role(role: SocialRole) -> Option<ToolClass> {
    match role {
        SocialRole::Hunter => Some(ToolClass::Spear),
        SocialRole::Farmer => Some(ToolClass::Hoe),
        SocialRole::Builder => Some(ToolClass::Axe),
        SocialRole::Unassigned | SocialRole::Gatherer | SocialRole::Cook => None,
    }
}

pub(super) fn should_deposit(kind: ItemKind) -> bool {
    is_raw_meat(kind) || is_cooked_meat(kind)
}

/// Кладёт стопку в контейнер, сливая одинаковые предметы. Возвращает
/// остаток, который не поместился.
pub(super) fn store_stack(container: &mut Container, stack: ItemStack) -> u32 {
    let mut left = stack.count;
    if left == 0 {
        return 0;
    }
    let cap = stack.kind.max_stack();
    for slot in 0..container.slots.len() {
        if left == 0 {
            break;
        }
        let Some(existing) = container.get(slot) else {
            continue;
        };
        if existing.kind != stack.kind || existing.tag != stack.tag || existing.count >= cap {
            continue;
        }
        let moved = (cap - existing.count).min(left);
        if moved > 0 {
            container.replace(
                slot,
                ItemStack {
                    count: existing.count + moved,
                    ..existing
                },
            );
            left -= moved;
        }
    }
    for slot in 0..container.slots.len() {
        if left == 0 {
            break;
        }
        if container.get(slot).is_some() {
            continue;
        }
        let moved = cap.min(left);
        container.put(
            slot,
            ItemStack {
                count: moved,
                ..stack
            },
        );
        left -= moved;
    }
    left
}

pub(super) fn select_item_with_class(
    inventory: &mut crate::simulation::items::Inventory,
    selected_slot: &mut usize,
    class: ToolClass,
) -> bool {
    let Some(slot) = inventory
        .items
        .iter()
        .position(|stack| stack.is_some_and(|stack| stack.kind.tool_class() == Some(class)))
    else {
        return false;
    };
    *selected_slot = slot.min(MISC_SLOTS - 1);
    true
}

pub(super) fn select_item_with_class_in_world(world: &mut World, id: u64, class: ToolClass) -> bool {
    let Some(m) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
        return false;
    };
    let (mut inventory, mut selected) = (m.inventory, m.selected_slot);
    let ok = select_item_with_class(&mut inventory, &mut selected, class);
    if ok {
        m.inventory = inventory;
        m.selected_slot = selected;
    }
    ok
}

pub(super) fn select_item_kind_in_world(world: &mut World, id: u64, kind: ItemKind) -> bool {
    let Some(m) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
        return false;
    };
    let Some(slot) = m
        .inventory
        .items
        .iter()
        .position(|stack| stack.is_some_and(|stack| stack.kind == kind))
    else {
        return false;
    };
    m.selected_slot = slot.min(MISC_SLOTS - 1);
    true
}

pub(super) fn deselect_item_in_world(world: &mut World, id: u64) -> bool {
    let Some(m) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
        return false;
    };
    let Some(slot) = m.inventory.items.iter().position(Option::is_none) else {
        return false;
    };
    m.selected_slot = slot.min(MISC_SLOTS - 1);
    true
}

pub(super) fn select_seed_in_world(world: &mut World, id: u64) -> bool {
    let Some(m) = world.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
        return false;
    };
    let Some(slot) = m.inventory.items.iter().position(|stack| {
        stack.is_some_and(|stack| CropKind::from_seed_item(stack.kind, stack.tag).is_some())
    }) else {
        return false;
    };
    m.selected_slot = slot.min(MISC_SLOTS - 1);
    true
}
