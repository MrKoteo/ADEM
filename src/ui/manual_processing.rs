//! Виджет ручной формовки (`manual_processing`): холст 5×5, клик по клетке
//! переключает её состояние, слот результата показывает предмет по узору.

use bevy::input::mouse::MouseButton;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::app::localization::Localization;
use crate::app::state::{CommandQueueRes, GameMode, GameState, WindowFocusState};
use crate::simulation::commands::Command;
use crate::simulation::crafts::ManualProcessingMaterial;
use crate::simulation::items::{ItemKind, ItemStack};
use crate::ui::icons::UiIcons;
use crate::ui::widgets::slot::{ItemSlotCount, paint_item_slot, spawn_item_slot};
use crate::ui::window::{
    FloatingWindow, WINDOW_Z_BASE, WindowCloseButton, WindowDrag, WindowDragHandle,
    drag_window_with_pointer, initial_position, spawn_title_bar, spawn_window, ui_cursor,
    viewport_size,
};
use crate::ui::{CraftBookRes, UiFont};

const GRID_SIDE: usize = 5;
const CELL_SIZE: f32 = 48.0;
const OUTPUT_SCALE: f32 = 1.5;
const MANUAL_WIDTH: f32 = 366.0;
const MANUAL_HEIGHT: f32 = 322.0;

/// Состояние виджета ручной формовки.
#[derive(Resource, Default, Debug)]
pub struct ManualProcessingUi {
    pub open: bool,
    pub slot: Option<usize>,
    pub material: Option<ManualProcessingMaterial>,
    pub cells: [bool; 25],
    pub(crate) window_drag: Option<WindowDrag>,
}

impl ManualProcessingUi {
    /// Открывает чистое полотно для заготовки в слоте хотбара.
    pub fn open_for(&mut self, slot: usize, material: ManualProcessingMaterial) {
        self.open = true;
        self.slot = Some(slot);
        self.material = Some(material);
        self.cells = [false; 25];
        self.window_drag = None;
    }

    /// Закрывает окно.
    pub fn close(&mut self) {
        self.open = false;
        self.slot = None;
        self.material = None;
        self.window_drag = None;
    }
}

#[derive(Component)]
pub(crate) struct ManualProcessingRoot;

#[derive(Component)]
struct ManualCell {
    index: usize,
}

#[derive(Component)]
pub(crate) struct ManualOutputSlot;

pub struct ManualProcessingPlugin;

impl Plugin for ManualProcessingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ManualProcessingUi>()
            .add_observer(on_manual_cell_activated)
            .add_observer(on_manual_output_activated)
            .add_observer(on_manual_close)
            .add_systems(
                Update,
                (
                    sync_manual_window,
                    drag_manual_window,
                    refresh_manual_processing,
                )
                    .chain(),
            );
    }
}

fn sync_manual_window(
    mut commands: Commands,
    mut ui: ResMut<ManualProcessingUi>,
    state: Res<GameState>,
    font: Res<UiFont>,
    localization: Res<Localization>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    roots: Query<Entity, With<ManualProcessingRoot>>,
) {
    if ui.open {
        let valid = state.mode == GameMode::Player
            && ui.slot.is_some_and(|slot| {
                let Some(mind) = state.controlled_mind() else {
                    return false;
                };
                mind.selected_slot.min(crate::simulation::MISC_SLOTS - 1) == slot
                    && mind
                        .inventory
                        .items
                        .get(slot)
                        .copied()
                        .flatten()
                        .is_some_and(|stack| stack.kind == ItemKind::MoldBlank)
            });
        if !valid {
            ui.close();
        }
    }
    if ui.open {
        if roots.is_empty() {
            let size = Vec2::new(MANUAL_WIDTH, MANUAL_HEIGHT);
            let position = if let Ok(window) = windows.single() {
                let viewport = viewport_size(window, &ui_scale);
                let cursor = ui_cursor(window, &ui_scale).unwrap_or(viewport * 0.5);
                initial_position(cursor, size, viewport)
            } else {
                Vec2::new(72.0, 72.0)
            };
            spawn_manual_window(&mut commands, &font, &localization, position);
        }
    } else {
        for entity in &roots {
            commands.entity(entity).try_despawn();
        }
        ui.window_drag = None;
    }
}

fn spawn_manual_window(
    commands: &mut Commands,
    font: &UiFont,
    loc: &Localization,
    position: Vec2,
) -> Entity {
    let root = spawn_window(commands, position, MANUAL_WIDTH, WINDOW_Z_BASE);
    commands.entity(root).insert(ManualProcessingRoot);
    commands.entity(root).with_children(|panel| {
        spawn_title_bar(panel, root, font, loc.get("ui.manual_processing_title.text"));
        panel
            .spawn(Node {
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(16.0),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|row| {
                row.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                })
                .with_children(|grid| {
                    for y in 0..GRID_SIDE {
                        grid.spawn(Node {
                            flex_direction: FlexDirection::Row,
                            ..default()
                        })
                        .with_children(|grid_row| {
                            for x in 0..GRID_SIDE {
                                spawn_cell(grid_row, y * GRID_SIDE + x);
                            }
                        });
                    }
                });
                spawn_item_slot::<ManualOutputSlot>(
                    row,
                    font,
                    ManualOutputSlot,
                    OUTPUT_SCALE,
                    "",
                );
            });
    });
    root
}

