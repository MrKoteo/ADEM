//! Построение окна инспектора постройки и его виджетов.

use super::*;

/// Оценка высоты окна для первичного размещения у курсора: точный размер
/// подставит `clamp_floating_windows` после первой разметки.
pub(super) fn initial_building_position(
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
        ObjectKind::Building(BuildingKind::Foundry) => 420.0,
        _ => 350.0,
    };
    let size = Vec2::new(BUILDING_INSPECTOR_WIDTH, height);
    initial_window_position(cursor, size, viewport, index, total)
}

/// Строит плавающее окно инспектора постройки и возвращает корень.
pub(super) fn spawn_building_inspector(
    commands: &mut Commands,
    font: &UiFont,
    loc: &Localization,
    kind: ObjectKind,
    pos: TilePos,
    position: Vec2,
    z_index: i32,
) -> Entity {
    let root = spawn_window(commands, position, BUILDING_INSPECTOR_WIDTH, z_index);
    commands.entity(root).insert(BuildingInspectorRoot);
    commands.entity(root).with_children(|panel| {
        spawn_title_bar(panel, root, font, loc.get(station_title_key(kind)));
        if kind == ObjectKind::Building(BuildingKind::Hut) {
            spawn_hut_residents(panel, font, loc, pos);
        } else {
            spawn_building_container_slots(panel, font, loc, kind, pos);
        }
    });
    root
}

/// Список жителей шалаша: постоянные строки на каждое место (2), текст
/// строк и цвет статуса обновляет `refresh_hut_residents` без пересборки
/// окна. Пустое место подписано «пусто».
fn spawn_hut_residents(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    loc: &Localization,
    pos: TilePos,
) {
    panel.spawn((
        Text::new(loc.get("ui.hut_residents.text")),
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
                        Text::new(loc.get("ui.empty.text")),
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
    loc: &Localization,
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
    let (inputs, fuels, output, waste, input_label_keys, fuel_label_key) = match kind {
        ObjectKind::Building(BuildingKind::Furnace) => (
            &[containers::FURNACE_INPUT][..],
            &[containers::FURNACE_FUEL][..],
            containers::FURNACE_OUTPUT,
            &containers::FURNACE_WASTE[..],
            &["ui.input.text"][..],
            None,
        ),
        ObjectKind::Building(BuildingKind::Foundry) => (
            &[containers::FOUNDRY_CRUCIBLE, containers::FOUNDRY_MOLD][..],
            &containers::FOUNDRY_FUEL[..],
            containers::FOUNDRY_OUTPUT,
            &containers::FOUNDRY_WASTE[..],
            &["ui.crucible_slot.text", "ui.mold_slot.text"][..],
            Some("ui.fuel.text"),
        ),
        ObjectKind::Building(BuildingKind::Campfire) => (
            &[containers::CAMPFIRE_INPUT][..],
            &[][..],
            containers::CAMPFIRE_OUTPUT,
            &[][..],
            &["ui.input.text"][..],
            None,
        ),
        _ => return,
    };
    let fuel_label = fuel_label_key.map_or("", |key| loc.get(key));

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
                        for (position, &index) in inputs.iter().enumerate() {
                            let label = input_label_keys
                                .get(position)
                                .map_or("", |key| loc.get(key));
                            spawn_building_slot(column, pos, index, font, label, 1.0);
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
                    spawn_building_slot(
                        row,
                        pos,
                        output,
                        font,
                        loc.get("ui.output.text"),
                        OUTPUT_SLOT_SCALE,
                    );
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
                            Text::new(loc.get("ui.ash.text")),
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
