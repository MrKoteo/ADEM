//! Виджет инвентаря тигля в руке: сетка 2×2 для сырой руды. Открывается
//! по ПКМ обожжённым тиглём; переносы с хотбаром игрока идут командами
//! симуляции `CrucibleMoveItem`.

use bevy::input::mouse::MouseButton;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::app::input::cursor_world_position;
use crate::app::localization::Localization;
use crate::app::state::{CommandQueueRes, GameMode, GameState, WindowFocusState};
use crate::simulation::commands::Command;
use crate::simulation::containers::SLOT_AREA_PLAYER_MISC;
use crate::simulation::items::{
    self, ItemKind, ItemStack, MISC_SLOTS, STORAGE_SLOT_MAX, STORAGE_SLOTS,
};
use crate::simulation::world::WorldPos;
use crate::ui::bottom_panel::{FitDone, FitIcon};
use crate::ui::hotbar::HotbarSlot;
use crate::ui::icons::UiIcons;
use crate::ui::inventory::{DragGhost, GHOST_HALF, ICON_BOX, SLOT_GAP, SLOT_SIZE};
use crate::ui::style;
use crate::ui::window::{
    FloatingWindow, WINDOW_Z_BASE, WindowCloseButton, WindowDrag, WindowDragHandle,
    drag_window_with_pointer, initial_position, spawn_title_bar, spawn_window, ui_cursor,
    viewport_size,
};
use crate::ui::{UiFont, cursor_over_node};

const CRUCIBLE_WIDTH: f32 = 164.0;
const CRUCIBLE_HEIGHT: f32 = 176.0;

/// Состояние виджета тигля в руке.
#[derive(Resource, Default, Debug)]
pub struct CrucibleUi {
    pub open: bool,
    /// Слот хотбара, в котором лежит открытый тигель.
    pub slot: Option<usize>,
    pub(crate) selected: Option<CrucibleAddress>,
    pub(crate) drag: Option<CrucibleDragState>,
    pub(crate) window_drag: Option<WindowDrag>,
}

impl CrucibleUi {
    /// Открывает окно для тигля в слоте хотбара.
    pub fn open_at(&mut self, slot: usize) {
        self.open = true;
        self.slot = Some(slot);
        self.selected = None;
        self.window_drag = None;
    }

    /// Закрывает окно.
    pub fn close(&mut self) {
        self.open = false;
        self.slot = None;
        self.selected = None;
        self.window_drag = None;
    }
}

/// Адрес слота в окне тигля: слот хотбара игрока или слот хранилища тигля.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CrucibleAddress {
    Player(usize),
    Storage(usize),
}

impl CrucibleAddress {
    fn encode(self) -> (u8, u8) {
        match self {
            Self::Player(index) => (SLOT_AREA_PLAYER_MISC, index as u8),
            Self::Storage(index) => (index as u8, 0),
        }
    }
}

#[derive(Debug)]
pub(crate) struct CrucibleDragState {
    pub(crate) from: CrucibleAddress,
    pub(crate) ghost: Entity,
}

#[derive(Component)]
pub(crate) struct CrucibleRoot;

#[derive(Component)]
pub(crate) struct CrucibleSlot {
    pub(crate) index: usize,
}

#[derive(Component)]
struct CrucibleSlotCount;

pub struct CruciblePlugin;

impl Plugin for CruciblePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CrucibleUi>()
            .add_observer(on_crucible_slot_activated)
            .add_observer(on_crucible_close)
            .add_systems(
                Update,
                (
                    sync_crucible_window,
                    refresh_crucible_slots,
                    crucible_drag,
                    crucible_digit_transfer,
                )
                    .chain(),
            );
    }
}

fn controlled_crucible_stack(state: &GameState, ui: &CrucibleUi) -> Option<ItemStack> {
    let slot = ui.slot?;
    let mind = state.controlled_mind()?;
    let stack = mind.inventory.items.get(slot).copied().flatten()?;
    (stack.kind == ItemKind::CrucibleFired).then_some(stack)
}

fn stack_at(state: &GameState, ui: &CrucibleUi, address: CrucibleAddress) -> Option<ItemStack> {
    match address {
        CrucibleAddress::Player(index) => state
            .controlled_mind()?
            .inventory
            .items
            .get(index)
            .copied()
            .flatten(),
        CrucibleAddress::Storage(index) => {
            let storage = controlled_crucible_stack(state, ui)?.storage()?;
            storage.get(index).map(|slot| slot.to_stack())
        }
    }
}

