//! Центрированное меню генерации мира: размер, seed и архетип ландшафта.
//! Открывается плиткой нижней панели редактора; подтверждение запускает
//! фоновую перегенерацию мира через `request_world_with_archetype`.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, TextCursorStyle, TextLayout};
use bevy::ui::{Outline, Pressed};
use bevy::ui_widgets::{Activate, Button, TextInput};

use crate::app::generation::{WorldGeneration, request_world_with_archetype};
use crate::app::localization::Localization;
use crate::app::state::{ClockRes, GameMode, GameState, MenuKind};
use crate::simulation::WorldSize;
use crate::simulation::generation::height::MapArchetype;
use crate::ui::UiFont;
use crate::ui::bottom_panel::PanelMenuState;
use crate::ui::window::MODAL_Z;
use crate::ui::{BlocksWorldInput, set_text_if_neq, style};

/// Состояние меню генерации и выбранный в черновике архетип.
#[derive(Resource, Default)]
pub struct GenerationMenuUi {
    pub open: bool,
    archetype: Option<MapArchetype>,
}

impl GenerationMenuUi {
    /// Закрыть меню (ESC или кнопка «Назад»).
    pub fn close(&mut self) {
        self.open = false;
    }
}

/// Кнопка меню генерации.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GenerationButton {
    Archetype,
    Confirm,
    Back,
}

/// Маркер корня меню.
#[derive(Component)]
pub(crate) struct GenerationMenuRoot;

/// Поля ввода размера и seed.
#[derive(Component)]
pub(crate) struct GenerationSizeInput;

#[derive(Component)]
pub(crate) struct GenerationSeedInput;

/// Текст на кнопке-переключателе ландшафта.
#[derive(Component)]
pub(crate) struct GenerationArchetypeLabel;

pub struct GenerationMenuPlugin;

impl Plugin for GenerationMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GenerationMenuUi>()
            .add_systems(
                Update,
                (
                    sync_generation_menu,
                    refresh_generation_menu,
                    update_generation_buttons,
                ),
            )
            .add_observer(on_generation_button_activated);
    }
}

/// Создаёт или сносит окно меню по флагу `GenerationMenuUi::open`.
fn sync_generation_menu(
    mut commands: Commands,
    mut state: ResMut<GameState>,
    generation: Res<WorldGeneration>,
    font: Res<UiFont>,
    localization: Res<Localization>,
    mut menu: ResMut<GenerationMenuUi>,
    mut panel_menu: ResMut<PanelMenuState>,
    mut was_open: Local<bool>,
    roots: Query<Entity, With<GenerationMenuRoot>>,
) {
    let blocked = state
        .active_menu
        .is_some_and(|kind| kind != MenuKind::Generation);
    if state.mode != GameMode::Observer || blocked {
        menu.open = false;
    }
    let now_open = menu.open;
    if *was_open && !now_open {
        panel_menu.open = None;
        state.selected_tool = None;
    }
    *was_open = now_open;
    if !menu.open {
        if state.active_menu == Some(MenuKind::Generation) {
            state.active_menu = None;
        }
        for root in &roots {
            commands.entity(root).despawn();
        }
        return;
    }
    if state.active_menu.is_none() {
        state.active_menu = Some(MenuKind::Generation);
    }
    if !roots.is_empty() {
        return;
    }
    let params = generation.pending_params(&state);
    menu.archetype = params.archetype;
    spawn_generation_menu(
        &mut commands,
        font.as_ref(),
        localization.as_ref(),
        params.size,
        params.seed,
        menu.archetype,
    );
}

/// Список архетипов для кнопки-переключателя: пангея → континенты →
/// архипелаг → случайный.
fn next_archetype(current: Option<MapArchetype>) -> Option<MapArchetype> {
    match current {
        None => Some(MapArchetype::ALL[0]),
        Some(current) => {
            let index = MapArchetype::ALL.iter().position(|kind| *kind == current);
            index.and_then(|index| MapArchetype::ALL.get(index + 1).copied())
        }
    }
}

fn archetype_key(archetype: Option<MapArchetype>) -> &'static str {
    match archetype {
        Some(archetype) => match archetype.id() {
            "pangaea" => "ui.landscape_pangaea.text",
            "continents" => "ui.landscape_continents.text",
            _ => "ui.landscape_archipelago.text",
        },
        None => "ui.landscape_random.text",
    }
}

/// Спавнит окно по центру экрана.
fn spawn_generation_menu(
    commands: &mut Commands,
    font: &UiFont,
    loc: &Localization,
    size: WorldSize,
    seed: u64,
    archetype: Option<MapArchetype>,
) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(style::OVERLAY),
            GlobalZIndex(MODAL_Z),
            BlocksWorldInput,
            GenerationMenuRoot,
        ))
        .with_children(|overlay| {
            overlay
                .spawn((
                    Node {
                        width: Val::Px(460.0),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: Val::Px(12.0),
                        padding: UiRect::all(Val::Px(18.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(style::WINDOW_RADIUS)),
                        ..default()
                    },
                    BackgroundColor(style::BACKGROUND),
                    BorderColor::all(style::BORDER),
                ))
                .with_children(|panel| {
                    panel.spawn((
                        Text::new(loc.get("ui.generation_title.text")),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 22.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT),
                    ));
                    spawn_input_row(
                        panel,
                        font,
                        loc.get("ui.generation_size.text"),
                        size.tiles().to_string(),
                        5,
                        GenerationSizeInput,
                    );
                    spawn_input_row(
                        panel,
                        font,
                        loc.get("ui.generation_seed.text"),
                        seed.to_string(),
                        20,
                        GenerationSeedInput,
                    );
                    spawn_archetype_row(panel, font, loc, archetype);
                    spawn_menu_button(
                        panel,
                        font,
                        loc.get("ui.generation_apply.text"),
                        GenerationButton::Confirm,
                        style::GREEN,
                    );
                    spawn_menu_button(
                        panel,
                        font,
                        loc.get("ui.back.text"),
                        GenerationButton::Back,
                        style::TEXT,
                    );
                });
        });
}

