//! Творческое меню (клавиша I): плавающий виджет с плитками всех предметов.
//! Виджет не модальный и может одновременно висеть на экране с окнами
//! инспектора существ и построек. Shift+ЛКМ по плитке в режиме игрока
//! мгновенно кладёт полный стак в инвентарь захваченного существа; обычное
//! перетаскивание показывает призрак предмета и кладёт стек в слоты окон,
//! инвентаря/хотбара или бросает его в мир.
//!
//! Переназначаемая клавиша — бинд «Творческое меню».

use bevy::camera::Camera2d;
use bevy::input::mouse::{MouseButton, MouseWheel};
use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle, TextLayout};
use bevy::ui::{Overflow, RelativeCursorPosition, ScrollPosition};
use bevy::ui_widgets::{Activate, Button, TextInput};

use crate::app::input::cursor_world_tile;
use crate::app::settings::{ControlAction, Settings};
use crate::app::state::{CommandQueueRes, GameMode, GameState, WindowFocusState};
use crate::simulation::commands::Command;
use crate::simulation::crops::CropKind;
use crate::simulation::items::{Inventory, ItemKind, ItemStack, MISC_SLOTS, SlotRef};
use crate::ui::UiFont;
use crate::ui::bottom_panel::FitIcon;
use crate::ui::cursor_over_node;
use crate::ui::icons::UiIcons;
use crate::ui::inspector::{
    BuildingInspectorRoot, BuildingInspectorSlot, BuildingInspectorUi, InspectorRoot, InspectorSlot,
    InspectorUi, hovered_inspector_target, top_window_at,
};
use crate::ui::inventory::{DragGhost, GHOST_HALF, InvSlot, spawn_drag_ghost};
use crate::ui::pause_menu::BindingCapture;
use crate::ui::style;
use crate::ui::text_input_focused;
use crate::ui::tooltip::ItemNames;
use crate::ui::window::{
    CREATIVE_Z, FloatingWindow, WindowCloseButton, WindowDrag, WindowDragHandle, clamp_position,
    logical_node_size, node_position, set_node_position, spawn_title_bar, spawn_window_sized,
    ui_cursor, viewport_size,
};
use crate::ui::BlocksWorldInput;

pub struct CreativePlugin;

/// Системы творческого виджета: после них `clamp_floating_windows` держит
/// окно в границах экрана.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CreativeSystems;

impl Plugin for CreativePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CreativeUi>()
            .add_observer(on_close_activated)
            .add_systems(
                Update,
                (
                    toggle_creative,
                    sync_creative_widget,
                    scroll_creative_grid,
                    apply_creative_search,
                    creative_digit_pickup,
                    creative_drag,
                    update_creative_visuals,
                )
                    .chain()
                    .in_set(CreativeSystems),
            );
    }
}

/// Шаг прокрутки колесом, пикселей за щелчок колеса.
const SCROLL_STEP_PX: f32 = 50.0;

/// Клавиши 1–8: полный стак с плитки под курсором в слот хотбара.
const DIGIT_KEYS: [KeyCode; 8] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
];

/// Ширина окна творческого виджета: внутренняя область вмещает ряд из 8 плиток.
const CREATIVE_WIDTH: f32 = 430.0;
/// Доля высоты экрана, которую занимает окно при открытии.
const CREATIVE_HEIGHT_FRACTION: f32 = 0.79;

/// Состояние творческого виджета: окно, drag-состояние и очередь удаления.
#[derive(Resource, Default)]
pub struct CreativeUi {
    open: bool,
    root: Option<Entity>,
    drag: Option<CreativeDrag>,
    retired: Vec<Entity>,
}

impl CreativeUi {
    /// Открыт ли виджет (в том числе пока корень ещё не создан).
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Идёт ли перемещение окна или перетаскивание предмета.
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// ESC: сначала отменяет drag, затем закрывает виджет.
    pub fn handle_escape(&mut self) -> bool {
        if self.drag.is_some() {
            self.cancel_drag();
            return true;
        }
        if self.open {
            self.open = false;
            return true;
        }
        false
    }