/// Проверяет валидность открытого окна и создаёт/сносит его корень.
fn sync_crucible_window(
    mut commands: Commands,
    mut ui: ResMut<CrucibleUi>,
    state: Res<GameState>,
    font: Res<UiFont>,
    localization: Res<Localization>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    roots: Query<Entity, With<CrucibleRoot>>,
) {
    if ui.open {
        let valid = state.mode == GameMode::Player
            && ui.slot.is_some_and(|slot| {
                let Some(mind) = state.controlled_mind() else {
                    return false;
                };
                mind.selected_slot.min(items::MISC_SLOTS - 1) == slot
                    && mind
                        .inventory
                        .items
                        .get(slot)
                        .copied()
                        .flatten()
                        .is_some_and(|stack| stack.kind == ItemKind::CrucibleFired)
            });
        if !valid {
            ui.close();
        }
    }
    if ui.open {
        if roots.is_empty() {
            let size = Vec2::new(CRUCIBLE_WIDTH, CRUCIBLE_HEIGHT);
            let position = if let Ok(window) = windows.single() {
                let viewport = viewport_size(window, &ui_scale);
                let cursor = ui_cursor(window, &ui_scale).unwrap_or(viewport * 0.5);
                initial_position(cursor, size, viewport)
            } else {
                Vec2::new(72.0, 72.0)
            };
            spawn_crucible_window(&mut commands, &font, &localization, position);
        }
    } else {
        for entity in &roots {
            commands.entity(entity).try_despawn();
        }
        ui.selected = None;
        ui.window_drag = None;
    }
}

fn spawn_crucible_window(
    commands: &mut Commands,
    font: &UiFont,
    loc: &Localization,
    position: Vec2,
) -> Entity {
    let root = spawn_window(commands, position, CRUCIBLE_WIDTH, WINDOW_Z_BASE);
    commands.entity(root).insert(CrucibleRoot);
    commands.entity(root).with_children(|panel| {
        spawn_title_bar(panel, root, font, loc.get("ui.crucible_title.text"));
        panel
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(SLOT_GAP),
                align_self: AlignSelf::Center,
                ..default()
            })
            .with_children(|grid| {
                for row in 0..2 {
                    grid.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(SLOT_GAP),
                        ..default()
                    })
                    .with_children(|row_node| {
                        for col in 0..2 {
                            spawn_crucible_slot(row_node, row * 2 + col, font);
                        }
                    });
                }
            });
    });
    root
}

fn spawn_crucible_slot(
    row: &mut ChildSpawnerCommands,
    index: usize,
    font: &UiFont,
) {
    row.spawn((
        Button,
        Node {
            width: Val::Px(SLOT_SIZE),
            height: Val::Px(SLOT_SIZE),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(style::SLOT_RADIUS)),
            ..default()
        },
        BackgroundColor(style::SLOT_BACKGROUND),
        BorderColor::all(style::BORDER),
        Hovered::default(),
        CrucibleSlot { index },
    ))
    .with_children(|slot| {
        slot.spawn((ImageNode::default(), Node::default()))
            .insert(FitIcon { box_px: ICON_BOX });
        slot.spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(3.0),
                bottom: Val::Px(2.0),
                ..default()
            },
            Text::new(String::new()),
            TextFont {
                font: font.0.clone().into(),
                font_size: 12.0.into(),
                ..default()
            },
            TextColor(style::TEXT),
            CrucibleSlotCount,
        ));
    });
}

fn on_crucible_close(
    activate: On<Activate>,
    buttons: Query<&WindowCloseButton>,
    roots: Query<(), With<CrucibleRoot>>,
    mut ui: ResMut<CrucibleUi>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if roots.contains(button.root) {
        ui.close();
    }
}

fn paint_crucible_slot(
    commands: &mut Commands,
    border: &mut Mut<BorderColor>,
    children: &Children,
    images: &mut Query<&mut ImageNode>,
    texts: &mut Query<&mut Text>,
    icons: &UiIcons,
    stack: Option<ItemStack>,
    selected: bool,
) {
    let want_border = BorderColor::all(if selected {
        style::SURFACE_ACTIVE
    } else {
        style::BORDER
    });
    if **border != want_border {
        **border = want_border;
    }
    for child in children.iter() {
        if let Ok(mut image) = images.get_mut(child) {
            let want_icon = stack
                .map(|stack| icons.item(stack.kind).clone())
                .unwrap_or_else(|| ImageNode::default().image);
            if image.image != want_icon {
                image.image = want_icon;
                commands.entity(child).remove::<FitDone>();
            }
        }
        if let Ok(mut text) = texts.get_mut(child) {
            let want_text = match stack {
                Some(stack) if stack.count > 1 => stack.count.to_string(),
                _ => String::new(),
            };
            if text.as_str() != want_text {
                **text = want_text;
            }
        }
    }
}

