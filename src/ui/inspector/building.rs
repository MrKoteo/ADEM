//! Окна-инспекторы построек в наблюдателе (режим редактора).
//!
//! Каждая открытая постройка получает самостоятельное перемещаемое окно
//! Dark Material UI; повторный выбор поднимает уже открытое окно. У построек
//! с контейнером показываются слоты и поддерживается перетаскивание внутри
//! контейнера, между контейнерами и окнами существ, а также выброс на землю.
//! У шалаша вместо слотов — список жителей: кто внутри (зелёным), кто снаружи
//! (красным), свободные места подписаны «пусто».
//!
//! Окна читают контейнер и ставят `Command::ContainerMoveItem`,
//! `Command::ContainerDropItem`, `Command::TransferItem`.

use std::fmt::Write as _;

use bevy::input::mouse::MouseButton;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::app::state::{ClockRes, CommandQueueRes, GameMode, GameState, WindowFocusState};
use crate::simulation::commands::{Command, SlotAddress};
use crate::simulation::containers;
use crate::simulation::entities::EntityState;
use crate::simulation::items::ItemStack;
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::world::HUT_CAPACITY;
use crate::simulation::TilePos;
use crate::ui::UiFont;
use crate::ui::creative::{CreativePanel, over_creative_panel};
use crate::ui::icons::UiIcons;
use crate::ui::inventory::{DragGhost, GHOST_HALF, SLOT_GAP, spawn_drag_ghost};
use crate::ui::stations::{indicator_state, station_title};
use crate::ui::style;
use crate::ui::window::{
    BUILDING_INSPECTOR_Z, FloatingWindow, WindowCloseButton, WindowDrag, clamp_position,
    initial_position, logical_node_size, node_position, set_node_position, spawn_title_bar,
    spawn_window, ui_cursor, viewport_size,
};
use crate::ui::{BlocksWorldInput, cursor_over_node};

use super::layout::{InspectorSlotCount, spawn_item_slot};
use super::refresh::paint_item_slot;
use super::{
    BuildingInspectorRoot, BuildingInspectorSlot, InspectorItemTarget, InspectorRoot,
    InspectorSlot, InspectorUi, hovered_inspector_target,
};

/// Ширина окна: внутренняя область вмещает ряд из 8 слотов.
const BUILDING_INSPECTOR_WIDTH: f32 = 430.0;
/// Сторона большого слота результата печи (доля от обычного слота).
const OUTPUT_SLOT_SCALE: f32 = 1.3;
/// Размер индикатора пламени (топливо горит).
const FLAME_SIZE: f32 = 18.0;
/// Размер стрелки прогресса готовки.
const ARROW_WIDTH: f32 = 44.0;
const ARROW_HEIGHT: f32 = 14.0;

/// Открывается ли инспектор для постройки: контейнерные станции и шалаш
/// (у шалаша вместо слотов — список жителей).
pub(crate) fn inspectable(kind: ObjectKind) -> bool {
    containers::capacity(kind).is_some() || kind == ObjectKind::Building(BuildingKind::Hut)
}

/// Окно открытой постройки: корень может быть ещё не создан (открытие
/// обработано вводом, спавн — в `sync_building_inspector`).
struct BuildingEntry {
    pos: TilePos,
    root: Option<Entity>,
    open_cursor: Option<Vec2>,
}

/// Состояние окон-инспекторов построек. Открытые окна хранятся в порядке
/// z-слоя: последнее — активное (верхнее).
#[derive(Resource, Default)]
pub struct BuildingInspectorUi {
    entries: Vec<BuildingEntry>,
    /// Идущее действие с окном: перемещение окна или перетаскивание стека
    /// (призрак под курсором). Реального снятия стека нет: перенос/выброс
    /// исполняются командой на отпускании.
    drag: Option<BuildingDrag>,
    /// Сущности к удалению (закрытые окна и призраки) — дренаж в синхронизации.
    retired: Vec<Entity>,
    /// Эпоха мира, для которой построены окна: смена закрывает все.
    last_epoch: Option<u64>,
}