    fn close(&mut self) {
        self.open = false;
        self.cancel_drag();
    }

    fn cancel_drag(&mut self) {
        if let Some(CreativeDrag::Item(item)) = self.drag.take() {
            self.retired.push(item.ghost);
        }
    }
}

/// Активное действие с творческим окном: перемещение окна или предмета.
enum CreativeDrag {
    Window(WindowDrag),
    Item(CreativeItemDrag),
}

/// Перетаскиваемый из творческого меню стек и его призрак.
struct CreativeItemDrag {
    stack: ItemStack,
    ghost: Entity,
}

/// Маркер корня окна творческого меню.
#[derive(Component)]
struct CreativeRoot;

// --- Раскладка: как в инвентаре ---
/// Сторона плитки.
const TILE_SIZE_PX: f32 = 44.0;
/// Квадрат иконки внутри плитки.
const ICON_BOX: f32 = 30.0;
/// Зазор между плитками и рядами.
const TILE_GAP: f32 = 6.0;
/// Плиток в ряду (как основных слотов инвентаря).
const TILES_PER_ROW: usize = 8;

/// Маркер плитки предмета: перетаскивание/Shift-клик даёт полный стак этого
/// стека (с тегом).
#[derive(Component)]
pub(crate) struct CreativeTile {
    pub(crate) stack: ItemStack,
}

/// Маркер плитки для подсветки наведения.
#[derive(Component)]
struct CreativeTileVisual;

/// Маркер прокручиваемого контейнера плиток.
#[derive(Component)]
struct CreativeScroll;

/// Поле поиска по названию предмета.
#[derive(Component)]
struct CreativeSearch;

/// Контейнер рядов плиток: содержимое пересобирается при смене фильтра.
#[derive(Component)]
struct CreativeRows {
    /// Фильтр, по которому собраны текущие ряды.
    applied: String,
}

/// Панель окна (корень): зона удаления перетаскиванием — стек, брошенный
/// над ней из инвентаря или инспектора, уничтожается (как в Minecraft).
#[derive(Component)]
pub(crate) struct CreativePanel;

/// Курсор над панелью творческого меню.
pub(crate) fn over_creative_panel(
    window: &Window,
    panels: &Query<(&ComputedNode, &UiGlobalTransform), With<CreativePanel>>,
    cursor: Vec2,
) -> bool {
    panels.iter().any(|(computed, transform)| {
        cursor_over_node(window, computed, transform, cursor)
    })
}

/// Тоггл окна по бинду «Творческое меню» (по умолчанию I). Пока фокус
/// в текстовом поле, идёт захват бинда или открыто модальное меню — не
/// срабатывает.
fn toggle_creative(
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<GameState>,
    mut creative: ResMut<CreativeUi>,
    settings: Res<Settings>,
    capture: Res<BindingCapture>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
) {
    if text_input_focused(&focus, &text_inputs) || capture.0.is_some() {
        return;
    }
    if state.active_menu.is_some() {
        return;
    }
    if !keys.just_pressed(settings.controls.key(ControlAction::CreativeMenu)) {
        return;
    }
    if creative.open {
        creative.close();
    } else {
        creative.open = true;
    }
}

