//! Синхронизация окон построек с миром и z-порядок.

use super::*;
use super::layout::{initial_building_position, spawn_building_inspector};

/// Синхронизирует окна с миром: закрывает их при смене эпохи, выходе из
/// наблюдателя, потере мира и исчезновении построек; отменяет drag при потере
/// фокуса/меню; спавнит новые окна и раскладывает z-слои.
pub(crate) fn sync_building_inspector(
    mut commands: Commands,
    state: Res<GameState>,
    focus: Res<WindowFocusState>,
    mut ui: ResMut<BuildingInspectorUi>,
    font: Res<UiFont>,
    localization: Res<Localization>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
) {
    // Новая эпоха мира: старые тайлы могут принадлежать другому миру.
    if ui.last_epoch != Some(state.world_epoch) {
        ui.last_epoch = Some(state.world_epoch);
        ui.close_all();
    }

    let observer = state.mode == GameMode::Observer;
    let world_missing = state.world.is_none() && !state.saving;
    if !observer || world_missing {
        ui.close_all();
    }
    if !observer || !focus.focused || state.active_menu.is_some() || state.world.is_none() {
        ui.cancel_drag();
    }

    if let Some(world) = state.world.as_ref() {
        let dead: Vec<TilePos> = ui
            .entries
            .iter()
            .filter(|entry| {
                !world
                    .object_at(entry.pos)
                    .is_some_and(|object| inspectable(object.kind))
            })
            .map(|entry| entry.pos)
            .collect();
        for pos in dead {
            ui.close_pos(pos);
        }
    }

    if observer
        && state.active_menu.is_none()
        && let Some(world) = state.world.as_ref()
        && let Ok(window) = windows.single()
    {
        let viewport = viewport_size(window, &ui_scale);
        let total = ui.entries.len();
        let pending: Vec<(usize, TilePos, Option<Vec2>, ObjectKind)> = ui
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.root.is_none())
            .filter_map(|(index, entry)| {
                Some((
                    index,
                    entry.pos,
                    entry.open_cursor,
                    world.object_at(entry.pos)?.kind,
                ))
            })
            .collect();
        for (index, pos, cursor, kind) in pending {
            let position = initial_building_position(cursor, viewport, kind, index, total);
            let root = spawn_building_inspector(
                &mut commands,
                &font,
                &localization,
                kind,
                pos,
                position,
                BUILDING_INSPECTOR_Z + index as i32,
            );
            ui.entries[index].root = Some(root);
        }
    }

    for entity in ui.retired.drain(..) {
        commands.entity(entity).try_despawn();
    }
}

/// Раскладывает z-слои открытых окон построек: активное (последнее) поверх.
pub(crate) fn update_building_window_order(
    ui: Res<BuildingInspectorUi>,
    mut roots: Query<&mut GlobalZIndex, With<BuildingInspectorRoot>>,
) {
    for (index, entry) in ui.entries.iter().enumerate() {
        let Some(root) = entry.root else {
            continue;
        };
        let Ok(mut z) = roots.get_mut(root) else {
            continue;
        };
        let want = BUILDING_INSPECTOR_Z + index as i32;
        if z.0 != want {
            z.0 = want;
        }
    }
}
