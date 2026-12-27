//! Всплывающее меню шалаша: ПКМ по шалашу предлагает войти/выйти или
//! лечь спать. Пункт «Спать» недоступен, если усталость не выше порога
//! или в шалаше нет свободного места; подсказка объясняет причину.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::app::localization::Localization;
use crate::app::state::{CommandQueueRes, GameMode, GameState};
use crate::simulation::actions;
use crate::simulation::commands::Command;
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::TilePos;
use crate::ui::building_menu::{
    BuildingMenuButton, BuildingMenuHint, BuildingMenuLabel, cursor_over_menu_roots,
    refresh_popup_button, spawn_building_menu,
};
use crate::ui::style;
use crate::ui::{UiFont, set_text_if_neq};

/// Открытое меню шалаша: целевой тайл и позиция у курсора для всплытия.
#[derive(Resource, Default)]
pub struct HutMenuUi {
    pub target: Option<TilePos>,
    cursor: Vec2,
    fresh: bool,
}

impl HutMenuUi {
    /// Открывает меню у указанной точки экрана; повторный вызов
    /// перестраивает панель у нового курсора.
    pub fn open(&mut self, target: TilePos, cursor: Vec2) {
        self.target = Some(target);
        self.cursor = cursor;
        self.fresh = true;
    }

    /// Закрывает меню (узел сносит система синхронизации).
    pub fn close(&mut self) {
        self.target = None;
        self.fresh = false;
    }
}

/// Пункт меню шалаша.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum HutMenuAction {
    /// Войти в шалаш или выйти из него.
    ToggleEnter = 0,
    /// Лечь спать.
    Sleep = 1,
}

impl HutMenuAction {
    fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::ToggleEnter),
            1 => Some(Self::Sleep),
            _ => None,
        }
    }
}

/// Маркер корня всплывающего меню шалаша.
#[derive(Component)]
struct HutMenuRoot;

/// Состояние шалаша для открытого меню захваченного существа.
struct HutMenuStatus {
    inside: bool,
    can_sleep: bool,
    hint_key: Option<&'static str>,
}

/// Проверяет, что меню ещё актуально, и вычисляет доступность пунктов.
fn hut_status(state: &GameState, target: TilePos) -> Option<HutMenuStatus> {
    if state.mode != GameMode::Player {
        return None;
    }
    let actor = state.controlled?;
    let world = state.world.as_ref()?;
    let entity = world.entities.get(actor)?;
    if !entity.kind.is_sentient() || entity.sleeping {
        return None;
    }
    let hut = world
        .object_at(target)
        .is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Hut));
    if !hut {
        return None;
    }
    let inside = entity.is_inside_hut(world) && entity.pos.tile() == target;
    if !inside && !actions::reachable(world, actor, target) {
        return None;
    }
    let has_fatigue = entity.fatigue.can_sleep();
    let has_space = inside
        || world.hut_is_resident(target, actor)
        || world.hut_has_space(target);
    let can_sleep = has_fatigue && has_space;
    let hint_key = if !has_fatigue {
        Some("ui.hut_sleep_need_fatigue.text")
    } else if !has_space {
        Some("ui.hut_full.text")
    } else {
        None
    };
    Some(HutMenuStatus {
        inside,
        can_sleep,
        hint_key,
    })
}

pub struct HutMenuPlugin;

impl Plugin for HutMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HutMenuUi>()
            .add_systems(Update, (sync_hut_menu, refresh_hut_menu).chain())
            .add_observer(on_hut_menu_activated);
    }
}