/// Синхронизирует окно виджета с состоянием и модальными меню, спавнит и
/// сносит корень, дренирует удалённые сущности (призраки).
fn sync_creative_widget(
    mut commands: Commands,
    state: Res<GameState>,
    focus: Res<WindowFocusState>,
    mut creative: ResMut<CreativeUi>,
    font: Res<UiFont>,
    icons: Res<UiIcons>,
    names: Res<ItemNames>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
) {
    let world_missing = state.world.is_none() && !state.saving;
    let should_open = creative.open && state.active_menu.is_none() && !world_missing;
    if !should_open {
        creative.open = false;
        creative.cancel_drag();
        if let Some(root) = creative.root.take() {
            creative.retired.push(root);
        }
    } else {
        if !focus.focused {
            creative.cancel_drag();
        }
        if creative.root.is_none() {
            let (position, height) = if let Ok(window) = windows.single() {
                let viewport = viewport_size(window, &ui_scale);
                let height = (viewport.y * CREATIVE_HEIGHT_FRACTION).max(240.0);
                let position = clamp_position(
                    Vec2::new(
                        (viewport.x - CREATIVE_WIDTH) * 0.5,
                        (viewport.y - height) * 0.5,
                    ),
                    Vec2::new(CREATIVE_WIDTH, height),
                    viewport,
                );
                (position, height)
            } else {
                (Vec2::new(72.0, 72.0), 540.0)
            };
            let root = spawn_creative_window(&mut commands, &font, &icons, &names, position, height);
            creative.root = Some(root);
        }
    }
    for entity in creative.retired.drain(..) {
        commands.entity(entity).try_despawn();
    }
}

/// Строит плавающее окно творческого меню: заголовок с кнопкой закрытия,
/// поиск и прокручиваемую сетку плиток.
fn spawn_creative_window(
    commands: &mut Commands,
    font: &UiFont,
    icons: &UiIcons,
    names: &ItemNames,
    position: Vec2,
    height: f32,
) -> Entity {
    let root = spawn_window_sized(
        commands,
        position,
        CREATIVE_WIDTH,
        Val::Px(height),
        CREATIVE_Z,
    );
    commands
        .entity(root)
        .insert((CreativeRoot, CreativePanel));
    commands.entity(root).with_children(|panel| {
        spawn_title_bar(panel, root, font, "Творческое меню");
        // Строка поиска: плитки фильтруются по названию предмета.
        panel.spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::all(Val::Px(7.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(style::SLOT_RADIUS)),
                ..default()
            },
            BackgroundColor(style::SLOT_BACKGROUND),
            BorderColor::all(style::BORDER),
            EditableText::new(String::new()),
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
            CreativeSearch,
        ));
        panel
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(TILE_GAP),
                    margin: UiRect::top(Val::Px(4.0)),
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                ScrollPosition::default(),
                RelativeCursorPosition::default(),
                CreativeScroll,
                CreativeRows { applied: String::new() },
            ))
            .with_children(|rows| {
                spawn_filtered_rows(rows, "", font, icons, names);
            });
    });
    root
}

/// Прокрутка списка плиток колесом, пока курсор над списком. Bevy UI сам
/// колесо не крутит — смещение ведём вручную и зажимаем по размеру
/// содержимого, чтобы не уехать за конец списка.
fn scroll_creative_grid(
    creative: Res<CreativeUi>,
    mut wheel: MessageReader<MouseWheel>,
    mut scrolls: Query<(
        &ComputedNode,
        &mut ScrollPosition,
        &RelativeCursorPosition,
    ), With<CreativeScroll>>,
) {
    if !creative.is_open() {
        wheel.clear();
        return;
    }
    let delta: f32 = wheel.read().map(|e| e.y).sum();
    if delta == 0.0 {
        return;
    }
    let Ok((node, mut position, cursor)) = scrolls.single_mut() else {
        return;
    };
    if !cursor.cursor_over() {
        return;
    }
    // Прокрутка вверх (положительное колесо) уменьшает смещение вниз.
    let max = (node.content_size.y - node.size.y).max(0.0);
    position.0.y = (position.0.y - delta * SCROLL_STEP_PX).clamp(0.0, max);
}

