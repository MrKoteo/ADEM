//! Структурированные уведомления симуляции игроку. UI превращает их в
//! сообщения (actionbar) через локализацию; симуляция строк не знает.

use super::tile::ResourceKind;

/// Событие, о котором нужно сообщить игроку. Хранится в transient-очереди
/// `World::notices`, в сохранение не пишется.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldNotice {
    /// Геомолоток нашёл руды в тайле: вид и запас.
    ProspectFound {
        actor: u64,
        deposits: Vec<(ResourceKind, u16)>,
    },
    /// Геомолоток не нашёл руд выше порога.
    ProspectNone { actor: u64 },
    /// Твёрдость руды выше эффективности инструмента.
    ToolTooWeak { actor: u64 },
    /// Для работы в шахте нужна кирка достаточной эффективности.
    PickaxeRequired { actor: u64 },
    /// В инвентаре нет места для добытого предмета.
    InventoryFull { actor: u64 },
    /// Не хватает материалов для туннеля.
    NotEnoughMaterials { actor: u64 },
}

impl WorldNotice {
    /// Существо, которому адресовано уведомление.
    pub fn actor(&self) -> u64 {
        match self {
            WorldNotice::ProspectFound { actor, .. }
            | WorldNotice::ProspectNone { actor }
            | WorldNotice::ToolTooWeak { actor }
            | WorldNotice::PickaxeRequired { actor }
            | WorldNotice::InventoryFull { actor }
            | WorldNotice::NotEnoughMaterials { actor } => *actor,
        }
    }
}
