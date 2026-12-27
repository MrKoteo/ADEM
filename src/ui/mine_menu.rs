//! Всплывающее меню шахты и режим прокопки туннеля: вход/выход, выбор
//! пункта «Проложить туннель» и подсветка кандидатов.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::app::localization::Localization;
use crate::app::state::{CommandQueueRes, GameMode, GameState};
use crate::simulation::actions;
use crate::simulation::commands::Command;
use crate::simulation::mine;
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::TilePos;
use crate::ui::building_menu::{
    BuildingMenuButton, BuildingMenuHint, BuildingMenuLabel, cursor_over_menu_roots,
    refresh_popup_button, spawn_building_menu,
};
use crate::ui::style;
use crate::ui::{UiFont, set_text_if_neq};

/// Состояние меню шахты и режима прокопки туннеля.
#[derive(Resource, Default)]
pub struct MineUi {
    pub target: Option<TilePos>,
    cursor: Vec2,
    fresh: bool,
    /// Режим прокопки: жёлтая подсветка допустимых соседей территории.
    pub placing_tunnel: bool,
}

impl MineUi {
    pub fn open(&mut self, target: TilePos, cursor: Vec2) {
        self.target = Some(target);
        self.cursor = cursor;
        self.fresh = true;
    }

    pub fn close(&mut self) {
        self.target = None;
        self.fresh = false;
    }

    pub fn cancel_tunnel_placement(&mut self) {
        self.placing_tunnel = false;
    }

    /// ESC: сначала закрывает режим прокопки, затем меню.
    pub fn handle_escape(&mut self) -> bool {
        if self.placing_tunnel {
            self.placing_tunnel = false;
            return true;
        }
        if self.target.is_some() {
            self.close();
            return true;
        }
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
enum MineMenuAction {
    ToggleEnter = 0,
    DigTunnel = 1,
}

impl MineMenuAction {
    fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::ToggleEnter),
            1 => Some(Self::DigTunnel),
            _ => None,
        }
    }
}

/// Маркер корня меню шахты.
#[derive(Component)]
struct MineMenuRoot;

struct MineMenuStatus {
    inside: bool,
}

fn mine_status(state: &GameState, target: TilePos) -> Option<MineMenuStatus> {
    if state.mode != GameMode::Player {
        return None;
    }
    let actor = state.controlled?;
    let world = state.world.as_ref()?;
    let entity = world.entities.get(actor)?;
    if !entity.kind.is_sentient() || entity.sleeping {
        return None;
    }
    if !world
        .object_at(target)
        .is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Mine))
    {
        return None;
    }
    let inside = mine::inside_mine(world, actor) == Some(target);
    if !inside {
        if entity.inside_building_kind(world).is_some() {
            return None;
        }
        if !actions::reachable(world, actor, target) {
            return None;
        }
    }
    Some(MineMenuStatus { inside })
}

pub struct MineMenuPlugin;

impl Plugin for MineMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MineUi>()
            .add_systems(
                Update,
                (reset_outside_mine, sync_mine_menu, refresh_mine_menu).chain(),
            )
            .add_observer(on_mine_menu_activated);
    }
}

/// Вне шахты режим прокопки и меню недоступны.
fn reset_outside_mine(state: Res<GameState>, mut ui: ResMut<MineUi>) {
    let inside = state
        .controlled
        .and_then(|actor| state.world.as_ref().and_then(|w| mine::inside_mine(w, actor)));
    if inside.is_none() {
        ui.cancel_tunnel_placement();
    }
    if state.mode != GameMode::Player {
        ui.cancel_tunnel_placement();
    }
}