/// Полные стеки для творческого меню: все виды предметов; универсальные
/// семена представлены по плитке на каждую сажаемую ими культуру.
fn creative_stacks() -> Vec<ItemStack> {
    let mut stacks = Vec::with_capacity(ItemKind::ALL.len() + 1);
    for kind in ItemKind::ALL {
        if kind == ItemKind::Seeds {
            for crop in CropKind::ALL {
                let (seed_kind, tag) = crop.seed_item();
                if seed_kind == ItemKind::Seeds {
                    stacks.push(ItemStack::tagged(seed_kind, tag, seed_kind.max_stack()));
                }
            }
        } else {
            stacks.push(ItemStack::new(kind, kind.max_stack()));
        }
    }
    stacks
}

/// Собирает ряды плиток по фильтру (подстрока названия, без учёта
/// регистра). Пустой фильтр — все предметы.
fn spawn_filtered_rows(
    rows: &mut ChildSpawnerCommands,
    filter: &str,
    font: &UiFont,
    icons: &UiIcons,
    names: &ItemNames,
) {
    let filter = filter.to_lowercase();
    // Названия в нижнем регистре кэшированы в `ItemNames`.
    let items: Vec<ItemStack> = creative_stacks()
        .into_iter()
        .filter(|stack| filter.is_empty() || names.lower_name(stack.kind).contains(&filter))
        .collect();
    for row_start in (0..items.len()).step_by(TILES_PER_ROW) {
        rows.spawn(Node {
            flex_direction: FlexDirection::Row,
            column_gap: Val::Px(TILE_GAP),
            ..default()
        })
        .with_children(|row| {
            for &stack in &items[row_start..(row_start + TILES_PER_ROW).min(items.len())] {
                spawn_tile(row, stack, font, icons);
            }
        });
    }
}

/// Пересобирает ряды плиток, когда текст поиска изменился.
fn apply_creative_search(
    mut commands: Commands,
    mut searches: Query<&mut EditableText, With<CreativeSearch>>,
    mut rows_containers: Query<(Entity, &mut CreativeRows, Option<&Children>)>,
    font: Res<UiFont>,
    icons: Res<UiIcons>,
    names: Res<ItemNames>,
) {
    let Ok(editable) = searches.single_mut() else {
        return;
    };
    let filter = editable.value().to_string();
    let Ok((entity, mut rows, children)) = rows_containers.single_mut() else {
        return;
    };
    if rows.applied == filter {
        return;
    }
    rows.applied = filter.clone();
    if let Some(children) = children {
        for child in children.iter() {
            commands.entity(child).despawn();
        }
    }
    commands.entity(entity).with_children(|rows| {
        spawn_filtered_rows(rows, &filter, &font, &icons, &names);
    });
}

/// Полный стак предмета с плитки под курсором в слот хотбара по цифре
/// 1–8 (творческий режим: прежнее содержимое слота заменяется). Пока
/// фокус в поле поиска, цифры принадлежат вводу текста.
fn creative_digit_pickup(
    keys: Res<ButtonInput<KeyCode>>,
    creative: Res<CreativeUi>,
    mut state: ResMut<GameState>,
    windows: Query<&Window>,
    tiles: Query<(&CreativeTile, &ComputedNode, &UiGlobalTransform)>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
) {
    if !creative.is_open() || creative.is_dragging() {
        return;
    }
    if text_input_focused(&focus, &text_inputs) {
        return;
    }
    let Some(digit) = DIGIT_KEYS.iter().position(|key| keys.just_pressed(*key)) else {
        return;
    };
    if digit >= MISC_SLOTS {
        return;
    }
    let Some(p) = state.controlled_mind_mut() else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Some((tile, _, _)) = tiles
        .iter()
        .find(|(_, computed, transform)| cursor_over_node(window, computed, transform, cursor))
    else {
        return;
    };
    p.inventory.items[digit] = Some(tile.stack);
}