impl BuildingInspectorUi {
    /// Открывает окно постройки или поднимает уже открытое.
    pub fn open(&mut self, pos: TilePos, cursor: Option<Vec2>) {
        if let Some(index) = self.entries.iter().position(|entry| entry.pos == pos) {
            let entry = self.entries.remove(index);
            self.entries.push(entry);
            return;
        }
        self.entries.push(BuildingEntry {
            pos,
            root: None,
            open_cursor: cursor,
        });
    }

    /// Идёт ли перетаскивание (окна или стека).
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// ESC: сначала отменяет drag, затем закрывает верхнее окно. Возвращает
    /// `true`, если ESC был обработан инспектором постройки.
    pub fn handle_escape(&mut self) -> bool {
        if self.drag.is_some() {
            self.cancel_drag();
            return true;
        }
        let Some(entry) = self.entries.pop() else {
            return false;
        };
        self.cancel_drag_for(entry.pos, entry.root);
        if let Some(root) = entry.root {
            self.retired.push(root);
        }
        true
    }

    /// Поднимает окно по его корню наверх.
    fn focus_root(&mut self, root: Entity) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.root == Some(root))
        {
            let entry = self.entries.remove(index);
            self.entries.push(entry);
        }
    }

    /// Закрывает окно по корню (кнопка «×»).
    fn close_root(&mut self, root: Entity) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.root == Some(root))
        {
            let entry = self.entries.remove(index);
            self.cancel_drag_for(entry.pos, Some(root));
            self.retired.push(root);
        }
    }

    /// Закрывает окно по тайлу (постройка исчезла/перестала инспектироваться).
    fn close_pos(&mut self, pos: TilePos) {
        if let Some(index) = self.entries.iter().position(|entry| entry.pos == pos) {
            let entry = self.entries.remove(index);
            self.cancel_drag_for(entry.pos, entry.root);
            if let Some(root) = entry.root {
                self.retired.push(root);
            }
        }
    }

    /// Закрывает все окна (смена мира, режима, меню).
    fn close_all(&mut self) {
        self.cancel_drag();
        for entry in self.entries.drain(..) {
            if let Some(root) = entry.root {
                self.retired.push(root);
            }
        }
    }

    fn cancel_drag(&mut self) {
        if let Some(BuildingDrag::Item(item)) = self.drag.take() {
            self.retired.push(item.ghost);
        }
    }

    fn cancel_drag_for(&mut self, pos: TilePos, root: Option<Entity>) {
        let matches = match &self.drag {
            Some(BuildingDrag::Window(drag)) => Some(drag.root) == root,
            Some(BuildingDrag::Item(item)) => item.pos == pos,
            None => false,
        };
        if matches {
            self.cancel_drag();
        }
    }

    /// Активное (верхнее) окно постройки.
    fn active_root(&self) -> Option<Entity> {
        self.entries.iter().rev().find_map(|entry| entry.root)
    }

    /// Верхнее окно постройки под курсором.
    pub(crate) fn top_window_at(
        &self,
        cursor: Vec2,
        window: &Window,
        roots: &Query<(&ComputedNode, &UiGlobalTransform), With<BuildingInspectorRoot>>,
    ) -> Option<(TilePos, Entity)> {
        for entry in self.entries.iter().rev() {
            let Some(root) = entry.root else {
                continue;
            };
            let Ok((computed, transform)) = roots.get(root) else {
                continue;
            };
            if cursor_over_node(window, computed, transform, cursor) {
                return Some((entry.pos, root));
            }
        }
        None
    }
}

/// Активное действие с окном инспектора постройки.
enum BuildingDrag {
    Window(WindowDrag),
    Item(BuildingItemDrag),
}

/// Перетаскивание стека в контейнере постройки: постройка, слот-источник и призрак.
struct BuildingItemDrag {
    pos: TilePos,
    from: usize,
    ghost: Entity,
}