fn refresh_crucible_slots(
    mut commands: Commands,
    ui: Res<CrucibleUi>,
    state: Res<GameState>,
    icons: Res<UiIcons>,
    mut storage_slots: Query<(&CrucibleSlot, &mut BorderColor, &Children)>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut Text>,
) {
    if !ui.open {
        return;
    }
    let storage = controlled_crucible_stack(&state, &ui)
        .and_then(|stack| stack.storage())
        .unwrap_or_default();
    for (slot, mut border, children) in &mut storage_slots {
        let stack = storage.get(slot.index).map(|stored| stored.to_stack());
        let selected = ui.selected == Some(CrucibleAddress::Storage(slot.index));
        paint_crucible_slot(
            &mut commands,
            &mut border,
            children,
            &mut images,
            &mut texts,
            &icons,
            stack,
            selected,
        );
    }
}

fn on_crucible_slot_activated(
    activate: On<Activate>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut ui: ResMut<CrucibleUi>,
    mut queue: ResMut<CommandQueueRes>,
    state: Res<GameState>,
    storage_slots: Query<&CrucibleSlot>,
    hotbar_slots: Query<&HotbarSlot>,
) {
    if !ui.open {
        return;
    }
    let address = if let Ok(slot) = storage_slots.get(activate.entity) {
        CrucibleAddress::Storage(slot.index)
    } else if let Ok(slot) = hotbar_slots.get(activate.entity) {
        CrucibleAddress::Player(slot.index)
    } else {
        return;
    };
    let Some(crucible_slot) = ui.slot else {
        return;
    };
    let push_move = |queue: &mut CommandQueueRes, from: CrucibleAddress, to: CrucibleAddress, count: u8| {
        queue.0.push(Command::CrucibleMoveItem {
            crucible_slot: crucible_slot as u8,
            from: from.encode(),
            to: to.encode(),
            count,
        });
    };
    if mouse.just_released(MouseButton::Right) {
        if let Some(stack) = stack_at(&state, &ui, address) {
            let half = stack.count.div_ceil(2).min(u8::MAX as u32) as u8;
            if let Some(target) = opposite_target(
                &state,
                &ui,
                address,
                stack.kind,
                stack.tag,
                u32::from(half),
            ) {
                push_move(&mut queue, address, target, half);
                ui.selected = None;
            }
        }
        return;
    }
    if mouse.just_released(MouseButton::Middle) {
        return;
    }
    let shift_held = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if shift_held {
        if let Some(stack) = stack_at(&state, &ui, address)
            && let Some(target) = opposite_target(&state, &ui, address, stack.kind, stack.tag, stack.count)
        {
            push_move(&mut queue, address, target, 0);
            ui.selected = None;
        }
        return;
    }
    match ui.selected {
        Some(from) if from == address => ui.selected = None,
        Some(from) => {
            push_move(&mut queue, from, address, 0);
            ui.selected = None;
        }
        None => {
            if stack_at(&state, &ui, address).is_some() {
                ui.selected = Some(address);
            }
        }
    }
}

/// Быстрый перенос/половина: ищет подходящий слот на другой стороне окна.
fn opposite_target(
    state: &GameState,
    ui: &CrucibleUi,
    address: CrucibleAddress,
    kind: ItemKind,
    tag: Option<items::ItemTag>,
    count: u32,
) -> Option<CrucibleAddress> {
    let mind = state.controlled_mind()?;
    let crucible_slot = ui.slot?;
    match address {
        CrucibleAddress::Storage(_) => (0..MISC_SLOTS)
            .filter(|&index| index != crucible_slot)
            .find(|&index| match mind.inventory.items.get(index).copied().flatten() {
                None => true,
                Some(stack) => {
                    stack.kind == kind
                        && stack.tag == tag
                        && stack.count + count <= kind.max_stack()
                }
            })
            .map(CrucibleAddress::Player),
        CrucibleAddress::Player(_) => {
            if !kind.is_raw_ore() || tag.is_some() {
                return None;
            }
            let storage = controlled_crucible_stack(state, ui)
                .and_then(|stack| stack.storage())
                .unwrap_or_default();
            (0..STORAGE_SLOTS)
                .find(|&index| match storage.get(index) {
                    None => true,
                    Some(stored) => {
                        stored.kind == kind
                            && u32::from(stored.count) + count <= u32::from(STORAGE_SLOT_MAX)
                    }
                })
                .map(CrucibleAddress::Storage)
        }
    }
}

