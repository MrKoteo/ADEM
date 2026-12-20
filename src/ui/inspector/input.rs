//! Ввод окон инспектора: перемещение за любую свободную часть фона,
//! фокус по клику и перетаскивание стеков внутри инвентаря существа.

use bevy::input::mouse::MouseButton;
use bevy::prelude::*;

use crate::app::state::{CommandQueueRes, GameMode, GameState, WindowFocusState};
use crate::simulation::commands::{Command, SlotAddress};
use crate::ui::creative::{CreativePanel, over_creative_panel};
use crate::ui::icons::UiIcons;
use crate::ui::inventory::{DragGhost, GHOST_HALF, spawn_drag_ghost};
use crate::ui::window::{
    FloatingWindow, WindowCloseButton, WindowDrag, WindowDragHandle, clamp_position,
    logical_node_size, node_position, set_node_position, ui_cursor, viewport_size,
};
use crate::ui::{BlocksWorldInput, cursor_over_node};

use super::layout::InspectorRoleButton;
use super::{
    BuildingInspectorRoot, BuildingInspectorSlot, BuildingInspectorUi, InspectorDrag,
    InspectorItemTarget, InspectorRoot, InspectorSlot, InspectorUi, ItemDrag,
    hovered_inspector_target, stack_at, top_window_at,
};

