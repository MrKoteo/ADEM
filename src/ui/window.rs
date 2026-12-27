//! Общая логика перемещаемых окон Bevy UI.
//!
//! Окно — самостоятельный абсолютный UI-узел.
//! Полноэкранная обёртка для позиционирования не требуется.
//!
//! Координаты Node задаются в логических единицах UI,
//! ComputedNode хранит размеры в физических пикселях.

use bevy::input::mouse::MouseButton;
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use crate::ui::{BlocksWorldInput, UiFont, cursor_over_node, style};

/// Нижняя граница диапазона слоёв плавающих окон.
///
/// Зарезервируй диапазон между обычными панелями
/// и модальными меню.
pub(crate) const WINDOW_Z_BASE: i32 = 100;

/// Нижняя граница диапазона слоёв окон инспектора построек: они лежат
/// ниже плавающих окон инспектора существ, но выше обычного UI.
pub(crate) const BUILDING_INSPECTOR_Z: i32 = 50;

/// Слой окна творческого меню: виджет ниже окон инспекторов.
pub(crate) const CREATIVE_Z: i32 = 40;

/// Слой всплывающего меню шалаша: выше HUD, ниже плавающих окон.
pub(crate) const HUT_MENU_Z: i32 = 200;

/// Модальные меню (технологии, социум).
pub(crate) const MODAL_Z: i32 = 1000;

/// Пауза/настройки поверх модальных меню.
pub(crate) const PAUSE_MENU_Z: i32 = 1100;

/// Отступ окна от края экрана.
const SCREEN_MARGIN: f32 = 8.0;

/// Смещение нового окна относительно курсора.
const CURSOR_OFFSET: f32 = 14.0;

/// Маркер непосредственно панели плавающего окна.
#[derive(Component)]
pub(crate) struct FloatingWindow;

/// Область, за которую можно перемещать окно.
///
/// Хранит Entity корня окна, а не идентификатор
/// объекта симуляции.
#[derive(Component)]
pub(crate) struct WindowDragHandle {
    pub(crate) root: Entity,
}

/// Маркер кнопки закрытия.
#[derive(Component)]
pub(crate) struct WindowCloseButton {
    pub(crate) root: Entity,
}

/// Информация о текущем перемещении окна.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WindowDrag {
    pub(crate) root: Entity,

    /// Положение курсора относительно верхнего
    /// левого угла окна в момент захвата.
    pub(crate) offset: Vec2,
}

/// Позиция курсора в координатах UI.
///
/// Window::cursor_position() уже возвращает логические
/// пиксели окна, поэтому DPI второй раз не применяется.
pub(crate) fn ui_cursor(
    window: &Window,
    ui_scale: &UiScale,
) -> Option<Vec2> {
    let scale = ui_scale.0.max(f32::EPSILON);
    window.cursor_position().map(|p| p / scale)
}

/// Размер доступной области в единицах UI.
pub(crate) fn viewport_size(
    window: &Window,
    ui_scale: &UiScale,
) -> Vec2 {
    let scale = ui_scale.0.max(f32::EPSILON);
    Vec2::new(window.width(), window.height()) / scale
}

/// Размер уже размеченного узла в единицах UI.
pub(crate) fn logical_node_size(
    computed: &ComputedNode,
    window: &Window,
    ui_scale: &UiScale,
) -> Vec2 {
    let scale = (window.scale_factor() * ui_scale.0).max(f32::EPSILON);
    computed.size / scale
}

/// Читает позицию абсолютного окна.
///
/// Окна, создаваемые этим модулем, всегда используют
/// Val::Px для left и top.
pub(crate) fn node_position(node: &Node) -> Vec2 {
    let x = match node.left {
        Val::Px(x) => x,
        _ => 0.0,
    };
    let y = match node.top {
        Val::Px(y) => y,
        _ => 0.0,
    };
    Vec2::new(x, y)
}

/// Пишет позицию только при её изменении.
pub(crate) fn set_node_position(
    mut node: Mut<'_, Node>,
    position: Vec2,
) {
    let left = Val::Px(position.x);
    let top = Val::Px(position.y);

    if node.left != left {
        node.left = left;
    }
    if node.top != top {
        node.top = top;
    }
}

/// Ограничивает окно границами экрана.
///
/// Если окно больше доступной области, его верхний левый
/// угол остаётся доступным. Заголовок не пропадает за экраном.
pub(crate) fn clamp_position(
    position: Vec2,
    size: Vec2,
    viewport: Vec2,
) -> Vec2 {
    let min = Vec2::splat(SCREEN_MARGIN);
    let max = (viewport - size - min).max(min);
    position.clamp(min, max)
}

/// Позиция нового окна рядом с курсором.
///
/// Если справа или снизу недостаточно места,
/// пробуем открыть окно с противоположной стороны.
pub(crate) fn initial_position(
    cursor: Vec2,
    size: Vec2,
    viewport: Vec2,
) -> Vec2 {
    let mut position = cursor + Vec2::splat(CURSOR_OFFSET);

    if position.x + size.x + SCREEN_MARGIN > viewport.x {
        position.x = cursor.x - size.x - CURSOR_OFFSET;
    }
    if position.y + size.y + SCREEN_MARGIN > viewport.y {
        position.y = cursor.y - size.y - CURSOR_OFFSET;
    }
    clamp_position(position, size, viewport)
}