/// Строка «подпись + поле ввода».
fn spawn_input_row<M: Component>(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    label: &str,
    value: String,
    max_characters: usize,
    marker: M,
) {
    panel
        .spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
           ..default()
        })
        .with_children(|row| {
            row.spawn((
                Text::new(label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));
            let mut editable = EditableText::new(value);
            editable.max_characters = Some(max_characters);
            row.spawn((
                Node {
                    width: Val::Px(190.0),
                    padding: UiRect::all(Val::Px(7.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(style::SURFACE),
                BorderColor::from(style::BORDER),
                editable,
                EditableTextFilter::new(|c| c.is_ascii_digit()),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                TabIndex(0),
                TextInput,
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 14.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                marker,
            ));
        });
}

/// Строка выбора ландшафта: кнопка-переключатель.
fn spawn_archetype_row(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    loc: &Localization,
    archetype: Option<MapArchetype>,
) {
    panel
        .spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                Text::new(loc.get("ui.generation_landscape.text")),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));
            row.spawn((
                Button,
                Node {
                    width: Val::Px(190.0),
                    height: Val::Px(34.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(style::SURFACE),
                BorderColor::all(style::BORDER),
                Hovered::default(),
                GenerationButton::Archetype,
            ))
            .with_children(|button| {
                button.spawn((
                    Text::new(loc.get(archetype_key(archetype))),
                    TextFont {
                        font: font.0.clone().into(),
                        font_size: 14.0.into(),
                        ..default()
                    },
                    TextColor(style::TEXT),
                    GenerationArchetypeLabel,
                ));
            });
        });
}

/// Кнопка меню генерации.
fn spawn_menu_button(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    text: &str,
    action: GenerationButton,
    color: Color,
) {
    panel
        .spawn((
            Button,
            Node {
                width: Val::Px(320.0),
                height: Val::Px(40.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(style::SURFACE),
            BorderColor::all(style::BORDER),
            Outline::new(Val::Px(2.0), Val::Px(0.0), Color::NONE),
            Hovered::default(),
            action,
        ))
        .with_children(|button| {
            button.spawn((
                Text::new(text),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 16.0.into(),
                    ..default()
                },
                TextColor(color),
            ));
        });
}

/// Обновляет подпись выбранного ландшафта и состояние полей при смене языка.
fn refresh_generation_menu(
    menu: Res<GenerationMenuUi>,
    localization: Res<Localization>,
    mut labels: Query<&mut Text, With<GenerationArchetypeLabel>>,
) {
    if !menu.open {
        return;
    }
    let text = localization.get(archetype_key(menu.archetype));
    for label in &mut labels {
        set_text_if_neq(label, text);
    }
}

/// Подсветка кнопок меню генерации.
fn update_generation_buttons(
    mut buttons: Query<
        (
            &GenerationButton,
            &Hovered,
            Has<Pressed>,
            &mut BackgroundColor,
            &mut BorderColor,
            &mut Outline,
        ),
        With<Button>,
    >,
) {
    for (_, hovered, pressed, mut background, mut border, mut outline) in &mut buttons {
        let want_bg = if pressed {
            style::SURFACE_ACTIVE
        } else if hovered.get() {
            style::SURFACE_HOVER
        } else {
            style::SURFACE
        };
        if background.0 != want_bg {
            background.0 = want_bg;
        }
        let want_border = BorderColor::all(if pressed {
            style::SURFACE_ACTIVE
        } else {
            style::BORDER
        });
        if *border != want_border {
            *border = want_border;
        }
        let want_outline = if hovered.get() {
            style::SURFACE_ACTIVE
        } else {
            Color::NONE
        };
        if outline.color != want_outline {
            outline.color = want_outline;
        }
    }
}

/// Обработка кликов по кнопкам меню.
fn on_generation_button_activated(
    activate: On<Activate>,
    buttons: Query<&GenerationButton>,
    mut menu: ResMut<GenerationMenuUi>,
    mut state: ResMut<GameState>,
    mut generation: ResMut<WorldGeneration>,
    clock: Res<ClockRes>,
    inputs: Query<(&EditableText, Option<&GenerationSizeInput>, Option<&GenerationSeedInput>)>,
) {
    let Ok(action) = buttons.get(activate.entity) else {
        return;
    };
    match action {
        GenerationButton::Archetype => {
            menu.archetype = next_archetype(menu.archetype);
        }
        GenerationButton::Back => {
            menu.open = false;
            if state.active_menu == Some(MenuKind::Generation) {
                state.active_menu = None;
            }
        }
        GenerationButton::Confirm => {
            let current = generation.pending_params(&state);
            let mut size_text = String::new();
            let mut seed_text = String::new();
            for (editable, size, seed) in &inputs {
                let value = editable.value().to_string();
                if size.is_some() {
                    size_text = value.trim().to_string();
                } else if seed.is_some() {
                    seed_text = value.trim().to_string();
                }
            }
            let size = size_text
                .parse::<u32>()
                .map(WorldSize::new)
                .unwrap_or(current.size);
            let seed = seed_text.parse::<u64>().unwrap_or(current.seed);
            request_world_with_archetype(
                &mut state,
                &mut generation,
                size,
                seed,
                menu.archetype,
                clock.0.tick,
            );
            menu.open = false;
            if state.active_menu == Some(MenuKind::Generation) {
                state.active_menu = None;
            }
        }
    }
}
