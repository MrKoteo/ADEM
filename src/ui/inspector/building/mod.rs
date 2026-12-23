//! Окна-инспекторы построек в наблюдателе (режим редактора).
//!
//! Каждая открытая постройка получает самостоятельное перемещаемое окно
//! Dark Material UI; повторный выбор поднимает уже открытое окно. У построек
//! с контейнером показываются слоты и поддерживается перетаскивание внутри
//! контейнера, между контейнерами и окнами существ, а также выброс на землю.
//! У шалаша вместо слотов — список жителей: кто внутри (зелёным), кто снаружи
//! (красным), свободные места подписаны «пусто».
//!
//! Окна читают контейнер и ставят `Command::ContainerMoveItem`,
//! `Command::ContainerDropItem`, `Command::TransferItem`.

use bevy::input::mouse::MouseButton;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::app::localization::Localization;
use crate::app::state::{ClockRes, CommandQueueRes, GameMode, GameState, WindowFocusState};
use crate::simulation::commands::{Command, SlotAddress};
use crate::simulation::containers;
use crate::simulation::entities::EntityState;
use crate::simulation::items::ItemStack;
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::world::HUT_CAPACITY;
use crate::simulation::TilePos;
use crate::ui::UiFont;
use crate::ui::creative::{CreativePanel, over_creative_panel};
use crate::ui::icons::UiIcons;
use crate::ui::inventory::{DragGhost, GHOST_HALF, SLOT_GAP, spawn_drag_ghost};
use crate::ui::stations::{indicator_state, station_title_key};
use crate::ui::style;
use crate::ui::window::{
    BUILDING_INSPECTOR_Z, FloatingWindow, WindowCloseButton, WindowDrag, clamp_position,
    logical_node_size, node_position, set_node_position, spawn_title_bar,
    spawn_window, ui_cursor, viewport_size,
};
use crate::ui::{BlocksWorldInput, cursor_over_node};

use crate::ui::widgets::slot::{ItemSlotCount, paint_item_slot, spawn_item_slot};

use super::layout::initial_window_position;
use super::{
    BuildingInspectorRoot, BuildingInspectorSlot, InspectorItemTarget, InspectorRoot,
    InspectorSlot, InspectorUi, hovered_inspector_target, over_visible_blocker,
};

/// Ширина окна: внутренняя область вмещает ряд из 8 слотов.
const BUILDING_INSPECTOR_WIDTH: f32 = 430.0;
/// Сторона большого слота результата печи (доля от обычного слота).
const OUTPUT_SLOT_SCALE: f32 = 1.3;
/// Размер индикатора пламени (топливо горит).
const FLAME_SIZE: f32 = 18.0;
/// Размер стрелки прогресса готовки.
const ARROW_WIDTH: f32 = 44.0;
const ARROW_HEIGHT: f32 = 14.0;

/// Открывается ли инспектор для постройки: контейнерные станции и шалаш
/// (у шалаша вместо слотов — список жителей).
pub(crate) fn inspectable(kind: ObjectKind) -> bool {
    containers::capacity(kind).is_some() || kind == ObjectKind::Building(BuildingKind::Hut)
}

/// Окно открытой постройки: корень может быть ещё не создан (открытие
/// обработано вводом, спавн — в `sync_building_inspector`).
struct BuildingEntry {
    pos: TilePos,
    root: Option<Entity>,
    open_cursor: Option<Vec2>,
}

/// Состояние окон-инспекторов построек. Открытые окна хранятся в порядке
/// z-слоя: последнее — активное (верхнее).
#[derive(Resource, Default)]
pub struct BuildingInspectorUi {
    entries: Vec<BuildingEntry>,
    /// Идущее действие с окном: перемещение окна или перетаскивание стека
    /// (призрак под курсором). Реального снятия стека нет: перенос/выброс
    /// исполняются командой на отпускании.
    drag: Option<BuildingDrag>,
    /// Сущности к удалению (закрытые окна и призраки) — дренаж в синхронизации.
    retired: Vec<Entity>,
    /// Эпоха мира, для которой построены окна: смена закрывает все.
    last_epoch: Option<u64>,
}

impl BuildingInspectorUi {
    /// Открывает окно постройки или поднимает уже открытое.
    pub fn open(&mut self, pos: TilePos, cursor: Option<Vec2>) {
        if let Some(index) = self.entries.iter().position(|entry| entry.pos == pos) {
            let entry = self.entries.remove(index);
            self.entries.push(entry);
            return;
        }
        self.entries.push(BuildingEntry {
            pos,
            root: None,
            open_cursor: cursor,
        });
    }