/// Обрабатывает перемещение окна, смену активного окна и перетаскивание
/// предметов. Все хит-тесты ведутся по верхнему окну под курсором, чтобы
/// клики не проходили сквозь перекрывающие окна.
pub(crate) fn inspector_input(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    focus: Res<WindowFocusState>,
    state: Res<GameState>,
    mut inspector: ResMut<InspectorUi>,
    building: Res<BuildingInspectorUi>,
    mut queue: ResMut<CommandQueueRes>,
    icons: Res<UiIcons>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    queries: (
        Query<(&InspectorSlot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&InspectorRoot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&mut Node, &ComputedNode), (With<FloatingWindow>, Without<DragGhost>)>,
        Query<(&WindowDragHandle, &ComputedNode, &UiGlobalTransform)>,
        Query<&mut Node, (With<DragGhost>, Without<FloatingWindow>)>,
        Query<(&InspectorRoleButton, &ComputedNode, &UiGlobalTransform)>,
        Query<(&WindowCloseButton, &ComputedNode, &UiGlobalTransform)>,
        Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
        Query<(&BuildingInspectorSlot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&ComputedNode, &UiGlobalTransform), With<BuildingInspectorRoot>>,
        Query<(&ComputedNode, &UiGlobalTransform), With<CreativePanel>>,
    ),
) {
    let (
        slots,
        roots,
        mut root_nodes,
        handles,
        mut ghosts,
        role_buttons,
        close_buttons,
        blockers,
        building_slots,
        building_roots,
        creative_panels,
    ) = queries;

    if !focus.focused
        || state.mode != GameMode::Observer
        || state.active_menu.is_some()
        || state.world.is_none()
    {
        inspector.cancel_drag();
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor_window) = window.cursor_position() else {
        if mouse.just_released(MouseButton::Left) || mouse.just_released(MouseButton::Right) {
            inspector.cancel_drag();
        }
        return;
    };
    let cursor_ui = ui_cursor(window, &ui_scale).unwrap_or(cursor_window);
    let viewport = viewport_size(window, &ui_scale);

    // Отмена/завершение — до старта (быстрый клик между кадрами).
    if mouse.just_released(MouseButton::Right) {
        inspector.cancel_drag();
        return;
    }
    if mouse.just_released(MouseButton::Left) {
        match inspector.drag.take() {
            Some(InspectorDrag::Window(_)) => {}
            Some(InspectorDrag::Item(item)) => {
                commands.entity(item.ghost).try_despawn();
                let target = hovered_inspector_target(
                    &inspector,
                    &building,
                    cursor_window,
                    window,
                    &roots,
                    &slots,
                    &building_roots,
                    &building_slots,
                );
                let over_inspector_window = roots.iter().any(|(_, computed, transform)| {
                    cursor_over_node(window, computed, transform, cursor_window)
                }) || building_roots.iter().any(|(computed, transform)| {
                    cursor_over_node(window, computed, transform, cursor_window)
                });
                let over_creative = !over_inspector_window
                    && over_creative_panel(window, &creative_panels, cursor_window);
                finish_item_drag(
                    &state,
                    &mut queue,
                    item,
                    target,
                    over_creative,
                    cursor_window,
                    window,
                    &blockers,
                );
            }
            None => {}
        }
        return;
    }
    // Кнопку отпустили, пока окно было не в фокусе.
    if inspector.is_dragging() && !mouse.pressed(MouseButton::Left) {
        inspector.cancel_drag();
        return;
    }

    // Активное действие: двигаем окно или призрак за курсором.
    if let Some(drag) = &inspector.drag {
        match drag {
            InspectorDrag::Window(drag) => {
                if let Ok((node, computed)) = root_nodes.get_mut(drag.root) {
                    let size = logical_node_size(computed, window, &ui_scale);
                    let position = clamp_position(cursor_ui - drag.offset, size, viewport);
                    set_node_position(node, position);
                }
            }
            InspectorDrag::Item(item) => {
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
    let Some((top_id, top_root)) = top_window_at(&inspector, cursor_window, window, &roots) else {
        return;
    };
    // Любой клик по окну поднимает его наверх.
    inspector.focus_root(top_root);

    // Заголовок: начинаем перемещение окна.
    let on_handle = handles.iter().any(|(handle, computed, transform)| {
        handle.root == top_root && cursor_over_node(window, computed, transform, cursor_window)
    });
    if on_handle {
        start_window_drag(&mut inspector, &root_nodes, top_root, cursor_ui);
        return;
    }

    // Кнопка «×»: без перетаскивания.
    let on_close = close_buttons.iter().any(|(button, computed, transform)| {
        button.root == top_root && cursor_over_node(window, computed, transform, cursor_window)
    });
    if on_close {
        return;
    }
    // Слот верхнего окна: берём стек «в руку» (призрак).
    let from = slots
        .iter()
        .find(|(slot, computed, transform)| {
            slot.owner == top_id && cursor_over_node(window, computed, transform, cursor_window)
        })
        .map(|(slot, _, _)| slot.slot_ref());
    if let Some(from) = from {
        if let Some(stack) = stack_at(&state, top_id, from) {
            let ghost = spawn_drag_ghost(&mut commands, &icons, cursor_window, stack.kind);
            inspector.drag = Some(InspectorDrag::Item(ItemDrag {
                owner: top_id,
                from,
                ghost,
            }));
        }
        return;
    }
    // Кнопка роли: без перетаскивания.
    let on_role = role_buttons.iter().any(|(button, computed, transform)| {
        button.id == top_id && cursor_over_node(window, computed, transform, cursor_window)
    });
    if on_role {
        return;
    }

    // Любая свободная часть фона окна тоже перемещает окно.
    start_window_drag(&mut inspector, &root_nodes, top_root, cursor_ui);
}

/// Начинает перемещение окна с сохранением смещения курсора относительно
/// его левого верхнего угла, чтобы окно не прыгало при захвате.
fn start_window_drag(
    inspector: &mut InspectorUi,
    root_nodes: &Query<(&mut Node, &ComputedNode), (With<FloatingWindow>, Without<DragGhost>)>,
    root: Entity,
    cursor_ui: Vec2,
) {
    let offset = root_nodes
        .get(root)
        .map(|(node, _)| cursor_ui - node_position(node))
        .unwrap_or(Vec2::ZERO);
    inspector.drag = Some(InspectorDrag::Window(WindowDrag { root, offset }));
}

/// Завершает перетаскивание предмета: перенос внутри инвентаря существа,
/// между окнами инспекторов, отмена над любым другим UI, выброс над миром.
fn finish_item_drag(
    state: &GameState,
    queue: &mut CommandQueueRes,
    item: ItemDrag,
    target: Option<InspectorItemTarget>,
    over_creative: bool,
    cursor_window: Vec2,
    window: &Window,
    blockers: &Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
) {
    if let Some(target) = target {
        let from = InspectorItemTarget::Entity {
            id: item.owner,
            slot: item.from,
        };
        if target == from {
            return;
        }
        // Существование источника проверяет симуляция, но не шлём заведомо
        // пустой перенос (стек могли забрать, пока его тащили).
        if stack_at(state, item.owner, item.from).is_none() {
            return;
        }
        match target {
            InspectorItemTarget::Entity { id, slot } if id == item.owner => {
                queue.0.push(Command::EntityMoveItem {
                    id,
                    from: item.from,
                    to: slot,
                });
            }
            _ => {
                queue.0.push(Command::TransferItem {
                    from: SlotAddress::Entity {
                        id: item.owner,
                        slot: item.from,
                    },
                    to: target.slot_address(),
                });
            }
        }
        return;
    }
    // Возврат в творческое меню: предмет удаляется из инвентаря существа.
    if over_creative {
        if stack_at(state, item.owner, item.from).is_some() {
            queue.0.push(Command::CreativeDiscardItem {
                from: SlotAddress::Entity {
                    id: item.owner,
                    slot: item.from,
                },
            });
        }
        return;
    }
    // Вне окон инспектора: над другим UI — отмена, над миром — выброс.
    if !over_visible_blocker(window, blockers, cursor_window)
        && state.world.is_some()
        && stack_at(state, item.owner, item.from).is_some()
    {
        queue.0.push(Command::EntityDropItem {
            id: item.owner,
            from: item.from,
        });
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
