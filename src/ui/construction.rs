//! Меню строительства (бинд «Меню строительства», по умолчанию C).
//! Работает только в режиме игрока: выбор постройки из списка, после чего
//! ПКМ по карте ставит команду строительства — симуляция сама спишет
//! плату и проверит тайл. Пока постройка выбрана, рендер рисует на курсоре
//! голограмму (см. `rendering`), зелёную на допустимом тайле и красную на
//! недопустимом, а окно меню скрывается — место установки ищется без меню
//! посреди экрана. ESC или C снимают выбор (окно снова видно); если же
//! постройка уже размещалась, строительство прекращается целиком — выбор
//! снимается и окно закрывается. Повторные нажатия закрывают меню.

use bevy::input_focus::InputFocus;
use bevy::picking::hover::Hovered;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button, TextInput};

use crate::app::input::cursor_world_tile;
use crate::app::localization::Localization;
use crate::app::settings::{ControlAction, Settings};
use crate::app::state::{CommandQueueRes, GameMode, GameState};
use crate::simulation::commands::Command;
use crate::simulation::items::ItemKind;
use crate::simulation::objects::{
    BuildingKind, ObjectKind, build_cost, missing_build_materials,
};
use crate::ui::UiFont;
use crate::ui::bottom_panel::FitIcon;
use crate::ui::icons::UiIcons;
use crate::ui::pause_menu::BindingCapture;
use crate::ui::style;
use crate::ui::text_input_focused;
use crate::ui::tooltip::{ItemNames, TOOLTIP_OFFSET};
use crate::ui::{BlocksWorldInput, UiDragBlockers};

pub struct ConstructionPlugin;

impl Plugin for ConstructionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ConstructionUi>()
            .add_systems(
                Update,
                (
                    toggle_construction,
                    // Закрытие по смене режима — до ввода размещения,
                    // чтобы выбор не пережил выход из режима игрока.
                    close_on_mode_change,
                    update_panel_visibility,
                    construction_place_input,
                    refresh_entries,
                    update_missing_tooltip,
                )
                    .chain(),
            )
            .add_observer(on_entry_activated);
    }
}

/// Состояние меню строительства: открыто ли окно и какая постройка
/// выбрана (голограмма и клик по карте работают только с выбором).
#[derive(Resource, Default, Debug)]
pub struct ConstructionUi {
    pub open: bool,
    pub selected: Option<BuildingKind>,
    /// Была ли поставлена хотя бы одна постройка с момента выбора.
    pub placed: bool,
}

impl ConstructionUi {
    /// Выбрана ли постройка в открытом меню: ПКМ по карте в режиме игрока
    /// строит, а не подбирает предметы и яблоки. Читается вводом
    /// (`app/input.rs`).
    pub(crate) fn building_selected(&self) -> bool {
        self.open && self.selected.is_some()
    }

    /// C/ESC при выбранной постройке. Если постройка уже размещалась,
    /// строительство прекращается целиком: выбор снят, окно закрыто —
    /// возвращает `true` (корни окна нужно снести). Иначе снимается только
    /// выбор, и окно снова показывает список (false).
    pub(crate) fn cancel_selection(&mut self) -> bool {
        self.selected = None;
        if self.placed {
            self.open = false;
            self.placed = false;
            true
        } else {
            false
        }
    }
}

/// Маркер корня окна и его тултипа (сносятся целиком при закрытии).
/// Виден ESC-цепочке пауз-меню.
#[derive(Component)]
pub(crate) struct ConstructionRoot;

/// Маркер панели со списком построек. При выбранной постройке панель
/// скрывается (`Visibility::Hidden`): голограмма показывает место
/// установки без меню посреди экрана. Скрытая панель не перехватывает и
/// клики по карте — `cursor_over_ui` пропускает скрытые узлы.
#[derive(Component)]
struct ConstructionPanel;

/// Строка постройки в меню.
#[derive(Component)]
struct BuildEntry(BuildingKind);