    /// Идёт ли перетаскивание (окна или стека).
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// ESC: сначала отменяет drag, затем закрывает верхнее окно. Возвращает
    /// `true`, если ESC был обработан инспектором постройки.
    pub fn handle_escape(&mut self) -> bool {
        if self.drag.is_some() {
            self.cancel_drag();
            return true;
        }
        let Some(entry) = self.entries.pop() else {
            return false;
        };
        self.cancel_drag_for(entry.pos, entry.root);
        if let Some(root) = entry.root {
            self.retired.push(root);
        }
        true
    }

    /// Поднимает окно по его корню наверх.
    fn focus_root(&mut self, root: Entity) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.root == Some(root))
        {
            let entry = self.entries.remove(index);
            self.entries.push(entry);
        }
    }

    /// Закрывает окно по корню (кнопка «×»).
    fn close_root(&mut self, root: Entity) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.root == Some(root))
        {
            let entry = self.entries.remove(index);
            self.cancel_drag_for(entry.pos, Some(root));
            self.retired.push(root);
        }
    }

    /// Закрывает окно по тайлу (постройка исчезла/перестала инспектироваться).
    fn close_pos(&mut self, pos: TilePos) {
        if let Some(index) = self.entries.iter().position(|entry| entry.pos == pos) {
            let entry = self.entries.remove(index);
            self.cancel_drag_for(entry.pos, entry.root);
            if let Some(root) = entry.root {
                self.retired.push(root);
            }
        }
    }

    /// Закрывает все окна (смена мира, режима, меню).
    fn close_all(&mut self) {
        self.cancel_drag();
        for entry in self.entries.drain(..) {
            if let Some(root) = entry.root {
                self.retired.push(root);
            }
        }
    }

    fn cancel_drag(&mut self) {
        if let Some(BuildingDrag::Item(item)) = self.drag.take() {
            self.retired.push(item.ghost);
        }
    }

    fn cancel_drag_for(&mut self, pos: TilePos, root: Option<Entity>) {
        let matches = match &self.drag {
            Some(BuildingDrag::Window(drag)) => Some(drag.root) == root,
            Some(BuildingDrag::Item(item)) => item.pos == pos,
            None => false,
        };
        if matches {
            self.cancel_drag();
        }
    }

    /// Активное (верхнее) окно постройки.
    fn active_root(&self) -> Option<Entity> {
        self.entries.iter().rev().find_map(|entry| entry.root)
    }

    /// Верхнее окно постройки под курсором.
    pub(crate) fn top_window_at(
        &self,
        cursor: Vec2,
        window: &Window,
        roots: &Query<(&ComputedNode, &UiGlobalTransform), With<BuildingInspectorRoot>>,
    ) -> Option<(TilePos, Entity)> {
        for entry in self.entries.iter().rev() {
            let Some(root) = entry.root else {
                continue;
            };
            let Ok((computed, transform)) = roots.get(root) else {
                continue;
            };
            if cursor_over_node(window, computed, transform, cursor) {
                return Some((entry.pos, root));
            }
        }
        None
    }
}

/// Активное действие с окном инспектора постройки.
enum BuildingDrag {
    Window(WindowDrag),
    Item(BuildingItemDrag),
}

/// Перетаскивание стека в контейнере постройки: постройка, слот-источник и призрак.
struct BuildingItemDrag {
    pos: TilePos,
    from: usize,
    ghost: Entity,
}

/// Часть строки жителя шалаша: `status == false` — id/пол/возраст/роль,
/// `status == true` — цветная подпись «внутри» / «снаружи».
#[derive(Component)]
pub(super) struct HutResidentText {
    pos: TilePos,
    slot: usize,
    status: bool,
}

/// Индикатор пламени в окне постройки: знает свой тайл.
#[derive(Component)]
pub(super) struct BuildingFurnaceFlame {
    pos: TilePos,
}

/// Заливка стрелки прогресса в окне постройки: знает свой тайл.
#[derive(Component)]
pub(super) struct BuildingFurnaceArrowFill {
    pos: TilePos,
}

mod input;
mod layout;
mod refresh;
mod sync;

pub(super) use input::building_inspector_input;
pub(super) use refresh::{
    on_close_activated, refresh_building_indicators, refresh_building_inspector,
    refresh_hut_residents, update_building_window_visual,
};
pub(super) use sync::{sync_building_inspector, update_building_window_order};
