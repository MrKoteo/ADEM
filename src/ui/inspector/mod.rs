//! Многооконный инспектор существ в редакторе (режим наблюдателя).
//!
//! Каждое открытое существо получает самостоятельное перемещаемое окно
//! (`ui/window.rs`); повторный выбор поднимает уже открытое окно. Окно —
//! только представление данных: перенос/выброс предметов и смена роли
//! уходят командами в симуляцию.
//!
//! Состав модуля:
//! - `lifecycle` — синхронизация окон с миром/режимом, z-порядок;
//! - `layout` — построение окна и его секций;
//! - `input` — перемещение окна, закрытие, перетаскивание предметов;
//! - `refresh` — обновление полос, слотов, подписей и подсветки;
//! - `building` — окно инспектора постройки в том же стиле плавающих окон.

mod building;
mod input;
mod layout;
mod lifecycle;
mod refresh;

use bevy::prelude::*;

use crate::simulation::commands::SlotAddress;
use crate::simulation::items::{ItemStack, SlotArea, SlotRef};
use crate::simulation::TilePos;
use crate::ui::window::WindowDrag;
use crate::ui::{BlocksWorldInput, cursor_over_node};

pub use building::BuildingInspectorUi;
pub(crate) use building::inspectable;
pub use lifecycle::InspectorPlugin;

/// Системы инспектора: после них `clamp_floating_windows` возвращает окна
/// в границы экрана.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct InspectorSystems;

/// Маркер корня окна инспектора. Хранит id существа, чтобы окно знало,
/// чьи данные показывает (и не путалось с инспектором постройки).
#[derive(Component)]
pub(crate) struct InspectorRoot {
    pub(crate) id: u64,
}

/// Маркер корня окна инспектора постройки.
#[derive(Component)]
pub(crate) struct BuildingInspectorRoot;

/// Слот инвентаря существа в окне инспектора.
#[derive(Component)]
pub(crate) struct InspectorSlot {
    pub(crate) owner: u64,
    pub(crate) area: SlotArea,
    pub(crate) index: usize,
}

/// Слот контейнера в окне инспектора постройки: окно знает свой тайл,
/// поэтому окон может быть несколько одновременно.
#[derive(Component)]
pub(crate) struct BuildingInspectorSlot {
    pub(crate) pos: TilePos,
    pub(crate) index: usize,
}

impl InspectorSlot {
    pub(crate) fn slot_ref(&self) -> SlotRef {
        SlotRef {
            area: self.area,
            index: self.index,
        }
    }
}

/// Окно инспектора в ресурсе: корень ещё может быть не создан (открытие
/// обработано вводом, спавн — в `sync_inspector_windows`).
struct InspectorEntry {
    id: u64,
    root: Option<Entity>,
    open_cursor: Option<Vec2>,
}

/// Перетаскивание предмета в окне инспектора.
struct ItemDrag {
    owner: u64,
    from: SlotRef,
    ghost: Entity,
}

/// Активное действие с окном инспектора: перемещение окна или стека.
enum InspectorDrag {
    Window(WindowDrag),
    Item(ItemDrag),
}

/// Состояние всех окон инспектора существ.
#[derive(Resource, Default)]
pub struct InspectorUi {
    /// Открытые окна в порядке z-слоя: последнее — активное (верхнее).
    entries: Vec<InspectorEntry>,
    drag: Option<InspectorDrag>,
    /// Сущности к удалению (закрытые окна и призраки) — дренаж в
    /// `sync_inspector_windows` через `Commands`.
    retired: Vec<Entity>,
    /// Эпоха мира, для которой построены окна: смена закрывает все.
    last_epoch: Option<u64>,
}

impl InspectorUi {
    /// Открывает окно существа или поднимает уже открытое.
    pub fn open(&mut self, id: u64, cursor: Option<Vec2>) {
        if let Some(index) = self.entries.iter().position(|entry| entry.id == id) {
            let entry = self.entries.remove(index);
            self.entries.push(entry);
            return;
        }
        self.entries.push(InspectorEntry {
            id,
            root: None,
            open_cursor: cursor,
        });
    }