/// Всплывающая подсказка о нехватке материалов у наведённой строки.
/// Хранит показанный набор, чтобы не пересоздавать узлы без изменений.
#[derive(Component, PartialEq, Eq)]
struct MissingTooltip {
    kind: BuildingKind,
    missing: Vec<(ItemKind, u32)>,
}

/// Тогл окна по бинду. Как окно инвентаря: модальные меню (пауза,
/// технологии) перекрывают, захват бинда и текстовый ввод отключают тогл.
fn toggle_construction(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    mut construction: ResMut<ConstructionUi>,
    state: Res<GameState>,
    capture: Res<BindingCapture>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
    font: Res<UiFont>,
    icons: Res<UiIcons>,
    names: Res<ItemNames>,
    localization: Res<Localization>,
    roots: Query<Entity, With<ConstructionRoot>>,
) {
    if text_input_focused(&focus, &text_inputs) || capture.0.is_some() || state.active_menu.is_some()
    {
        return;
    }
    if !keys.just_pressed(settings.controls.key(ControlAction::ConstructionMenu)) {
        return;
    }
    // Меню строительства — инструмент игрока: в наблюдателе не открывается.
    if state.mode != GameMode::Player || state.controlled_mind().is_none() {
        return;
    }

    // Повторный бинд при выбранной постройке — отмена строительства.
    // Если постройка уже размещалась, окно закрывается; иначе только
    // сбрасывается выбор, и окно снова видно (узлы не пересоздаются).
    if construction.open && construction.selected.is_some() {
        if construction.cancel_selection() {
            for e in &roots {
                commands.entity(e).despawn();
            }
        }
        return;
    }

    construction.open = !construction.open;
    construction.selected = None;
    construction.placed = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if construction.open {
        spawn_window(&mut commands, &font, &icons, &names, &localization);
    }
}

/// Уход из режима игрока (парковка существа) закрывает меню: без существа
/// строить нечем, а висящее окно вводило бы в заблуждение.
fn close_on_mode_change(
    mut commands: Commands,
    state: Res<GameState>,
    mut construction: ResMut<ConstructionUi>,
    roots: Query<Entity, With<ConstructionRoot>>,
) {
    if !construction.open {
        return;
    }
    if state.mode == GameMode::Player && state.controlled_mind().is_some() {
        return;
    }
    construction.open = false;
    construction.selected = None;
    construction.placed = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
}

/// Скрывает панель меню при выбранной постройке и возвращает её, когда
/// выбор снят (ESC/C или повторный клик). Состояние `open` не меняется:
/// голограмма и ПКМ-строительство продолжают работать.
fn update_panel_visibility(
    construction: Res<ConstructionUi>,
    mut panels: Query<&mut Visibility, With<ConstructionPanel>>,
) {
    if !construction.open {
        return;
    }
    let want = if construction.selected.is_some() {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };
    for mut visibility in &mut panels {
        if *visibility != want {
            *visibility = want;
        }
    }
}

/// Окно меню: заголовок, подсказка и список построек с ценами.
/// Полноэкранный wrapper — для центрирования; `BlocksWorldInput` стоит
/// только на панели, карта за пределами окна кликается.
fn spawn_window(
    commands: &mut Commands,
    font: &UiFont,
    icons: &UiIcons,
    names: &ItemNames,
    loc: &Localization,
) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                bottom: Val::Px(0.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            ConstructionRoot,
        ))
        .with_children(|overlay| {
            overlay
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(8.0),
                        padding: UiRect::all(Val::Px(16.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(style::BACKGROUND),
                    BorderColor::from(style::BORDER),
                    BlocksWorldInput,
                    ConstructionPanel,
                ))
                .with_children(|panel| {
                    panel.spawn((
                        Text::new(loc.get("ui.construction_title.text")),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 20.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT),
                    ));
                    panel.spawn((
                        Text::new(loc.get("ui.construction_hint.text")),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 11.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT_DIM),
                    ));
                    // В меню только постройки с назначенной ценой: станции
                    // появятся, когда будут их крафты (пока ставятся
                    // редактором).
                    for kind in BuildingKind::ALL {
                        if build_cost(kind).is_some() {
                            spawn_entry(panel, kind, font, icons, names, loc);
                        }
                    }
                });
        });
}

