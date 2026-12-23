//! Построение окна инспектора существа: заголовок, подписи, полосы
//! характеристик и секции инвентаря.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{Justify, TextLayout};
use bevy::ui_widgets::Button;

use crate::simulation::armor::{ARMOR_RATING_MAX, rating as armor_rating};
use crate::simulation::entities::{EntityKind, SimEntity};
use crate::simulation::hunger::HUNGER_MAX;
use crate::simulation::items::{MISC_SLOTS, SlotArea};
use crate::ui::UiFont;
use crate::ui::bottom_panel::FitIcon;
use crate::ui::inventory::{ICON_BOX, SLOT_GAP, SLOT_SIZE};
use crate::ui::style;
use crate::ui::window::{clamp_position, initial_position, spawn_title_bar, spawn_window};

use super::{InspectorRoot, InspectorSlot};

/// Ширина окна инспектора: внутренняя область вмещает ряд из 8 слотов.
const INSPECTOR_WIDTH: f32 = 430.0;
/// Оценка высоты для первичного размещения у края экрана: точные размеры
/// подставит `clamp_floating_windows` после первой разметки.
const INSPECTOR_ESTIMATED_HEIGHT: f32 = 540.0;

/// Секция инвентаря: область, заголовок и число слотов.
const SECTIONS: [(SlotArea, &str, usize); 4] = [
    (SlotArea::Misc, "Предметы", MISC_SLOTS),
    (SlotArea::Armor, "Броня", 4),
    (SlotArea::Clothes, "Одежда", 4),
    (SlotArea::Bauble, "Косметика", 4),
];

/// Какое значение показывает полоса (перерисовка из живой сущности).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BarValue {
    Hp,
    Hunger,
    Armor,
}

/// Маркер текста-счётчика внутри слота.
#[derive(Component)]
pub(super) struct InspectorSlotCount;

/// Общий маркер слота современного инспектора (существо и постройка) для
/// подсветки наведения.
#[derive(Component)]
pub(super) struct InspectorSlotVisual;

/// Заполненная часть полосы характеристики.
#[derive(Component)]
pub(super) struct InspectorBarFill {
    pub(super) owner: u64,
    pub(super) kind: BarValue,
}

/// Числовая подпись полосы: текущее значение и максимум.
#[derive(Component)]
pub(super) struct InspectorBarValueText {
    pub(super) owner: u64,
    pub(super) kind: BarValue,
}

/// Форматирует числовую подпись полосы.
pub(super) fn format_bar_value(value: f32, max: f32) -> String {
    format!("{value:.0} / {max:.0}")
}

/// Кнопка смены социальной роли.
#[derive(Component)]
pub(super) struct InspectorRoleButton {
    pub(super) id: u64,
}

/// Текст текущей роли.
#[derive(Component)]
pub(super) struct InspectorRoleText {
    pub(super) owner: u64,
}

/// Строка «изучено / изучает».
#[derive(Component)]
pub(super) struct InspectorKnowledgeText {
    pub(super) owner: u64,
}

/// Строка пола и возраста.
#[derive(Component)]
pub(super) struct InspectorInfoText {
    pub(super) owner: u64,
}

/// Начальная позиция нового окна рядом с курсором (или каскадом, если
/// открытие пришло без курсора).
pub(super) fn initial_inspector_position(
    cursor: Option<Vec2>,
    viewport: Vec2,
    index: usize,
    total: usize,
) -> Vec2 {
    let size = Vec2::new(INSPECTOR_WIDTH, INSPECTOR_ESTIMATED_HEIGHT);
    initial_window_position(cursor, size, viewport, index, total)
}

/// Начальная позиция нового плавающего окна рядом с курсором (или каскадом, если окно открыто без курсора).
pub(super) fn initial_window_position(
    cursor: Option<Vec2>,
    size: Vec2,
    viewport: Vec2,
    index: usize,
    total: usize,
) -> Vec2 {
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
        None => {
            let step = index as f32 * 24.0;
            clamp_position(Vec2::new(72.0, 72.0) + Vec2::splat(step), size, viewport)
        }
    }
}

/// Заголовок окна по виду и id существа.
fn entity_title(entity: &SimEntity) -> String {
    match entity.kind {
        EntityKind::Human => format!("Человек #{}", entity.id),
        EntityKind::Wolf => format!("Волк #{}", entity.id),
        EntityKind::Rabbit => format!("Кролик #{}", entity.id),
    }
}