/// Плитка предмета: как слот инспектора — скруглённая рамка, иконка и
/// счётчик размера максимального стака.
fn spawn_tile(
    row: &mut ChildSpawnerCommands,
    stack: ItemStack,
    font: &UiFont,
    icons: &UiIcons,
) {
    let kind = stack.kind;
    row.spawn((
        Button,
        Node {
            width: Val::Px(TILE_SIZE_PX),
            height: Val::Px(TILE_SIZE_PX),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(style::SLOT_RADIUS)),
            ..default()
        },
        BackgroundColor(style::SLOT_BACKGROUND),
        BorderColor::all(style::BORDER),
        Hovered::default(),
        CreativeTileVisual,
        CreativeTile { stack },
    ))
    .with_children(|tile| {
        tile.spawn((
            ImageNode::new(icons.item(kind).clone()),
            Node::default(),
        ))
        .insert(FitIcon { box_px: ICON_BOX });
        // Счётчик — предел стака предмета: у инструментов он 1, цифра
        // не показывается (как в инвентаре — счётчик только для >1).
        let max_stack = kind.max_stack();
        tile.spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(3.0),
                bottom: Val::Px(2.0),
                ..default()
            },
            Text::new(if max_stack > 1 {
                max_stack.to_string()
            } else {
                String::new()
            }),
            TextFont {
                font: font.0.clone().into(),
                font_size: 11.0.into(),
                ..default()
            },
            TextColor(style::TEXT),
        ));
    });
}

