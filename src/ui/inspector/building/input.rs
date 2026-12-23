//! Ввод инспектора постройки: перемещение окна и перетаскивание предметов.

use super::*;

/// Стек в слоте контейнера (только чтение).
fn stack_at(state: &GameState, pos: TilePos, index: usize) -> Option<ItemStack> {
    containers::container_at(state.world.as_ref()?, pos)?.get(index)
}

/// Ввод окон построек: перемещение окна за свободную часть фона/заголовок,
/// перетаскивание стеков внутри контейнера, между окнами инспекторов и
/// отпускание вне окон для выброса. Клики над окнами существ (они выше по z)
/// игнорируются.
pub(crate) fn building_inspector_input(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    focus: Res<WindowFocusState>,
    state: Res<GameState>,
    mut ui: ResMut<BuildingInspectorUi>,
    inspector: Res<InspectorUi>,
    mut queue: ResMut<CommandQueueRes>,
    icons: Res<UiIcons>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    queries: (
        Query<(&BuildingInspectorSlot, &ComputedNode, &UiGlobalTransform)>,
        Query<(&ComputedNode, &UiGlobalTransform), With<BuildingInspectorRoot>>,
        Query<(&mut Node, &ComputedNode), (With<FloatingWindow>, Without<DragGhost>)>,
        Query<&mut Node, (With<DragGhost>, Without<FloatingWindow>)>,
        (
            Query<(&InspectorRoot, &ComputedNode, &UiGlobalTransform)>,
            Query<(&InspectorSlot, &ComputedNode, &UiGlobalTransform)>,
        ),
        (
            Query<(&WindowCloseButton, &ComputedNode, &UiGlobalTransform)>,
            Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
            Query<(&ComputedNode, &UiGlobalTransform), With<CreativePanel>>,
        ),
    ),
) {
    let (
        slots,
        roots,
        mut root_nodes,
        mut ghosts,
        (inspector_roots, inspector_slots),
        (close_buttons, blockers, creative_panels),
    ) = queries;

    if !focus.focused
        || state.mode != GameMode::Observer
        || state.active_menu.is_some()
        || state.world.is_none()
    {
        ui.cancel_drag();
        return;
    }
    if ui.entries.is_empty() && ui.drag.is_none() {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor_window) = window.cursor_position() else {
        if mouse.just_released(MouseButton::Left) || mouse.just_released(MouseButton::Right) {
            ui.cancel_drag();
        }
        return;
    };
    let cursor_ui = ui_cursor(window, &ui_scale).unwrap_or(cursor_window);
    let viewport = viewport_size(window, &ui_scale);

    // Отмена/завершение — до старта (быстрый клик между кадрами).
    if mouse.just_released(MouseButton::Right) {
        if let Some(BuildingDrag::Item(item)) = ui.drag.take() {
            commands.entity(item.ghost).try_despawn();
        }
        return;
    }
    if mouse.just_released(MouseButton::Left) {
        match ui.drag.take() {
            Some(BuildingDrag::Item(item)) => {
                commands.entity(item.ghost).try_despawn();
                let target = hovered_inspector_target(
                    &inspector,
                    &ui,
                    cursor_window,
                    window,
                    &inspector_roots,
                    &inspector_slots,
                    &roots,
                    &slots,
                );
                let over_inspector_window = inspector_roots.iter().any(
                    |(_, computed, transform)| {
                        cursor_over_node(window, computed, transform, cursor_window)
                    },
                ) || roots.iter().any(|(computed, transform)| {
                    cursor_over_node(window, computed, transform, cursor_window)
                });
                let over_creative = !over_inspector_window
                    && over_creative_panel(window, &creative_panels, cursor_window);
                finish_building_drag(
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
            Some(BuildingDrag::Window(_)) | None => {}
        }
        return;
    }
    // Кнопку отпустили, пока окно было не в фокусе.
    if ui.drag.is_some() && !mouse.pressed(MouseButton::Left) {
        ui.cancel_drag();
        return;
    }

    // Активное действие: двигаем окно или призрак за курсором.
    if let Some(drag) = ui.drag.as_ref() {
        match drag {
            BuildingDrag::Window(drag) => {
                if let Ok((node, computed)) = root_nodes.get_mut(drag.root) {
                    let size = logical_node_size(computed, window, &ui_scale);
                    let position = clamp_position(cursor_ui - drag.offset, size, viewport);
                    set_node_position(node, position);
                }
            }
            BuildingDrag::Item(item) => {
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
    // Над окном инспектора существа (оно выше по z) клик не должен
    // брать стек или перетаскивать окно постройки.
    let over_inspector = inspector_roots
        .iter()
        .any(|(_, computed, transform)| cursor_over_node(window, computed, transform, cursor_window));
    if over_inspector {
        return;
    }
    let Some((top_pos, top_root)) = ui.top_window_at(cursor_window, window, &roots) else {
        return;
    };
    // Любой клик по окну поднимает его наверх.
    ui.focus_root(top_root);

    // Кнопка закрытия обрабатывается наблюдателем `Activate`, а не drag.
    let on_close = close_buttons.iter().any(|(button, computed, transform)| {
        button.root == top_root && cursor_over_node(window, computed, transform, cursor_window)
    });
    if on_close {
        return;
    }

    // Слот верхнего окна: берём непустой стек «в руку» (призрак).
    let from = slots
        .iter()
        .find(|(slot, computed, transform)| {
            slot.pos == top_pos && cursor_over_node(window, computed, transform, cursor_window)
        })
        .map(|(slot, _, _)| (slot.pos, slot.index));
    if let Some((pos, from)) = from {
        if let Some(stack) = stack_at(&state, pos, from) {
            let ghost = spawn_drag_ghost(&mut commands, &icons, cursor_window, stack.kind);
            ui.drag = Some(BuildingDrag::Item(BuildingItemDrag {
                pos,
                from,
                ghost,
            }));
        }
        return;
    }

    // Свободная часть фона и заголовок тоже перемещают окно.
    let offset = root_nodes
        .get(top_root)
        .map(|(node, _)| cursor_ui - node_position(node))
        .unwrap_or(Vec2::ZERO);
    ui.drag = Some(BuildingDrag::Window(WindowDrag {
        root: top_root,
        offset,
    }));
}

/// Завершает перетаскивание: над слотом — перенос (внутри контейнера или
/// между окнами инспекторов); вне окон и любого блокирующего UI — выброс
/// стека на землю; внутри окна мимо слота или над другим UI — отмена.
fn finish_building_drag(
    state: &GameState,
    queue: &mut CommandQueueRes,
    item: BuildingItemDrag,
    target: Option<InspectorItemTarget>,
    over_creative: bool,
    cursor: Vec2,
    window: &Window,
    blockers: &Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
) {
    // Существование слота-источника проверяет симуляция: стек могли забрать, пока его тащили.
    if stack_at(state, item.pos, item.from).is_none() {
        return;
    }
    if let Some(target) = target {
        let from = InspectorItemTarget::Container {
            pos: item.pos,
            slot: item.from,
        };
        if target == from {
            return;
        }
        match target {
            InspectorItemTarget::Container { pos, slot } if pos == item.pos => {
                queue.0.push(Command::ContainerMoveItem {
                    pos,
                    from: item.from,
                    to: slot,
                });
            }
            _ => {
                queue.0.push(Command::TransferItem {
                    from: SlotAddress::Container {
                        pos: item.pos,
                        slot: item.from,
                    },
                    to: target.slot_address(),
                });
            }
        }
        return;
    }
    // Возврат в творческое меню: предмет удаляется из контейнера.
    if over_creative {
        queue.0.push(Command::CreativeDiscardItem {
            from: SlotAddress::Container {
                pos: item.pos,
                slot: item.from,
            },
        });
        return;
    }
    if over_visible_blocker(window, blockers, cursor) {
        return;
    }
    if state.world.is_some() {
        queue.0.push(Command::ContainerDropItem {
            pos: item.pos,
            from: item.from,
        });
    }
}
