//! Жизненный цикл окон инспектора: синхронизация с миром/режимом,
//! дренаж закрытых корней, спавн запрошенных окон и z-порядок.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::app::state::{EditorSelection, GameMode, GameState, WindowFocusState};
use crate::ui::UiFont;
use crate::ui::window::{WINDOW_Z_BASE, WindowCloseButton, viewport_size};

use super::layout::{initial_inspector_position, spawn_inspector_window};
use super::{BuildingInspectorUi, InspectorRoot, InspectorSystems, InspectorUi, building, input, refresh};

/// Плагин инспектора существ и инспектора постройки.
pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InspectorUi>()
            .init_resource::<BuildingInspectorUi>()
            .add_observer(refresh::on_role_activated)
            .add_observer(on_close_activated)
            .add_observer(building::on_close_activated)
            .add_systems(
                Update,
                (
                    sync_inspector_windows,
                    input::inspector_input,
                    update_window_order,
                    building::sync_building_inspector,
                    building::building_inspector_input,
                    building::update_building_window_order,
                    (
                        refresh::refresh_inspector_stats,
                        refresh::refresh_inspector_slots,
                        refresh::refresh_inspector_info,
                        refresh::update_interactive_visuals,
                        building::refresh_building_inspector,
                        building::refresh_building_indicators,
                        building::refresh_hut_residents,
                        building::update_building_window_visual,
                    ),
                )
                    .chain()
                    .in_set(InspectorSystems),
            );
    }
}

/// Синхронизирует открытые окна с миром: закрывает их при смене эпохи,
/// выходе из наблюдателя, потере мира и удалении существ; отменяет drag
/// при потере фокуса или открытом модальном меню; спавнит новые окна.
pub(crate) fn sync_inspector_windows(
    mut commands: Commands,
    state: Res<GameState>,
    focus: Res<WindowFocusState>,
    mut inspector: ResMut<InspectorUi>,
    mut selection: ResMut<EditorSelection>,
    font: Res<UiFont>,
    localization: Res<crate::app::localization::Localization>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
) {
    // Новая эпоха мира: id существ прежнего мира недействительны.
    if inspector.last_epoch != Some(state.world_epoch) {
        inspector.last_epoch = Some(state.world_epoch);
        inspector.close_all();
    }

    let observer = state.mode == GameMode::Observer;
    // Во время фонового сохранения мир временно извлечён (`saving`), но
    // окна и id существ остаются валидными до возврата мира.
    let world_missing = state.world.is_none() && !state.saving;
    if !observer || world_missing {
        inspector.close_all();
    }
    // Потеря фокуса, открытое модальное меню или отсутствие мира
    // прерывают незавершённое перетаскивание/перемещение окна.
    if !observer
        || !focus.focused
        || state.active_menu.is_some()
        || state.world.is_none()
    {
        inspector.cancel_drag();
    }

    if let Some(world) = state.world.as_ref() {
        let dead: Vec<u64> = inspector
            .entries
            .iter()
            .filter(|entry| world.entities.get(entry.id).is_none())
            .map(|entry| entry.id)
            .collect();
        for id in dead {
            inspector.close(id);
        }
    }

    // Спавн запрошенных, но ещё не построенных окон.
    if observer
        && let Some(world) = state.world.as_ref()
        && let Ok(window) = windows.single()
    {
        let viewport = viewport_size(window, &ui_scale);
        let pending: Vec<(usize, u64, Option<Vec2>)> = inspector
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.root.is_none())
            .map(|(index, entry)| (index, entry.id, entry.open_cursor))
            .collect();
        let total = inspector.len();
        for (index, id, cursor) in pending {
            let Some(entity) = world.entities.get(id) else {
                continue;
            };
            let position = initial_inspector_position(cursor, viewport, index, total);
            let root = spawn_inspector_window(
                &mut commands,
                &font,
                &localization,
                entity,
                id,
                position,
                WINDOW_Z_BASE + index as i32,
            );
            inspector.entries[index].root = Some(root);
        }
    }

    if let Some(id) = selection.selected && !inspector.contains(id) {
        selection.selected = None;
    }

    for entity in inspector.retired.drain(..) {
        commands.entity(entity).try_despawn();
    }
}

/// Раскладывает z-слои открытых окон по порядку ресурса: активное окно
/// (последнее в списке) рисуется поверх остальных.
pub(crate) fn update_window_order(
    inspector: Res<InspectorUi>,
    mut roots: Query<(&InspectorRoot, &mut GlobalZIndex)>,
) {
    for (index, entry) in inspector.entries.iter().enumerate() {
        let Some(root) = entry.root else {
            continue;
        };
        let Ok((marker, mut z)) = roots.get_mut(root) else {
            continue;
        };
        if marker.id != entry.id {
            continue;
        }
        let want = WINDOW_Z_BASE + index as i32;
        if z.0 != want {
            z.0 = want;
        }
    }
}

/// Клик по кнопке «×» закрывает своё окно.
pub(crate) fn on_close_activated(
    activate: On<Activate>,
    buttons: Query<&WindowCloseButton>,
    mut inspector: ResMut<InspectorUi>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    inspector.close_root(button.root);
}