/// Часть строки жителя шалаша: `status == false` — id/пол/возраст/роль,
/// `status == true` — цветная подпись «внутри» / «снаружи».
#[derive(Component)]
pub(super) struct HutResidentText {
    pos: TilePos,
    slot: usize,
    status: bool,
}

/// Индикатор пламени в окне постройки: знает свой тайл.
#[derive(Component)]
pub(super) struct BuildingFurnaceFlame {
    pos: TilePos,
}

/// Заливка стрелки прогресса в окне постройки: знает свой тайл.
#[derive(Component)]
pub(super) struct BuildingFurnaceArrowFill {
    pos: TilePos,
}

/// Синхронизирует окна с миром: закрывает их при смене эпохи, выходе из
/// наблюдателя, потере мира и исчезновении построек; отменяет drag при потере
/// фокуса/меню; спавнит новые окна и раскладывает z-слои.
pub(super) fn sync_building_inspector(
    mut commands: Commands,
    state: Res<GameState>,
    focus: Res<WindowFocusState>,
    mut ui: ResMut<BuildingInspectorUi>,
    font: Res<UiFont>,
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
pub(super) fn update_building_window_order(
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

/// Оценка высоты окна для первичного размещения у курсора: точный размер
/// подставит `clamp_floating_windows` после первой разметки.
fn initial_building_position(
    cursor: Option<Vec2>,
    viewport: Vec2,
    kind: ObjectKind,
    index: usize,
    total: usize,
) -> Vec2 {
    let height = match kind {
        ObjectKind::Building(BuildingKind::Barrel) => 260.0,
        ObjectKind::Building(BuildingKind::Storage) => 205.0,
        ObjectKind::Building(BuildingKind::Hut) => 200.0,
        ObjectKind::Building(BuildingKind::BlastFurnace) => 420.0,
        _ => 350.0,
    };
    let size = Vec2::new(BUILDING_INSPECTOR_WIDTH, height);
    match cursor {
        Some(cursor) => {
            let base = initial_position(cursor, size, viewport);
            let shift = if total > 0 {
                (index % total) as f32 * 18.0
            } else {
                0.0
            };
            clamp_position(base + Vec2::splat(shift), size, viewport)
        }
        None => clamp_position(
            Vec2::new(72.0, 72.0) + Vec2::splat(index as f32 * 24.0),
            size,
            viewport,
        ),
    }
}

/// Строит плавающее окно инспектора постройки и возвращает корень.
fn spawn_building_inspector(
    commands: &mut Commands,
    font: &UiFont,
    kind: ObjectKind,
    pos: TilePos,
    position: Vec2,
    z_index: i32,
) -> Entity {
    let root = spawn_window(commands, position, BUILDING_INSPECTOR_WIDTH, z_index);
    commands.entity(root).insert(BuildingInspectorRoot);
    commands.entity(root).with_children(|panel| {
        spawn_title_bar(panel, root, font, station_title(kind));
        if kind == ObjectKind::Building(BuildingKind::Hut) {
            spawn_hut_residents(panel, font, pos);
        } else {
            spawn_building_container_slots(panel, font, kind, pos);
        }
    });
    root
}

/// Список жителей шалаша: постоянные строки на каждое место (2), текст
/// строк и цвет статуса обновляет `refresh_hut_residents` без пересборки
/// окна. Пустое место подписано «пусто».
fn spawn_hut_residents(panel: &mut ChildSpawnerCommands, font: &UiFont, pos: TilePos) {
    panel.spawn((
        Text::new("Жители"),
        TextFont {
            font: font.0.clone().into(),
            font_size: 12.0.into(),
            ..default()
        },
        TextColor(style::TEXT_DIM),
    ));
    panel
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(6.0),
            ..default()
        })
        .with_children(|list| {
            for slot in 0..HUT_CAPACITY {
                list.spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(8.0),
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                        border_radius: BorderRadius::all(Val::Px(style::BUTTON_RADIUS)),
                        ..default()
                    },
                    BackgroundColor(style::SLOT_BACKGROUND),
                ))
                .with_children(|row| {
                    // Основная часть: id, пол, возраст, роль.
                    row.spawn((
                        Text::new("пусто"),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 12.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT_DIM),
                        HutResidentText {
                            pos,
                            slot,
                            status: false,
                        },
                    ));
                    // Статус отдельным узлом: зелёный «внутри» / красный «снаружи».
                    row.spawn((
                        Text::new(""),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 12.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT_DIM),
                        HutResidentText {
                            pos,
                            slot,
                            status: true,
                        },
                    ));
                });
            }
        });
}