fn spawn_cell(row: &mut ChildSpawnerCommands, index: usize) {
    row.spawn((
        Button,
        Node {
            width: Val::Px(CELL_SIZE),
            height: Val::Px(CELL_SIZE),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        BackgroundColor(Color::NONE),
        Hovered::default(),
        ManualCell { index },
    ))
    .with_children(|cell| {
        cell.spawn((
            ImageNode::default(),
            Node {
                width: Val::Px(CELL_SIZE),
                height: Val::Px(CELL_SIZE),
                ..default()
            },
        ));
    });
}

fn on_manual_close(
    activate: On<Activate>,
    buttons: Query<&WindowCloseButton>,
    roots: Query<(), With<ManualProcessingRoot>>,
    mut ui: ResMut<ManualProcessingUi>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    if roots.contains(button.root) {
        ui.close();
    }
}

fn drag_manual_window(
    mouse: Res<ButtonInput<MouseButton>>,
    focus: Res<WindowFocusState>,
    mut ui: ResMut<ManualProcessingUi>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    roots: Query<Entity, With<ManualProcessingRoot>>,
    queries: (
        Query<(&WindowDragHandle, &ComputedNode, &UiGlobalTransform)>,
        Query<(&mut Node, &ComputedNode), With<FloatingWindow>>,
    ),
) {
    let (handles, mut root_nodes) = queries;
    if !ui.open || !focus.focused {
        ui.window_drag = None;
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        ui.window_drag = None;
        return;
    };
    let Ok(root) = roots.single() else {
        return;
    };
    drag_window_with_pointer(
        &mouse,
        window,
        &ui_scale,
        cursor,
        root,
        &mut ui.window_drag,
        &handles,
        &mut root_nodes,
    );
}

fn refresh_manual_processing(
    mut commands: Commands,
    ui: Res<ManualProcessingUi>,
    book: Res<CraftBookRes>,
    icons: Res<UiIcons>,
    cells: Query<(&ManualCell, &Children)>,
    outputs: Query<&Children, With<ManualOutputSlot>>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut Text, With<ItemSlotCount>>,
    mut scratch: Local<String>,
) {
    if !ui.open {
        return;
    }
    let Some(material) = ui.material else {
        return;
    };
    for (cell, children) in &cells {
        let touched = ui.cells.get(cell.index).copied().unwrap_or(false);
        let want = icons.manual_processing_texture(material, touched).clone();
        for child in children.iter() {
            if let Ok(mut image) = images.get_mut(child)
                && image.image != want
            {
                image.image = want.clone();
            }
        }
    }
    let result = book
        .0
        .manual_processing_recipe(material, &ui.cells)
        .map(|recipe| recipe.result);
    let empty_icon = ImageNode::default().image;
    for children in &outputs {
        paint_item_slot(
            &mut commands,
            children,
            &mut images,
            &mut texts,
            &icons,
            result,
            &empty_icon,
            &mut scratch,
        );
    }
}

fn on_manual_cell_activated(
    activate: On<Activate>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut ui: ResMut<ManualProcessingUi>,
    cells: Query<&ManualCell>,
) {
    let Ok(cell) = cells.get(activate.entity) else {
        return;
    };
    if !ui.open
        || mouse.just_released(MouseButton::Right)
        || mouse.just_released(MouseButton::Middle)
    {
        return;
    }
    if let Some(value) = ui.cells.get_mut(cell.index) {
        *value = !*value;
    }
}

fn on_manual_output_activated(
    activate: On<Activate>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut ui: ResMut<ManualProcessingUi>,
    state: Res<GameState>,
    book: Res<CraftBookRes>,
    mut queue: ResMut<CommandQueueRes>,
    outputs: Query<(), With<ManualOutputSlot>>,
) {
    if !outputs.contains(activate.entity)
        || !ui.open
        || !mouse.just_released(MouseButton::Left)
    {
        return;
    }
    let Some(slot) = ui.slot else {
        return;
    };
    let Some(mind) = state.controlled_mind() else {
        return;
    };
    let Some(stack) = mind.inventory.items.get(slot).copied().flatten() else {
        return;
    };
    let Some(material) = ManualProcessingMaterial::from_blank_item(stack.kind) else {
        return;
    };
    let Some(result) = book
        .0
        .manual_processing_recipe(material, &ui.cells)
        .map(|recipe| recipe.result)
    else {
        return;
    };
    let mut probe = mind.inventory;
    probe.items[slot] = (stack.count > 1).then_some(ItemStack {
        count: stack.count - 1,
        ..stack
    });
    if probe.add_stack(result) != 0 {
        return;
    }
    queue.0.push(Command::PlayerManualProcessing {
        slot: slot as u8,
        pattern: ui.cells,
    });
    ui.close();
}