/// Ввод творческого окна: перемещение за заголовок, перетаскивание плиток
/// с призраком, Shift+клик — мгновенный стак в инвентарь захваченного
/// существа. Клики над окнами инспекторов (они выше по z) игнорируются.
#[allow(clippy::too_many_arguments)]
fn creative_drag(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<WindowFocusState>,
    mut state: ResMut<GameState>,
    mut creative: ResMut<CreativeUi>,
    mut queue: ResMut<CommandQueueRes>,
    icons: Res<UiIcons>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    (inspector, building): (Res<InspectorUi>, Res<BuildingInspectorUi>),
    queries: (
        Query<(&CreativeTile, &ComputedNode, &UiGlobalTransform)>,
        Query<(&ComputedNode, &UiGlobalTransform), With<CreativeRoot>>,
        Query<(&WindowDragHandle, &ComputedNode, &UiGlobalTransform)>,
        Query<(&WindowCloseButton, &ComputedNode, &UiGlobalTransform)>,
        Query<(&mut Node, &ComputedNode), (With<FloatingWindow>, Without<DragGhost>)>,
        Query<&mut Node, (With<DragGhost>, Without<FloatingWindow>)>,
        Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
        Query<(&InvSlot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&InspectorRoot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&InspectorSlot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&ComputedNode, &UiGlobalTransform), With<BuildingInspectorRoot>>,
        Query<(&BuildingInspectorSlot, &ComputedNode, &UiGlobalTransform)>,
    ),
) {
    let (
        tiles,
        roots,
        handles,
        close_buttons,
        mut root_nodes,
        mut ghosts,
        blockers,
        inv_slots,
        inspector_roots,
        inspector_slots,
        building_roots,
        building_slots,
    ) = queries;

    if !focus.focused {
        cancel_drag_now(&mut commands, &mut creative);
        return;
    }
    if !creative.is_open() {
        cancel_drag_now(&mut commands, &mut creative);
        return;
    }
    let Some(root) = creative.root else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor_window) = window.cursor_position() else {
        if mouse.just_released(MouseButton::Left) || mouse.just_released(MouseButton::Right) {
            cancel_drag_now(&mut commands, &mut creative);
        }
        return;
    };
    let cursor_ui = ui_cursor(window, &ui_scale).unwrap_or(cursor_window);
    let viewport = viewport_size(window, &ui_scale);

    if mouse.just_released(MouseButton::Right) {
        cancel_drag_now(&mut commands, &mut creative);
        return;
    }
    if mouse.just_released(MouseButton::Left) {
        if let Some(CreativeDrag::Item(item)) = creative.drag.take() {
            commands.entity(item.ghost).try_despawn();
            finish_creative_drag(
                &mut state,
                &mut queue,
                item,
                cursor_window,
                window,
                &cameras,
                &inv_slots,
                &inspector,
                &building,
                &inspector_roots,
                &inspector_slots,
                &building_roots,
                &building_slots,
                &blockers,
            );
        }
        return;
    }
    if creative.drag.is_some() && !mouse.pressed(MouseButton::Left) {
        cancel_drag_now(&mut commands, &mut creative);
        return;
    }

    if let Some(drag) = creative.drag.as_ref() {
        match drag {
            CreativeDrag::Window(drag) => {
                if let Ok((node, computed)) = root_nodes.get_mut(drag.root) {
                    let size = logical_node_size(computed, window, &ui_scale);
                    let position = clamp_position(cursor_ui - drag.offset, size, viewport);
                    set_node_position(node, position);
                }
            }
            CreativeDrag::Item(item) => {
                if let Ok(mut node) = ghosts.get_mut(item.ghost) {
                    let left = Val::Px(cursor_window.x - GHOST_HALF);
                    let top = Val::Px(cursor_window.y - GHOST_HALF);
                    if node.left != left {
                        node.left = left;
                    }
                    if node.top != top {
                        node.top = top;
                    }
                }
            }
        }
        return;
    }

    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    // Окна инспекторов лежат выше творческого виджета и забирают клик.
    if top_window_at(&inspector, cursor_window, window, &inspector_roots).is_some()
        || building
            .top_window_at(cursor_window, window, &building_roots)
            .is_some()
    {
        return;
    }
    let Ok((computed, transform)) = roots.get(root) else {
        return;
    };
    if !cursor_over_node(window, computed, transform, cursor_window) {
        return;
    }
    let on_close = close_buttons.iter().any(|(button, computed, transform)| {
        button.root == root && cursor_over_node(window, computed, transform, cursor_window)
    });
    if on_close {
        return;
    }
    // Заголовок — область перемещения окна.
    let on_handle = handles.iter().any(|(handle, computed, transform)| {
        handle.root == root && cursor_over_node(window, computed, transform, cursor_window)
    });
    if on_handle {
        let offset = root_nodes
            .get(root)
            .map(|(node, _)| cursor_ui - node_position(node))
            .unwrap_or(Vec2::ZERO);
        creative.drag = Some(CreativeDrag::Window(WindowDrag { root, offset }));
        return;
    }
    // Плитка под курсором.
    let Some((tile, _, _)) = tiles
        .iter()
        .find(|(_, computed, transform)| cursor_over_node(window, computed, transform, cursor_window))
    else {
        return;
    };
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if shift && state.mode == GameMode::Player {
        if let Some(p) = state.controlled_mind_mut() {
            p.inventory.add_stack(tile.stack);
        }
        return;
    }
    let ghost = spawn_drag_ghost(&mut commands, &icons, cursor_window, tile.stack.kind);
    creative.drag = Some(CreativeDrag::Item(CreativeItemDrag {
        stack: tile.stack,
        ghost,
    }));
}