/// Создаёт базовый корень плавающего окна.
///
/// Содержимое окна добавляет вызывающий модуль.
pub(crate) fn spawn_window(
    commands: &mut Commands,
    position: Vec2,
    width: f32,
    z_index: i32,
) -> Entity {
    spawn_window_sized(commands, position, width, Val::Auto, z_index)
}

/// То же окно с явной высотой (нужно прокручиваемому творческому меню).
pub(crate) fn spawn_window_sized(
    commands: &mut Commands,
    position: Vec2,
    width: f32,
    height: Val,
    z_index: i32,
) -> Entity {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(position.x),
                top: Val::Px(position.y),
                width: Val::Px(width),
                height,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(style::WINDOW_GAP),
                padding: UiRect::all(Val::Px(style::WINDOW_PADDING)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(style::WINDOW_RADIUS)),
                ..default()
            },
            BackgroundColor(style::WINDOW_BACKGROUND),
            BorderColor::all(style::WINDOW_BORDER),
            BoxShadow::new(
                style::WINDOW_SHADOW,
                Val::Px(0.0),
                Val::Px(8.0),
                Val::Px(1.0),
                Val::Px(24.0),
            ),
            GlobalZIndex(z_index),
            BlocksWorldInput,
            FloatingWindow,
        ))
        .id()
}

/// Создаёт заголовок с отдельной областью перемещения
/// и кнопкой закрытия.
///
/// Кнопка закрытия не является частью drag-handle,
/// поэтому нажатие на неё не начинает перемещение.
pub(crate) fn spawn_title_bar(
    panel: &mut ChildSpawnerCommands,
    root: Entity,
    font: &UiFont,
    title: impl Into<String>,
) {
    panel
        .spawn(Node {
            width: Val::Percent(100.0),
            height: Val::Px(style::WINDOW_TITLE_HEIGHT),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            flex_shrink: 0.0,
            ..default()
        })
        .with_children(|header| {
            // Область перемещения.
            header
                .spawn((
                    Node {
                        flex_grow: 1.0,
                        height: Val::Percent(100.0),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    WindowDragHandle { root },
                ))
                .with_children(|handle| {
                    handle.spawn((
                        Text::new(title.into()),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 20.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT),
                        Pickable::IGNORE,
                    ));
                });
            // Кнопка закрытия.
            header
                .spawn((
                    Button,
                    Node {
                        width: Val::Px(32.0),
                        height: Val::Px(32.0),
                        flex_shrink: 0.0,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        border_radius: BorderRadius::all(Val::Px(16.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    Hovered::default(),
                    WindowCloseButton { root },
                ))
                .with_children(|button| {
                    button.spawn((
                        Text::new("×"),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 25.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT),
                        Pickable::IGNORE,
                    ));
                });
        });
}

/// Возвращает окна в доступную область при изменении
/// разрешения, масштаба или размера содержимого.
pub(crate) fn clamp_floating_windows(
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    mut panels: Query<
        (&mut Node, &ComputedNode),
        With<FloatingWindow>,
    >,
) {
    if panels.is_empty() {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let viewport = viewport_size(window, &ui_scale);

    for (node, computed) in &mut panels {
        let size = logical_node_size(computed, window, &ui_scale);
        // Первичная разметка ещё не состоялась.
        if size.x <= 0.0 || size.y <= 0.0 {
            continue;
        }
        let position = node_position(&node);
        let clamped = clamp_position(position, size, viewport);
        if position != clamped {
            set_node_position(node, clamped);
        }
    }
}

/// Перетаскивание плавающего окна за его заголовок. Возвращает `true`,
/// если указатель занят окном (идёт перетаскивание или захват заголовка),
/// чтобы перетаскивание предметов не реагировало на тот же клик.
pub(crate) fn drag_window_with_pointer(
    mouse: &ButtonInput<MouseButton>,
    window: &Window,
    ui_scale: &UiScale,
    cursor_window: Vec2,
    root: Entity,
    drag: &mut Option<WindowDrag>,
    handles: &Query<(&WindowDragHandle, &ComputedNode, &UiGlobalTransform)>,
    root_nodes: &mut Query<(&mut Node, &ComputedNode), With<FloatingWindow>>,
) -> bool {
    if let Some(active) = *drag {
        if active.root != root {
            *drag = None;
            return false;
        }
        if mouse.just_released(MouseButton::Left)
            || mouse.just_released(MouseButton::Right)
            || !mouse.pressed(MouseButton::Left)
        {
            *drag = None;
            return true;
        }
        let cursor_ui = ui_cursor(window, ui_scale).unwrap_or(cursor_window);
        let viewport = viewport_size(window, ui_scale);
        if let Ok((node, computed)) = root_nodes.get_mut(active.root) {
            let size = logical_node_size(computed, window, ui_scale);
            let position = clamp_position(cursor_ui - active.offset, size, viewport);
            set_node_position(node, position);
        }
        return true;
    }
    if !mouse.just_pressed(MouseButton::Left) {
        return false;
    }
    let Some((handle, ..)) = handles.iter().find(|(handle, computed, transform)| {
        handle.root == root && cursor_over_node(window, computed, transform, cursor_window)
    }) else {
        return false;
    };
    let cursor_ui = ui_cursor(window, ui_scale).unwrap_or(cursor_window);
    let offset = root_nodes
        .get(handle.root)
        .map(|(node, _)| cursor_ui - node_position(node))
        .unwrap_or(Vec2::ZERO);
    *drag = Some(WindowDrag{root: handle.root, offset});
    true
}
