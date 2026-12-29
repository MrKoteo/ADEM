//! Тесты системы одежды: тепло предметов, сбор тепла только из надетых
//! слотов одежды и правила слотов одежды в инвентаре.

use crate::simulation::clothes::{warmth, warmth_of};
use crate::simulation::items::{Inventory, ItemKind, ItemStack, SlotArea, SlotRef};

/// Утепление предметов пока не задано: тепло всех видов, включая снежную
/// одежду, нулевое.
#[test]
fn all_items_have_no_warmth_yet() {
    for kind in ItemKind::ALL {
        assert_eq!(warmth_of(kind), 0.0, "{kind:?} — не одежда");
    }
}

/// Тепло собирается только из надетых слотов одежды: пустой инвентарь и
/// предметы в misc/мусорке тепла не дают. Прямая кладка в слот одежды
/// (механизм `put` минует `accepts`) тоже даёт ноль: тепло считается по
/// `warmth_of`.
#[test]
fn warmth_counts_equipped_clothes_slots_only() {
    let mut inv = Inventory::default();
    assert_eq!(warmth(&inv), 0.0, "пустой инвентарь — тепла нет");

    // Предметы в основных слотах и мусорке не надеты.
    inv.add(ItemKind::Stick, 3);
    inv.trash = Some(ItemStack { kind: ItemKind::Rock, tag: None, count: 1 });
    assert_eq!(warmth(&inv), 0.0);

    // Слот одежды с не-одеждой (кладка напрямую, мимо `accepts`) тоже
    // даёт ноль: тепло считается по `warmth_of`.
    inv.put(
        SlotRef { area: SlotArea::Clothes, index: 2 },
        ItemStack { kind: ItemKind::Apple, tag: None, count: 1 },
    );
    assert_eq!(warmth(&inv), 0.0, "яблоко в слоте одежды не греет");
}