/// Завершает перетаскивание из творческого меню: слоты инвентаря/хотбара
/// игрока, слоты окон инспекторов, иначе над миром — бросок стека.
#[allow(clippy::too_many_arguments)]
fn finish_creative_drag(
    state: &mut GameState,
    queue: &mut CommandQueueRes,
    item: CreativeItemDrag,
    cursor_window: Vec2,
    window: &Window,
    cameras: &Query<(&Camera, &Transform), With<Camera2d>>,
    inv_slots: &Query<(&InvSlot, &ComputedNode, &UiGlobalTransform)>,
    inspector: &InspectorUi,
    building: &BuildingInspectorUi,
    inspector_roots: &Query<(&InspectorRoot, &ComputedNode, &UiGlobalTransform)>,
    inspector_slots: &Query<(&InspectorSlot, &ComputedNode, &UiGlobalTransform)>,
    building_roots: &Query<(&ComputedNode, &UiGlobalTransform), With<BuildingInspectorRoot>>,
    building_slots: &Query<(&BuildingInspectorSlot, &ComputedNode, &UiGlobalTransform)>,
    blockers: &Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
) {
    if state.mode == GameMode::Player {
        let target = inv_slots
            .iter()
            .find(|(_, computed, transform)| {
                cursor_over_node(window, computed, transform, cursor_window)
            })
            .map(|(slot, _, _)| SlotRef {
                area: slot.area,
                index: slot.index,
            });
        if let Some(slot) = target
            && let Some(p) = state.controlled_mind_mut()
        {
            place_creative_inventory(&mut p.inventory, slot, item.stack);
            return;
        }
    }
    if let Some(target) = hovered_inspector_target(
        inspector,
        building,
        cursor_window,
        window,
        inspector_roots,
        inspector_slots,
        building_roots,
        building_slots,
    ) {
        queue.0.push(Command::CreativePlaceItem {
            target: target.slot_address(),
            stack: item.stack,
        });
        return;
    }
    if over_visible_blocker(window, blockers, cursor_window) {
        return;
    }
    if let Some(world) = state.world.as_ref()
        && let Some(tile) = cursor_world_tile(window, cameras, Some(world))
    {
        queue.0.push(Command::PlayerDropStack {
            pos: tile,
            stack: item.stack,
        });
    }
}

/// Кладёт стек из творческого меню в конкретный слот инвентаря игрока:
/// пустой занимает, одинаковый доливает до предела, другой заменяет.
fn place_creative_inventory(inventory: &mut Inventory, slot: SlotRef, stack: ItemStack) {
    if slot.index >= slot.area.slots_count() || !Inventory::accepts(stack.kind, slot.area, slot.index) {
        return;
    }
    let want = match inventory.get(slot) {
        Some(existing) if existing.kind == stack.kind && existing.tag == stack.tag => {
            let free = stack.kind.max_stack().saturating_sub(existing.count);
            let add = free.min(stack.count);
            if add == 0 {
                return;
            }
            ItemStack {
                count: existing.count + add,
                ..existing
            }
        }
        _ => stack,
    };
    if let Some(cell) = inventory.area_mut(slot.area).get_mut(slot.index) {
        *cell = Some(want);
    }
}

fn cancel_drag_now(commands: &mut Commands, creative: &mut CreativeUi) {
    if let Some(CreativeDrag::Item(item)) = creative.drag.take() {
        commands.entity(item.ghost).try_despawn();
    }
}

fn over_visible_blocker(
    window: &Window,
    blockers: &Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    cursor: Vec2,
) -> bool {
    blockers.iter().any(|(computed, transform, visibility)| {
        *visibility != Visibility::Hidden && cursor_over_node(window, computed, transform, cursor)
    })
}

/// Подсветка наведения на плитках творческого меню.
fn update_creative_visuals(
    mut tiles: Query<(&Hovered, &mut BackgroundColor, &mut BorderColor), With<CreativeTileVisual>>,
) {
    for (hovered, mut background, mut border) in &mut tiles {
        let hovered = hovered.get();
        let want_bg = if hovered {
            style::SLOT_HOVER
        } else {
            style::SLOT_BACKGROUND
        };
        if background.0 != want_bg {
            background.0 = want_bg;
        }
        let want_border = BorderColor::all(if hovered {
            style::SLOT_BORDER_HOVER
        } else {
            style::BORDER
        });
        if *border != want_border {
            *border = want_border;
        }
    }
}

/// Клик по кнопке «×» закрывает творческий виджет.
fn on_close_activated(
    activate: On<Activate>,
    buttons: Query<&WindowCloseButton>,
    mut creative: ResMut<CreativeUi>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if creative.root == Some(button.root) {
        creative.close();
    }
}
