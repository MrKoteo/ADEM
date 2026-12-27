//! Общий билдер всплывающего меню постройки: панель у курсора, кнопки
//! действий с подписями, строка-подсказка и проверка клика мимо.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{ActivateOnPress, Button};

use crate::ui::style;
use crate::ui::window::HUT_MENU_Z;
use crate::ui::{BlocksWorldInput, UiFont, cursor_over_node};

const PANEL_WIDTH: f32 = 230.0;
const ROW_HEIGHT: f32 = 40.0;
const OFFSET: f32 = 12.0;

/// Корень всплывающего меню постройки.
#[derive(Component)]
pub struct BuildingMenuRoot;

/// Кнопка меню с числовым id действия.
#[derive(Component, Clone, Copy)]
pub struct BuildingMenuButton(pub u8);

/// Подпись кнопки меню (id действия).
#[derive(Component, Clone, Copy)]
pub struct BuildingMenuLabel(pub u8);

/// Строка-подсказка под кнопками.
#[derive(Component)]
pub struct BuildingMenuHint;

/// Спавнит панель меню постройки рядом с курсором в пределах окна.
/// `marker` — маркер конкретного меню (шалаш/шахта) для его синхронизации.
pub fn spawn_building_menu(
    commands: &mut Commands,
    font: &UiFont,
    title: &str,
    buttons: &[(&str, u8)],
    hint: &str,
    cursor: Vec2,
    window: Option<&Window>,
    marker: impl Bundle,
) -> Entity {
    let panel_height = 44.0 + buttons.len() as f32 * ROW_HEIGHT + 28.0;
    let (max_x, max_y) = window
        .map(|window| {
            (
                (window.width() - PANEL_WIDTH).max(0.0),
                (window.height() - panel_height).max(0.0),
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
            BuildingMenuRoot,
            marker,
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(title),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));
            for &(label, id) in buttons {
                root.spawn((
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
                    Hovered::default(),
                    BuildingMenuButton(id),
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
                        BuildingMenuLabel(id),
                    ));
                });
            }
            root.spawn((
                Text::new(hint),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 12.0.into(),
                    ..default()
                },
                TextColor(style::YELLOW),
                BuildingMenuHint,
            ));
        })
        .id()
}

/// Обновляет визуал кнопки меню по наведению и доступности.
pub fn refresh_popup_button(
    hovered: &Hovered,
    enabled: bool,
    background: &mut BackgroundColor,
    border: &mut BorderColor,
) {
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

/// Курсор над любым корнем меню с указанным маркером.
pub fn cursor_over_menu_roots<M: Component>(
    window: &Window,
    roots: &Query<(&ComputedNode, &UiGlobalTransform), With<M>>,
    cursor: Vec2,
) -> bool {
    roots
        .iter()
        .any(|(computed, transform)| cursor_over_node(window, computed, transform, cursor))
}
