//! Всплывающее меню шалаша: ПКМ по шалашу предлагает войти/выйти или
//! лечь спать. Пункт «Спать» недоступен, если усталость не выше порога
//! или в шалаше нет свободного места; подсказка объясняет причину.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ActivateOnPress, Button};

use crate::app::localization::Localization;
use crate::app::state::{CommandQueueRes, GameMode, GameState};
use crate::simulation::actions;
use crate::simulation::commands::Command;
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::TilePos;
use crate::ui::window::HUT_MENU_Z;
use crate::ui::{BlocksWorldInput, UiFont, set_text_if_neq};
use crate::ui::style;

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
pub enum HutMenuAction {
    /// Войти в шалаш или выйти из него.
    ToggleEnter,
    /// Лечь спать.
    Sleep,
}

/// Маркер корня всплывающего меню.
#[derive(Component)]
struct HutMenuRoot;

/// Кнопка меню с действием.
#[derive(Component, Clone, Copy)]
#[require(Hovered)]
struct HutMenuButton {
    action: HutMenuAction,
}

/// Подпись кнопки меню.
#[derive(Component)]
struct HutMenuLabel(HutMenuAction);

/// Строка-подсказка о недоступности сна.
#[derive(Component)]
struct HutMenuHint;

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
        spawn_menu(&mut commands, &font, &localization, menu.cursor, windows.single().ok());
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
    let over_menu = root_nodes.iter().any(|(computed, transform)| {
        crate::ui::cursor_over_node(window, computed, transform, cursor)
    });
    if !over_menu {
        menu.close();
        for root in &roots {
            commands.entity(root).despawn();
        }
    }
}

/// Спавнит всплывающую панель рядом с курсором в пределах окна.
fn spawn_menu(
    commands: &mut Commands,
    font: &UiFont,
    localization: &Localization,
    cursor: Vec2,
    window: Option<&Window>,
) {
    const PANEL_WIDTH: f32 = 230.0;
    const PANEL_HEIGHT: f32 = 150.0;
    const OFFSET: f32 = 12.0;
    let (max_x, max_y) = window
        .map(|window| {
            (
                (window.width() - PANEL_WIDTH).max(0.0),
                (window.height() - PANEL_HEIGHT).max(0.0),
            )
        })
        .unwrap_or((0.0, 0.0));
    let left = (cursor.x + OFFSET).clamp(0.0, max_x);
    let top = (cursor.y + OFFSET).clamp(0.0, max_y);

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(left),
                top: Val::Px(top),
                width: Val::Px(PANEL_WIDTH),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                padding: UiRect::all(Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..default()
            },
            BackgroundColor(style::WINDOW_BACKGROUND),
            BorderColor::all(style::WINDOW_BORDER),
            GlobalZIndex(HUT_MENU_Z),
            BlocksWorldInput,
            HutMenuRoot,
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(localization.get("building.hut.name")),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));
            spawn_menu_button(root, font, HutMenuAction::ToggleEnter, localization);
            spawn_menu_button(root, font, HutMenuAction::Sleep, localization);
            root.spawn((
                Text::new(String::new()),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 12.0.into(),
                    ..default()
                },
                TextColor(style::YELLOW),
                HutMenuHint,
            ));
        });
}

/// Кнопка пункта меню с начальной подписью.
fn spawn_menu_button(
    parent: &mut ChildSpawnerCommands,
    font: &UiFont,
    action: HutMenuAction,
    localization: &Localization,
) {
    let label = match action {
        HutMenuAction::ToggleEnter => localization.get("ui.hut_enter.text"),
        HutMenuAction::Sleep => localization.get("ui.hut_sleep.text"),
    };
    parent
        .spawn((
            Button,
            Node {
                width: Val::Percent(100.0),
                height: Val::Px(32.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(style::SURFACE),
            BorderColor::all(style::BORDER),
            ActivateOnPress,
            HutMenuButton { action },
        ))
        .with_children(|button| {
            button.spawn((
                Text::new(label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 14.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                HutMenuLabel(action),
            ));
        });
}

/// Обновляет подписи, доступность и подсказку по текущему состоянию мира.
fn refresh_hut_menu(
    state: Res<GameState>,
    localization: Res<Localization>,
    menu: Res<HutMenuUi>,
    mut buttons: Query<(&HutMenuButton, &mut BackgroundColor, &mut BorderColor, &Hovered)>,
    mut labels: Query<(&HutMenuLabel, &mut Text, &mut TextColor)>,
    mut hints: Query<&mut Text, (With<HutMenuHint>, Without<HutMenuLabel>)>,
) {
    let Some(target) = menu.target else {
        return;
    };
    let Some(status) = hut_status(&state, target) else {
        return;
    };
    for (button, mut background, mut border, hovered) in &mut buttons {
        let enabled = match button.action {
            HutMenuAction::ToggleEnter => true,
            HutMenuAction::Sleep => status.can_sleep,
        };
        let want_bg = if !enabled {
            style::SURFACE_DISABLED
        } else if hovered.get() {
            style::SURFACE_HOVER
        } else {
            style::SURFACE
        };
        if background.0 != want_bg {
            background.0 = want_bg;
        }
        let want_border = BorderColor::all(if hovered.get() && enabled {
            style::SURFACE_ACTIVE
        } else {
            style::BORDER
        });
        if *border != want_border {
            *border = want_border;
        }
    }
    for (label, text, mut color) in &mut labels {
        let want = match label.0 {
            HutMenuAction::ToggleEnter if status.inside => localization.get("ui.hut_exit.text"),
            HutMenuAction::ToggleEnter => localization.get("ui.hut_enter.text"),
            HutMenuAction::Sleep => localization.get("ui.hut_sleep.text"),
        };
        set_text_if_neq(text, want);
        let want_color = if label.0 == HutMenuAction::Sleep && !status.can_sleep {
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
    buttons: Query<&HutMenuButton>,
    state: Res<GameState>,
    mut menu: ResMut<HutMenuUi>,
    mut queue: ResMut<CommandQueueRes>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(pos) = menu.target else {
        return;
    };
    let Some(status) = hut_status(&state, pos) else {
        menu.close();
        return;
    };
    match button.action {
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