fn hovered_crucible_address(
    window: &Window,
    storage_slots: &Query<(&CrucibleSlot, &ComputedNode, &UiGlobalTransform)>,
    hotbar_slots: &Query<(&HotbarSlot, &ComputedNode, &UiGlobalTransform)>,
    cursor: Vec2,
) -> Option<CrucibleAddress> {
    if let Some((slot, ..)) = storage_slots
        .iter()
        .find(|(_, computed, transform)| cursor_over_node(window, computed, transform, cursor))
    {
        return Some(CrucibleAddress::Storage(slot.index));
    }
    hotbar_slots
        .iter()
        .find(|(_, computed, transform)| cursor_over_node(window, computed, transform, cursor))
        .map(|(slot, ..)| CrucibleAddress::Player(slot.index))
}

fn crucible_drag(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    focus: Res<WindowFocusState>,
    state: Res<GameState>,
    mut ui: ResMut<CrucibleUi>,
    mut queue: ResMut<CommandQueueRes>,
    icons: Res<UiIcons>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    roots: Query<Entity, With<CrucibleRoot>>,
    queries: (
        Query<(&CrucibleSlot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&HotbarSlot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&WindowDragHandle, &ComputedNode, &UiGlobalTransform)>,
        Query<(&mut Node, &ComputedNode), With<FloatingWindow>>,
        Query<(&ComputedNode, &UiGlobalTransform), With<CrucibleRoot>>,
        Query<&mut Node, (With<DragGhost>, Without<FloatingWindow>)>,
    ),
) {
    let (
        storage_slots,
        hotbar_slots,
        handles,
        mut root_nodes,
        root_panels,
        mut ghosts,
    ) = queries;
    if !ui.open || !focus.focused {
        if let Some(drag) = ui.drag.take() {
            commands.entity(drag.ghost).try_despawn();
        }
        ui.window_drag = None;
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        if (mouse.just_released(MouseButton::Left)
            || mouse.just_released(MouseButton::Right))
            && let Some(drag) = ui.drag.take()
        {
            commands.entity(drag.ghost).try_despawn();
        }
        ui.window_drag = None;
        return;
    };
    let Ok(root) = roots.single() else {
        return;
    };
    if drag_window_with_pointer(
        &mouse,
        window,
        &ui_scale,
        cursor,
        root,
        &mut ui.window_drag,
        &handles,
        &mut root_nodes,
    ) {
        if let Some(drag) = ui.drag.take() {
            commands.entity(drag.ghost).try_despawn();
        }
        return;
    }
    if mouse.just_released(MouseButton::Right) {
        if let Some(drag) = ui.drag.take() {
            commands.entity(drag.ghost).try_despawn();
        }
        return;
    }
    if mouse.just_released(MouseButton::Left) {
        if let Some(drag) = ui.drag.take() {
            commands.entity(drag.ghost).try_despawn();
            finish_crucible_drag(
                &state,
                &mut ui,
                &mut queue,
                drag,
                Some(cursor),
                window,
                &cameras,
                &storage_slots,
                &hotbar_slots,
                &root_panels,
                root,
            );
        }
        return;
    }
    if let Some(drag) = ui.drag.as_ref()
        && let Ok(mut node) = ghosts.get_mut(drag.ghost)
    {
        node.left = Val::Px(cursor.x - GHOST_HALF);
        node.top = Val::Px(cursor.y - GHOST_HALF);
    }
    if ui.drag.is_none()
        && mouse.just_pressed(MouseButton::Left)
        && let Some(from) = hovered_crucible_address(window, &storage_slots, &hotbar_slots, cursor)
        && let Some(stack) = stack_at(&state, &ui, from)
    {
        let ghost = commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(cursor.x - GHOST_HALF),
                    top: Val::Px(cursor.y - GHOST_HALF),
                    width: Val::Px(GHOST_HALF * 2.0),
                    height: Val::Px(GHOST_HALF * 2.0),
                    ..default()
                },
                ImageNode::new(icons.item(stack.kind).clone()),
                Pickable::IGNORE,
                GlobalZIndex(i32::MAX),
                DragGhost,
            ))
            .id();
        ui.drag = Some(CrucibleDragState { from, ghost });
    }
}