    /// Есть ли хотя бы одно открытое окно инспектора.
    pub fn is_open(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Открыто ли окно данного существа.
    #[allow(dead_code)]
    pub fn contains(&self, id: u64) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    /// Id активного (верхнего) окна.
    #[allow(dead_code)]
    pub fn active_id(&self) -> Option<u64> {
        self.entries.last().map(|entry| entry.id)
    }

    /// Корень активного (верхнего) окна.
    pub fn active_root(&self) -> Option<Entity> {
        self.entries.last().and_then(|entry| entry.root)
    }

    /// Число открытых окон.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Нет ли открытых окон.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Идёт ли перемещение окна или перетаскивание предмета.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Идёт ли перетаскивание предмета (а не перемещение окна).
    #[allow(dead_code)]
    pub fn is_dragging_item(&self) -> bool {
        matches!(self.drag, Some(InspectorDrag::Item(_)))
    }

    /// Закрывает окно существа, если оно открыто.
    pub fn close(&mut self, id: u64) {
        let Some(index) = self.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        let entry = self.entries.remove(index);
        self.cancel_drag_for(entry.id, entry.root);
        if let Some(root) = entry.root {
            self.retired.push(root);
        }
    }

    /// Закрывает верхнее окно.
    pub fn close_top(&mut self) {
        let Some(entry) = self.entries.pop() else {
            return;
        };
        self.cancel_drag_for(entry.id, entry.root);
        if let Some(root) = entry.root {
            self.retired.push(root);
        }
    }

    /// Закрывает все окна инспектора (смена мира, режима, выход в меню).
    pub fn close_all(&mut self) {
        self.cancel_drag();
        for entry in self.entries.drain(..) {
            if let Some(root) = entry.root {
                self.retired.push(root);
            }
        }
    }

    /// ESC: сначала отменяет drag, затем закрывает верхнее окно.
    /// Возвращает `true`, если ESC был обработан инспектором.
    pub fn handle_escape(&mut self) -> bool {
        if self.drag.is_some() {
            self.cancel_drag();
            return true;
        }
        if !self.is_empty() {
            self.close_top();
            return true;
        }
        false
    }

    /// Поднимает окно по его корню наверх.
    pub(crate) fn focus_root(&mut self, root: Entity) {
        if let Some(index) = self.entries.iter().position(|entry| entry.root == Some(root)) {
            let entry = self.entries.remove(index);
            self.entries.push(entry);
        }
    }

    /// Закрывает окно по корню (кнопка «×»).
    pub(crate) fn close_root(&mut self, root: Entity) {
        if let Some(index) = self.entries.iter().position(|entry| entry.root == Some(root)) {
            let entry = self.entries.remove(index);
            self.cancel_drag_for(entry.id, Some(root));
            self.retired.push(root);
        }
    }

    /// Сбрасывает любое активное действие; призрак предмета уходит в
    /// очередь на удаление, перемещение окна просто забывается.
    pub(crate) fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take()
            && let InspectorDrag::Item(item) = drag
        {
            self.retired.push(item.ghost);
        }
    }

    fn cancel_drag_for(&mut self, owner_id: u64, root: Option<Entity>) {
        let matches = match &self.drag {
            Some(InspectorDrag::Item(item)) => item.owner == owner_id,
            Some(InspectorDrag::Window(drag)) => root == Some(drag.root),
            None => false,
        };
        if matches {
            self.cancel_drag();
        }
    }
}

/// Курсор над видимым блокирующим UI мира (панели, окна и т.п.).
pub(crate) fn over_visible_blocker(
    window: &Window,
    blockers: &Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    cursor: Vec2,
) -> bool {
    blockers.iter().any(|(computed, transform, visibility)| {
        *visibility != Visibility::Hidden && cursor_over_node(window, computed, transform, cursor)
    })
}

/// Стек в слоте существа (только чтение).
pub(crate) fn stack_at(state: &crate::app::state::GameState, id: u64, slot: SlotRef) -> Option<ItemStack> {
    state
        .world
        .as_ref()?
        .entities
        .get(id)?
        .mind
        .as_ref()?
        .inventory
        .get(slot)
}

/// Верхнее окно инспектора под курсором. `cursor` — логические пиксели
/// окна (как у `Window::cursor_position`), потому что хит-тест
/// `cursor_over_node` сам переводит их в физические.
pub(crate) fn top_window_at(
    inspector: &InspectorUi,
    cursor: Vec2,
    window: &Window,
    roots: &Query<(&InspectorRoot, &ComputedNode, &UiGlobalTransform)>,
) -> Option<(u64, Entity)> {
    for entry in inspector.entries.iter().rev() {
        let Some(root) = entry.root else {
            continue;
        };
        let Ok((_, computed, transform)) = roots.get(root) else {
            continue;
        };
        if cursor_over_node(window, computed, transform, cursor) {
            return Some((entry.id, root));
        }
    }
    None
}

/// Целевой слот инспектора под курсором (окна существ выше окон построек).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InspectorItemTarget {
    Entity { id: u64, slot: SlotRef },
    Container { pos: TilePos, slot: usize },
}

impl InspectorItemTarget {
    pub(crate) fn slot_address(self) -> SlotAddress {
        match self {
            Self::Entity { id, slot } => SlotAddress::Entity { id, slot },
            Self::Container { pos, slot } => SlotAddress::Container { pos, slot },
        }
    }
}

/// Слот любого окна инспектора под курсором с учётом z-порядка: сначала
/// верхнее окно существа, затем верхнее окно постройки. Если курсор над
/// окном, но мимо слота, возвращает `None` (не проваливается под него).
#[allow(clippy::too_many_arguments)]
pub(crate) fn hovered_inspector_target(
    inspector: &InspectorUi,
    building: &BuildingInspectorUi,
    cursor: Vec2,
    window: &Window,
    entity_roots: &Query<(&InspectorRoot, &ComputedNode, &UiGlobalTransform)>,
    entity_slots: &Query<(&InspectorSlot, &ComputedNode, &UiGlobalTransform)>,
    building_roots: &Query<(&ComputedNode, &UiGlobalTransform), With<BuildingInspectorRoot>>,
    building_slots: &Query<(&BuildingInspectorSlot, &ComputedNode, &UiGlobalTransform)>,
) -> Option<InspectorItemTarget> {
    if let Some((id, _)) = top_window_at(inspector, cursor, window, entity_roots) {
        return entity_slots
            .iter()
            .find(|(slot, computed, transform)| {
                slot.owner == id && cursor_over_node(window, computed, transform, cursor)
            })
            .map(|(slot, _, _)| InspectorItemTarget::Entity {
                id,
                slot: slot.slot_ref(),
            });
    }
    let (pos, _) = building.top_window_at(cursor, window, building_roots)?;
    building_slots
        .iter()
        .find(|(slot, computed, transform)| {
            slot.pos == pos && cursor_over_node(window, computed, transform, cursor)
        })
        .map(|(slot, _, _)| InspectorItemTarget::Container {
            pos: slot.pos,
            slot: slot.index,
        })
}