/// Создаёт/сносит узел меню по состоянию ресурса и закрывает его при клике
/// мимо или потере актуальности (существо ушло, шалаш снесён, режим сменился).
fn sync_hut_menu(
    mut commands: Commands,
    mut menu: ResMut<HutMenuUi>,
    state: Res<GameState>,
    font: Res<UiFont>,
    localization: Res<Localization>,
    windows: Query<&Window>,
    mouse: Res<ButtonInput<MouseButton>>,
    roots: Query<Entity, With<HutMenuRoot>>,
    root_nodes: Query<(&ComputedNode, &UiGlobalTransform), With<HutMenuRoot>>,
) {
    let Some(target) = menu.target else {
        for root in &roots {
            commands.entity(root).despawn();
        }
        return;
    };
    if hut_status(&state, target).is_none() {
        menu.close();
        for root in &roots {
            commands.entity(root).despawn();
        }
        return;
    }
    if menu.fresh {
        menu.fresh = false;
        for root in &roots {
            commands.entity(root).despawn();
        }
        let buttons = [
            (localization.get("ui.hut_enter.text"), HutMenuAction::ToggleEnter as u8),
            (localization.get("ui.hut_sleep.text"), HutMenuAction::Sleep as u8),
        ];
        spawn_building_menu(
            &mut commands,
            &font,
            localization.get("building.hut.name"),
            &buttons,
            "",
            menu.cursor,
            windows.single().ok(),
            HutMenuRoot,
        );
        return;
    }
    if roots.is_empty() {
        return;
    }
    let just_clicked = mouse.just_pressed(MouseButton::Left) || mouse.just_pressed(MouseButton::Right);
    if !just_clicked {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    if !cursor_over_menu_roots(window, &root_nodes, cursor) {
        menu.close();
        for root in &roots {
            commands.entity(root).despawn();
        }
    }
}

/// Обновляет подписи, доступность и подсказку по текущему состоянию мира.
fn refresh_hut_menu(
    state: Res<GameState>,
    localization: Res<Localization>,
    menu: Res<HutMenuUi>,
    mut buttons: Query<(&BuildingMenuButton, &mut BackgroundColor, &mut BorderColor, &Hovered)>,
    mut labels: Query<(&BuildingMenuLabel, &mut Text, &mut TextColor)>,
    mut hints: Query<&mut Text, (With<BuildingMenuHint>, Without<BuildingMenuLabel>)>,
) {
    let Some(target) = menu.target else {
        return;
    };
    let Some(status) = hut_status(&state, target) else {
        return;
    };
    for (button, mut background, mut border, hovered) in &mut buttons {
        let Some(action) = HutMenuAction::from_id(button.0) else {
            continue;
        };
        let enabled = match action {
            HutMenuAction::ToggleEnter => true,
            HutMenuAction::Sleep => status.can_sleep,
        };
        refresh_popup_button(hovered, enabled, &mut background, &mut border);
    }
    for (label, text, mut color) in &mut labels {
        let Some(action) = HutMenuAction::from_id(label.0) else {
            continue;
        };
        let want = match action {
            HutMenuAction::ToggleEnter if status.inside => localization.get("ui.hut_exit.text"),
            HutMenuAction::ToggleEnter => localization.get("ui.hut_enter.text"),
            HutMenuAction::Sleep => localization.get("ui.hut_sleep.text"),
        };
        set_text_if_neq(text, want);
        let want_color = if action == HutMenuAction::Sleep && !status.can_sleep {
            style::TEXT_DIM
        } else {
            style::TEXT
        };
        if color.0 != want_color {
            color.0 = want_color;
        }
    }
    let hint = status
        .hint_key
        .map(|key| localization.get(key))
        .unwrap_or("");
    for text in &mut hints {
        set_text_if_neq(text, hint);
    }
}

/// Клик по пункту: отправляет команду симуляции и закрывает меню.
fn on_hut_menu_activated(
    activate: On<Activate>,
    buttons: Query<&BuildingMenuButton>,
    state: Res<GameState>,
    mut menu: ResMut<HutMenuUi>,
    mut queue: ResMut<CommandQueueRes>,
) {
    if menu.target.is_none() {
        return;
    }
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(action) = HutMenuAction::from_id(button.0) else {
        return;
    };
    let Some(pos) = menu.target else {
        return;
    };
    let Some(status) = hut_status(&state, pos) else {
        menu.close();
        return;
    };
    match action {
        HutMenuAction::ToggleEnter => {
            queue.0.push(Command::PlayerUseHut { pos });
        }
        HutMenuAction::Sleep if status.can_sleep => {
            queue.0.push(Command::PlayerSleepInHut { pos });
        }
        HutMenuAction::Sleep => return,
    }
    menu.close();
}