/// Строка постройки: иконка, название, цена. Клик выбирает/снимает выбор.
fn spawn_entry(
    panel: &mut ChildSpawnerCommands,
    kind: BuildingKind,
    font: &UiFont,
    icons: &UiIcons,
    names: &ItemNames,
    loc: &Localization,
) {
    let name = loc.get(building_key(kind));
    let price = match build_cost(kind) {
        Some(cost) => cost
            .iter()
            .map(|&(item, count)| format!("{} × {}", count, names.name(item)))
            .collect::<Vec<_>>()
            .join(", "),
        None => String::new(),
    };
    panel
        .spawn((
            Button,
            Node {
                width: Val::Px(360.0),
                height: Val::Px(48.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(10.0),
                padding: UiRect::horizontal(Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(style::SURFACE),
            BorderColor::all(style::BORDER),
            Hovered::default(),
            BuildEntry(kind),
        ))
        .with_children(|row| {
            row.spawn((
                ImageNode::new(icons.object(ObjectKind::Building(kind)).clone()),
                Node::default(),
            ))
                .insert(FitIcon { box_px: 32.0 });
            row.spawn((
                Text::new(name),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));
            row.spawn((
                Text::new(price),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 13.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
            ));
        });
}

/// Ключ локализации названия постройки: меню строительства, станции,
/// инспекторы и тултипы нижней панели показывают одно название.
pub(crate) fn building_key(kind: BuildingKind) -> &'static str {
    match kind {
        BuildingKind::Campfire => "building.campfire.name",
        BuildingKind::Workshop => "building.workshop.name",
        BuildingKind::Furnace => "building.furnace.name",
        BuildingKind::Barrel => "building.barrel.name",
        BuildingKind::BlastFurnace => "building.blast_furnace.name",
        BuildingKind::Storage => "building.storage.name",
        BuildingKind::SmithingTable => "building.smithing_table.name",
        BuildingKind::Hut => "building.hut.name",
        BuildingKind::Mine => "building.mine.name",
    }
}

/// Клик по строке: выбор постройки или снятие выбора повторным кликом.
fn on_entry_activated(
    activate: On<Activate>,
    entries: Query<&BuildEntry>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut construction: ResMut<ConstructionUi>,
) {
    let Ok(entry) = entries.get(activate.entity) else {
        return;
    };
    // Активация приходит на клик любой кнопкой; выбор — только ЛКМ.
    if mouse.just_released(MouseButton::Right) || mouse.just_released(MouseButton::Middle) {
        return;
    }
    construction.placed = false;
    construction.selected = if construction.selected == Some(entry.0) {
        None
    } else {
        Some(entry.0)
    };
}

/// ПКМ по карте с выбранной постройкой — команда строительства: по нажатию
/// и затем при смене тайла под курсором, пока ПКМ зажата (как инструменты
/// редактора). Всё остальное — плату, тайл, радиус — проверяет симуляция.
fn construction_place_input(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window>,
    state: Res<GameState>,
    mut construction: ResMut<ConstructionUi>,
    mut queue: ResMut<CommandQueueRes>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    ui_drag: UiDragBlockers,
    mut drag: Local<Option<crate::simulation::TilePos>>,
) {
    if !mouse.pressed(MouseButton::Right) || ui_drag.is_dragging() {
        *drag = None;
        return;
    }
    let Some(kind) = construction.selected else {
        *drag = None;
        return;
    };
    if !construction.open || state.mode != GameMode::Player || state.paused {
        *drag = None;
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    if crate::ui::cursor_over_ui(window, &blockers) {
        *drag = None;
        return;
    }
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let Some(tile) = cursor_world_tile(window, &cameras, Some(world)) else {
        return;
    };
    // Ставим по нажатию и при смене тайла под курсором.
    if *drag == Some(tile) {
        return;
    }
    queue.0.push(Command::PlayerBuild { pos: tile, kind });
    construction.placed = true;
    *drag = Some(tile);
}

/// Подсветка выбранной строки постройки. Строк пересчитываются за кадр
/// единицы, поэтому проверка идёт всегда, без фильтров по изменениям.
fn refresh_entries(
    construction: Res<ConstructionUi>,
    mut entries: Query<(&BuildEntry, &mut BorderColor, &mut BackgroundColor)>,
) {
    for (entry, mut border, mut bg) in &mut entries {
        let selected = construction.selected == Some(entry.0);
        let want_border = BorderColor::all(if selected {
            style::SURFACE_ACTIVE
        } else {
            style::BORDER
        });
        if *border != want_border {
            *border = want_border;
        }
        let want_bg = if selected {
            style::SURFACE_ACTIVE
        } else {
            style::SURFACE
        };
        if bg.0 != want_bg {
            bg.0 = want_bg;
        }
    }
}

/// Показывает у наведённой строки, каких материалов не хватает для
/// постройки: подпись «Не хватает:» красным и список обычным цветом.
/// Если материалов достаточно, строка не наведена или меню скрыто,
/// тултипа нет. Он следует за курсором и не перехватывает ввод.
fn update_missing_tooltip(
    mut commands: Commands,
    windows: Query<&Window>,
    construction: Res<ConstructionUi>,
    state: Res<GameState>,
    names: Res<ItemNames>,
    localization: Res<Localization>,
    font: Res<UiFont>,
    entries: Query<(&BuildEntry, &Hovered)>,
    mut tooltips: Query<(Entity, &MissingTooltip, &mut Node)>,
) {
    let hovered = if construction.open && construction.selected.is_none() {
        entries
            .iter()
            .find_map(|(entry, hovered)| hovered.get().then_some(entry.0))
    } else {
        None
    };
    let missing = hovered
        .zip(state.controlled_mind())
        .map(|(kind, mind)| (kind, missing_build_materials(kind, &mind.inventory)))
        .filter(|(_, missing)| !missing.is_empty());
    let cursor = windows
        .single()
        .ok()
        .and_then(|window| window.cursor_position());
    let (Some((kind, missing)), Some(cursor)) = (missing, cursor) else {
        for (entity, _, _) in &mut tooltips {
            commands.entity(entity).despawn();
        }
        return;
    };
    let left = cursor.x + TOOLTIP_OFFSET;
    let top = cursor.y + TOOLTIP_OFFSET;

    let mut current = false;
    if let Some((_, shown, mut node)) = tooltips.iter_mut().next()
        && shown.kind == kind && shown.missing == missing
    {
        node.left = Val::Px(left);
        node.top = Val::Px(top);
        current = true;
    }
    if current {
        return;
    }

    for (entity, _, _) in &mut tooltips {
        commands.entity(entity).despawn();
    }
    let list = missing
        .iter()
        .map(|&(item, count)| format!("{} × {}", count, names.name(item)))
        .collect::<Vec<_>>()
        .join(", ");
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(left),
                top: Val::Px(top),
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(4.0),
                padding: UiRect::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(style::BACKGROUND),
            BorderColor::all(style::BORDER),
            Pickable::IGNORE,
            GlobalZIndex(i32::MAX - 1),
            ConstructionRoot,
            MissingTooltip { kind, missing },
        ))
        .with_children(|tip| {
            tip.spawn((
                Text::new(localization.get("ui.construction_missing.text")),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 13.0.into(),
                    ..default()
                },
                TextColor(style::RED),
            ));
            tip.spawn((
                Text::new(list),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 13.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));
        });
}