/// Слоты контейнера постройки по раскладке вида — те же современные
/// виджеты, что и у инспектора существ.
fn spawn_building_container_slots(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    kind: ObjectKind,
    pos: TilePos,
) {
    let count = containers::capacity(kind).unwrap_or(0);
    if matches!(
        kind,
        ObjectKind::Building(BuildingKind::Barrel | BuildingKind::Storage)
    ) {
        // Хранилище: сетка слотов по 8 в ряд.
        panel
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(SLOT_GAP),
                ..default()
            })
            .with_children(|grid| {
                let per_row = 8;
                for row_start in (0..count).step_by(per_row) {
                    grid.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(SLOT_GAP),
                        ..default()
                    })
                    .with_children(|row| {
                        for index in row_start..(row_start + per_row).min(count) {
                            spawn_building_slot(row, pos, index, font, "", 1.0);
                        }
                    });
                }
            });
        return;
    }

    // Печи и костёр: раскладка «вход → стрелка → выход».
    let (inputs, fuels, output, waste, input_label, fuel_label) = match kind {
        ObjectKind::Building(BuildingKind::Furnace) => (
            &[containers::FURNACE_INPUT][..],
            &[containers::FURNACE_FUEL][..],
            containers::FURNACE_OUTPUT,
            &containers::FURNACE_WASTE[..],
            "Вход",
            "",
        ),
        ObjectKind::Building(BuildingKind::BlastFurnace) => (
            &containers::BLAST_INPUT[..],
            &containers::BLAST_FUEL[..],
            containers::BLAST_OUTPUT,
            &containers::BLAST_WASTE[..],
            "Руда",
            "Уголь",
        ),
        ObjectKind::Building(BuildingKind::Campfire) => (
            &[containers::CAMPFIRE_INPUT][..],
            &[][..],
            containers::CAMPFIRE_OUTPUT,
            &[][..],
            "Вход",
            "",
        ),
        _ => return,
    };

    panel
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(6.0),
            ..default()
        })
        .with_children(|block| {
            block
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(14.0),
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|row| {
                    row.spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|column| {
                        for &index in inputs {
                            spawn_building_slot(column, pos, index, font, input_label, 1.0);
                        }
                        if !fuels.is_empty() {
                            column.spawn((
                                Node {
                                    width: Val::Px(FLAME_SIZE),
                                    height: Val::Px(FLAME_SIZE),
                                    ..default()
                                },
                                BackgroundColor(Color::NONE),
                                BuildingFurnaceFlame { pos },
                            ));
                            for &index in fuels {
                                spawn_building_slot(column, pos, index, font, fuel_label, 1.0);
                            }
                        }
                    });
                    spawn_building_furnace_arrow(row, pos);
                    spawn_building_slot(row, pos, output, font, "Выход", OUTPUT_SLOT_SCALE);
                });
            if !waste.is_empty() {
                block
                    .spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(SLOT_GAP),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        row.spawn((
                            Text::new("Зола"),
                            TextFont {
                                font: font.0.clone().into(),
                                font_size: 12.0.into(),
                                ..default()
                            },
                            TextColor(style::TEXT_DIM),
                        ));
                        for &index in waste {
                            spawn_building_slot(row, pos, index, font, "", 1.0);
                        }
                    });
            }
        });
}