fn finish_crucible_drag(
    state: &GameState,
    ui: &mut CrucibleUi,
    queue: &mut CommandQueueRes,
    drag: CrucibleDragState,
    cursor: Option<Vec2>,
    window: &Window,
    cameras: &Query<(&Camera, &Transform), With<Camera2d>>,
    storage_slots: &Query<(&CrucibleSlot, &ComputedNode, &UiGlobalTransform)>,
    hotbar_slots: &Query<(&HotbarSlot, &ComputedNode, &UiGlobalTransform)>,
    root_panels: &Query<(&ComputedNode, &UiGlobalTransform), With<CrucibleRoot>>,
    root: Entity,
) {
    let Some(crucible_slot) = ui.slot else {
        return;
    };
    let hovered = cursor.and_then(|cursor| {
        hovered_crucible_address(window, storage_slots, hotbar_slots, cursor)
    });
    if hovered == Some(drag.from) {
        return;
    }
    if let Some(target) = hovered {
        queue.0.push(Command::CrucibleMoveItem {
            crucible_slot: crucible_slot as u8,
            from: drag.from.encode(),
            to: target.encode(),
            count: 0,
        });
        ui.selected = None;
        return;
    }
    let Some(cursor) = cursor else {
        return;
    };
    let over_panel = root_panels
        .get(root)
        .is_ok_and(|(computed, transform)| cursor_over_node(window, computed, transform, cursor));
    if over_panel {
        return;
    }
    let Some(target) = state
        .world
        .as_ref()
        .and_then(|world| cursor_world_position(window, cameras, world))
    else {
        return;
    };
    throw_crucible_drag(queue, state, ui, drag.from, target);
    ui.selected = None;
}

fn throw_crucible_drag(
    queue: &mut CommandQueueRes,
    state: &GameState,
    ui: &CrucibleUi,
    from: CrucibleAddress,
    target: WorldPos,
) {
    let Some(crucible_slot) = ui.slot else {
        return;
    };
    match from {
        CrucibleAddress::Player(index) => {
            queue.0.push(Command::PlayerThrowStack {
                target,
                slot: index as u8,
            });
        }
        CrucibleAddress::Storage(index) => {
            let Some(mind) = state.controlled_mind() else {
                return;
            };
            let Some(free) = (0..MISC_SLOTS)
                .filter(|&slot| slot != crucible_slot)
                .find(|&slot| mind.inventory.items.get(slot).copied().flatten().is_none())
            else {
                return;
            };
            queue.0.push(Command::CrucibleMoveItem {
                crucible_slot: crucible_slot as u8,
                from: CrucibleAddress::Storage(index).encode(),
                to: CrucibleAddress::Player(free).encode(),
                count: 0,
            });
            queue.0.push(Command::PlayerThrowStack {
                target,
                slot: free as u8,
            });
        }
    }
}

fn crucible_digit_transfer(
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<GameState>,
    mut ui: ResMut<CrucibleUi>,
    mut queue: ResMut<CommandQueueRes>,
    windows: Query<&Window>,
    storage_slots: Query<(&CrucibleSlot, &ComputedNode, &UiGlobalTransform)>,
) {
    if !ui.open {
        return;
    }
    let digit_keys = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
    ];
    let Some(digit) = digit_keys.iter().position(|key| keys.just_pressed(*key)) else {
        return;
    };
    if digit >= MISC_SLOTS || state.controlled_mind().is_none() {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Some((slot, ..)) = storage_slots
        .iter()
        .find(|(_, computed, transform)| cursor_over_node(window, computed, transform, cursor))
    else {
        return;
    };
    let target = CrucibleAddress::Storage(slot.index);
    let from = CrucibleAddress::Player(digit);
    let Some(crucible_slot) = ui.slot else {
        return;
    };
    let source = if stack_at(&state, &ui, from).is_some() {
        from
    } else if stack_at(&state, &ui, target).is_some() {
        target
    } else {
        return;
    };
    queue.0.push(Command::CrucibleMoveItem {
        crucible_slot: crucible_slot as u8,
        from: source.encode(),
        to: if source == from { target } else { from }.encode(),
        count: 0,
    });
    ui.selected = None;
}