fn sync_mine_menu(
    mut commands: Commands,
    mut ui: ResMut<MineUi>,
    state: Res<GameState>,
    font: Res<UiFont>,
    localization: Res<Localization>,
    windows: Query<&Window>,
    mouse: Res<ButtonInput<MouseButton>>,
    roots: Query<Entity, With<MineMenuRoot>>,
    root_nodes: Query<(&ComputedNode, &UiGlobalTransform), With<MineMenuRoot>>,
) {
    let Some(target) = ui.target else {
        for root in &roots {
            commands.entity(root).despawn();
        }
        return;
    };
    if mine_status(&state, target).is_none() {
        ui.close();
        for root in &roots {
            commands.entity(root).despawn();
        }
        return;
    }
    if ui.fresh {
        ui.fresh = false;
        for root in &roots {
            commands.entity(root).despawn();
        }
        let buttons = [
            (localization.get("ui.mine_enter.text"), MineMenuAction::ToggleEnter as u8),
            (localization.get("ui.mine_tunnel.text"), MineMenuAction::DigTunnel as u8),
        ];
        spawn_building_menu(
            &mut commands,
            &font,
            localization.get("building.mine.name"),
            &buttons,
            "",
            ui.cursor,
            windows.single().ok(),
            MineMenuRoot,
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
        ui.close();
        for root in &roots {
            commands.entity(root).despawn();
        }
    }
}

fn refresh_mine_menu(
    state: Res<GameState>,
    localization: Res<Localization>,
    ui: Res<MineUi>,
    mut buttons: Query<(&BuildingMenuButton, &mut BackgroundColor, &mut BorderColor, &Hovered)>,
    mut labels: Query<(&BuildingMenuLabel, &mut Text, &mut TextColor)>,
    mut hints: Query<&mut Text, (With<BuildingMenuHint>, Without<BuildingMenuLabel>)>,
) {
    let Some(target) = ui.target else {
        return;
    };
    let Some(status) = mine_status(&state, target) else {
        return;
    };
    for (button, mut background, mut border, hovered) in &mut buttons {
        let Some(action) = MineMenuAction::from_id(button.0) else {
            continue;
        };
        let enabled = match action {
            MineMenuAction::ToggleEnter => true,
            MineMenuAction::DigTunnel => status.inside,
        };
        refresh_popup_button(hovered, enabled, &mut background, &mut border);
    }
    for (label, text, mut color) in &mut labels {
        let Some(action) = MineMenuAction::from_id(label.0) else {
            continue;
        };
        let want = match action {
            MineMenuAction::ToggleEnter if status.inside => localization.get("ui.mine_exit.text"),
            MineMenuAction::ToggleEnter => localization.get("ui.mine_enter.text"),
            MineMenuAction::DigTunnel => localization.get("ui.mine_tunnel.text"),
        };
        set_text_if_neq(text, want);
        let want_color = if action == MineMenuAction::DigTunnel && !status.inside {
            style::TEXT_DIM
        } else {
            style::TEXT
        };
        if color.0 != want_color {
            color.0 = want_color;
        }
    }
    let hint = if status.inside {
        ""
    } else {
        localization.get("ui.mine_tunnel_inside_only.text")
    };
    for text in &mut hints {
        set_text_if_neq(text, hint);
    }
}

fn on_mine_menu_activated(
    activate: On<Activate>,
    buttons: Query<&BuildingMenuButton>,
    state: Res<GameState>,
    mut ui: ResMut<MineUi>,
    mut queue: ResMut<CommandQueueRes>,
) {
    if ui.target.is_none() {
        return;
    }
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(action) = MineMenuAction::from_id(button.0) else {
        return;
    };
    let Some(pos) = ui.target else {
        return;
    };
    let Some(status) = mine_status(&state, pos) else {
        ui.close();
        return;
    };
    match action {
        MineMenuAction::ToggleEnter => {
            queue.0.push(Command::PlayerUseMine { pos });
            ui.cancel_tunnel_placement();
            ui.close();
        }
        MineMenuAction::DigTunnel if status.inside => {
            ui.close();
            ui.placing_tunnel = true;
        }
        MineMenuAction::DigTunnel => {}
    }
}