/// Один слот контейнера постройки.
fn spawn_building_slot(
    row: &mut ChildSpawnerCommands,
    pos: TilePos,
    index: usize,
    font: &UiFont,
    label: &str,
    scale: f32,
) {
    spawn_item_slot(
        row,
        font,
        BuildingInspectorSlot { pos, index },
        scale,
        label,
    );
}

/// Стрелка прогресса готовки в стиле плавающих окон инспектора.
fn spawn_building_furnace_arrow(row: &mut ChildSpawnerCommands, pos: TilePos) {
    row.spawn((
        Node {
            width: Val::Px(ARROW_WIDTH),
            height: Val::Px(ARROW_HEIGHT),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BorderColor::all(style::BORDER),
        BackgroundColor(style::SLOT_BACKGROUND),
    ))
    .with_children(|arrow| {
        arrow.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                height: Val::Percent(100.0),
                width: Val::Percent(0.0),
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(style::TEXT_DIM),
            BuildingFurnaceArrowFill { pos },
        ));
    });
}

/// Стек в слоте контейнера (только чтение).
fn stack_at(state: &GameState, pos: TilePos, index: usize) -> Option<ItemStack> {
    containers::container_at(state.world.as_ref()?, pos)?.get(index)
}

/// Ввод окон построек: перемещение окна за свободную часть фона/заголовок,
/// перетаскивание стеков внутри контейнера, между окнами инспекторов и
/// отпускание вне окон для выброса. Клики над окнами существ (они выше по z)
/// игнорируются.
#[allow(clippy::too_many_arguments)]
pub(super) fn building_inspector_input(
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
#[allow(clippy::too_many_arguments)]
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

fn over_visible_blocker(
    window: &Window,
    blockers: &Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    cursor: Vec2,
) -> bool {
    blockers.iter().any(|(computed, transform, visibility)| {
        *visibility != Visibility::Hidden && cursor_over_node(window, computed, transform, cursor)
    })
}

/// Перерисовка слотов всех открытых контейнеров через общий хелпер инспектора.
pub(super) fn refresh_building_inspector(
    mut commands: Commands,
    state: Res<GameState>,
    icons: Res<UiIcons>,
    slots: Query<(&BuildingInspectorSlot, &Children)>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut Text, With<InspectorSlotCount>>,
    mut scratch: Local<String>,
) {
    let Some(world) = state.world.as_ref() else {
        return;
    };
    // Пустой слот — прозрачная 1×1 текстура из `ImageNode::default()`.
    let empty_icon = ImageNode::default().image;
    // Слоты одного окна идут подряд: контейнер ищем один раз на окно.
    let mut cached_pos: Option<TilePos> = None;
    let mut cached_container = None;
    for (slot, children) in &slots {
        if cached_pos != Some(slot.pos) {
            cached_pos = Some(slot.pos);
            cached_container = containers::container_at(world, slot.pos);
        }
        let stack = cached_container.and_then(|container| container.get(slot.index));
        paint_item_slot(
            &mut commands,
            children,
            &mut images,
            &mut texts,
            &icons,
            stack,
            &empty_icon,
            &mut scratch,
        );
    }
}

/// Перерисовка списков жителей шалашей. Берёт заявленные места из мира,
/// показывает id/пол/возраст/роль и цветной статус; свободное место — «пусто».
/// Пишет текст и цвет только при реальном изменении.
pub(super) fn refresh_hut_residents(
    state: Res<GameState>,
    mut rows: Query<(&HutResidentText, &mut Text, &mut TextColor)>,
    mut scratch: Local<String>,
) {
    if rows.is_empty() {
        return;
    }
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let mut cached_pos: Option<TilePos> = None;
    let mut residents = [0_u64; HUT_CAPACITY];
    for (row, mut text, mut color) in &mut rows {
        if cached_pos != Some(row.pos) {
            cached_pos = Some(row.pos);
            residents = world.hut_residents(row.pos);
        }
        let id = residents[row.slot];
        let (want_text, want_color) = if row.status {
            if id == 0 {
                ("", style::TEXT_DIM)
            } else {
                let inside = world.entities.get(id).is_some_and(|entity| {
                    entity.state == EntityState::Lying && entity.pos.tile() == row.pos
                });
                if inside {
                    ("внутри", style::GREEN)
                } else {
                    ("снаружи", style::RED)
                }
            }
        } else if id == 0 {
            ("пусто", style::TEXT_DIM)
        } else {
            scratch.clear();
            if let Some(entity) = world.entities.get(id) {
                let role = entity
                    .mind
                    .as_ref()
                    .map_or("—", |mind| mind.social_role.label());
                let _ = write!(
                    scratch,
                    "Человек #{id} · пол: {} · возраст: {} лет · роль: {role}",
                    entity.gender.label(),
                    entity.age_years(),
                );
            } else {
                // Житель мог исчезнуть до ближайшей чистки заявок мира:
                // показываем хотя бы id, статус остаётся «снаружи».
                let _ = write!(scratch, "Человек #{id}");
            }
            (scratch.as_str(), style::TEXT)
        };
        if text.as_str() != want_text {
            text.0.clear();
            text.0.push_str(want_text);
        }
        if color.0 != want_color {
            color.0 = want_color;
        }
    }
}

/// Индикаторы печей (пламя/прогресс) во всех окнах построек.
pub(super) fn refresh_building_indicators(
    state: Res<GameState>,
    clock: Res<ClockRes>,
    mut flames: Query<(&mut BackgroundColor, &BuildingFurnaceFlame)>,
    mut arrows: Query<(&mut Node, &BuildingFurnaceArrowFill)>,
) {
    if flames.is_empty() && arrows.is_empty() {
        return;
    }
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let mut cached_pos: Option<TilePos> = None;
    let mut cached = None;
    for (mut background, marker) in &mut flames {
        if cached_pos != Some(marker.pos) {
            cached_pos = Some(marker.pos);
            cached = world
                .object_at(marker.pos)
                .and_then(|object| indicator_state(object.kind, marker.pos, &state, &clock));
        }
        let want = cached.map_or(Color::NONE, |(flame, _)| flame);
        if background.0 != want {
            background.0 = want;
        }
    }
    let mut cached_pos: Option<TilePos> = None;
    let mut cached = None;
    for (mut node, marker) in &mut arrows {
        if cached_pos != Some(marker.pos) {
            cached_pos = Some(marker.pos);
            cached = world
                .object_at(marker.pos)
                .and_then(|object| indicator_state(object.kind, marker.pos, &state, &clock));
        }
        let want = Val::Percent(cached.map_or(0.0, |(_, progress)| progress * 100.0));
        if node.width != want {
            node.width = want;
        }
    }
}

/// Рамка окон построек: активная у верхнего окна, пока поверх не открыты
/// окна инспектора существ (они лежат выше по z).
pub(super) fn update_building_window_visual(
    ui: Res<BuildingInspectorUi>,
    inspector: Res<InspectorUi>,
    mut roots: Query<(Entity, &mut BorderColor), With<BuildingInspectorRoot>>,
) {
    let active = ui.active_root();
    let above = inspector.is_open();
    for (entity, mut border) in &mut roots {
        let want = BorderColor::all(if !above && Some(entity) == active {
            style::WINDOW_BORDER_ACTIVE
        } else {
            style::WINDOW_BORDER
        });
        if *border != want {
            *border = want;
        }
    }
}

/// Клик по кнопке «×» закрывает окно своей постройки.
pub(super) fn on_close_activated(
    activate: On<Activate>,
    buttons: Query<&WindowCloseButton>,
    mut ui: ResMut<BuildingInspectorUi>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    ui.close_root(button.root);
}
