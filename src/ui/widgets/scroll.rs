//! Прокручиваемая область: колесо мыши прокручивает виджет под курсором и
//! помечает кадр занятым, чтобы зум камеры и хотбар не реагировали на то же
//! колесо.

use bevy::input::mouse::{MouseScrollPixelsPerLine, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::ui::{Overflow, RelativeCursorPosition, ScrollPosition};

use super::WheelOwnedByUi;

/// Шаг прокрутки по умолчанию, пикселей за щелчок колеса.
pub(crate) const DEFAULT_SCROLL_STEP_PX: f32 = 50.0;

/// Маркер прокручиваемой области и её шаг прокрутки.
#[derive(Component, Clone, Copy)]
pub(crate) struct ScrollArea {
    pub(crate) step_px: f32,
}

impl Default for ScrollArea {
    fn default() -> Self {
        Self {
            step_px: DEFAULT_SCROLL_STEP_PX,
        }
    }
}

/// Узел прокручиваемой области с обязательными компонентами.
pub(crate) fn scroll_area_node() -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        overflow: Overflow::scroll_y(),
        ..default()
    }
}

/// Прокручивает область под курсором. Bevy UI сам колесо не крутит —
/// смещение ведём вручную и зажимаем по размеру содержимого.
pub(crate) fn scroll_widgets(
    mut wheel: MessageReader<MouseWheel>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut owned: ResMut<WheelOwnedByUi>,
    mut scrolls: Query<(
        &ComputedNode,
        &mut ScrollPosition,
        &RelativeCursorPosition,
        &ScrollArea,
        &Visibility,
    )>,
) {
    owned.0 = false;
    let pixels_per_line = (*pixels_per_line).max(f32::EPSILON);
    let delta: f32 = wheel
        .read()
        .map(|event| match event.unit {
            MouseScrollUnit::Line => event.y,
            MouseScrollUnit::Pixel => event.y / pixels_per_line,
        })
        .sum();
    if delta == 0.0 {
        return;
    }
    for (node, mut position, cursor, area, visibility) in &mut scrolls {
        if *visibility == Visibility::Hidden || !cursor.cursor_over() {
            continue;
        }
        owned.0 = true;
        let max = (node.content_size.y - node.size.y).max(0.0);
        position.0.y = (position.0.y - delta * area.step_px).clamp(0.0, max);
    }
}