/// Строит окно инспектора существа и возвращает корень.
pub(super) fn spawn_inspector_window(
    commands: &mut Commands,
    font: &UiFont,
    entity: &SimEntity,
    owner_id: u64,
    position: Vec2,
    z_index: i32,
) -> Entity {
    let title = entity_title(entity);
    let root = spawn_window(commands, position, INSPECTOR_WIDTH, z_index);
    commands.entity(root).insert(InspectorRoot { id: owner_id });
    commands.entity(root).with_children(|panel| {
        spawn_title_bar(panel, root, font, title);
        panel.spawn((
            Text::new(""),
            TextFont {
                font: font.0.clone().into(),
                font_size: 12.0.into(),
                ..default()
            },
            TextColor(style::TEXT_DIM),
            InspectorInfoText { owner: owner_id },
        ));

        if entity.mind.is_some() {
            panel
                .spawn((
                    Button,
                    Node {
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(style::BUTTON_RADIUS)),
                        align_self: AlignSelf::FlexStart,
                        ..default()
                    },
                    BackgroundColor(style::WINDOW_SURFACE),
                    BorderColor::all(style::WINDOW_BORDER),
                    Hovered::default(),
                    InspectorRoleButton { id: owner_id },
                ))
                .with_children(|button| {
                    button.spawn((
                        Text::new(""),
                        TextFont {
                            font: font.0.clone().into(),
                            font_size: 12.0.into(),
                            ..default()
                        },
                        TextColor(style::TEXT),
                        InspectorRoleText { owner: owner_id },
                    ));
                });
            panel.spawn((
                Text::new(""),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 11.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
                InspectorKnowledgeText { owner: owner_id },
            ));
        }

        spawn_bar(
            panel,
            font,
            "Здоровье",
            entity.hp,
            entity.kind.max_hp(),
            style::BAR_HP,
            owner_id,
            BarValue::Hp,
        );
        spawn_bar(
            panel,
            font,
            "Голод",
            entity.hunger.value(),
            HUNGER_MAX,
            style::BAR_HUNGER,
            owner_id,
            BarValue::Hunger,
        );
        if entity.mind.is_some() {
            let armor = entity
                .mind
                .as_ref()
                .map(|mind| armor_rating(&mind.inventory))
                .unwrap_or(0.0);
            spawn_bar(
                panel,
                font,
                "Броня",
                armor,
                ARMOR_RATING_MAX,
                style::BAR_ARMOR,
                owner_id,
                BarValue::Armor,
            );

            for (area, label, count) in SECTIONS {
                panel
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        ..default()
                    })
                    .with_children(|block| {
                        block.spawn((
                            Text::new(label),
                            TextFont {
                                font: font.0.clone().into(),
                                font_size: 12.0.into(),
                                ..default()
                            },
                            TextColor(style::TEXT_DIM),
                        ));
                        block
                            .spawn(Node {
                                flex_direction: FlexDirection::Row,
                                column_gap: Val::Px(SLOT_GAP),
                                ..default()
                            })
                            .with_children(|row| {
                                for index in 0..count {
                                    spawn_inspector_slot(row, owner_id, area, index, font);
                                }
                            });
                    });
            }
        }
    });
    root
}

/// Слот инвентаря существа: общий вид слота инспектора.
fn spawn_inspector_slot(
    row: &mut ChildSpawnerCommands,
    owner: u64,
    area: SlotArea,
    index: usize,
    font: &UiFont,
) {
    spawn_item_slot(row, font, InspectorSlot { owner, area, index }, 1.0, "");
}

/// Общий слот современного инспектора: скруглённая рамка, иконка,
/// необязательная роль-подпись и счётчик стека. Используется окнами
/// инспектора существ и инспектора постройки, чтобы виджеты совпадали.
pub(super) fn spawn_item_slot<M: Component>(
    row: &mut ChildSpawnerCommands,
    font: &UiFont,
    marker: M,
    scale: f32,
    label: &str,
) {
    let size = SLOT_SIZE * scale;
    row.spawn((
        Button,
        Node {
            width: Val::Px(size),
            height: Val::Px(size),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(style::SLOT_RADIUS)),
            ..default()
        },
        BackgroundColor(style::SLOT_BACKGROUND),
        BorderColor::all(style::BORDER),
        Hovered::default(),
        InspectorSlotVisual,
        marker,
    ))
    .with_children(|slot| {
        if !label.is_empty() {
            slot.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(3.0),
                    top: Val::Px(1.0),
                    ..default()
                },
                Text::new(label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 10.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
            ));
        }
        slot.spawn((ImageNode::default(), Node::default()))
            .insert(FitIcon {
                box_px: ICON_BOX * scale,
            });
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
                font_size: 11.0.into(),
                ..default()
            },
            TextColor(style::TEXT),
            InspectorSlotCount,
        ));
    });
}

/// Полоса характеристики: подпись слева, шкала справа.
fn spawn_bar(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    label: &str,
    value: f32,
    max: f32,
    color: Color,
    owner: u64,
    kind: BarValue,
) {
    let ratio = if max > 0.0 {
        (value / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let value_label = format_bar_value(value, max);
    panel
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                Text::new(label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 12.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
                Node {
                    width: Val::Px(92.0),
                    ..default()
                },
            ));
            // Число прижато к правому краю своей колонки, то есть
            // располагается вплотную слева от полоски.
            row.spawn((
                Text::new(value_label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 12.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                TextLayout::justify(Justify::Right),
                Node {
                    width: Val::Px(64.0),
                    ..default()
                },
                InspectorBarValueText { owner, kind },
            ));
            row.spawn((
                Node {
                    flex_grow: 1.0,
                    height: Val::Px(11.0),
                    border_radius: BorderRadius::all(Val::Px(style::BAR_RADIUS)),
                    ..default()
                },
                BackgroundColor(style::BAR_TRACK),
            ))
            .with_children(|bar| {
                bar.spawn((
                    Node {
                        width: Val::Percent(ratio * 100.0),
                        height: Val::Percent(100.0),
                        border_radius: BorderRadius::all(Val::Px(style::BAR_RADIUS)),
                        ..default()
                    },
                    BackgroundColor(color),
                    InspectorBarFill { owner, kind },
                ));
            });
        });
}
