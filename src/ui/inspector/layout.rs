//! Построение окна инспектора существа: заголовок, подписи, полосы
//! характеристик и секции инвентаря.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use crate::app::localization::Localization;
use crate::simulation::armor::{ARMOR_RATING_MAX, rating as armor_rating};
use crate::simulation::entities::SimEntity;
use crate::simulation::hunger::HUNGER_MAX;
use crate::simulation::items::{MISC_SLOTS, SlotArea};
use crate::ui::UiFont;
use crate::ui::bottom_panel::entity_kind_key;
use crate::ui::inventory::SLOT_GAP;
use crate::ui::style;
use crate::ui::widgets::bar::spawn_stat_bar;
use crate::ui::widgets::slot::spawn_item_slot;
use crate::ui::window::{clamp_position, initial_position, spawn_title_bar, spawn_window};

use super::{InspectorRoot, InspectorSlot};

/// Ширина окна инспектора: внутренняя область вмещает ряд из 8 слотов.
const INSPECTOR_WIDTH: f32 = 430.0;
/// Оценка высоты для первичного размещения у края экрана: точные размеры
/// подставит `clamp_floating_windows` после первой разметки.
const INSPECTOR_ESTIMATED_HEIGHT: f32 = 540.0;

/// Секция инвентаря: область, ключ заголовка и число слотов.
const SECTIONS: [(SlotArea, &str, usize); 4] = [
    (SlotArea::Misc, "ui.section_items.text", MISC_SLOTS),
    (SlotArea::Armor, "ui.section_armor.text", 4),
    (SlotArea::Clothes, "ui.section_clothes.text", 4),
    (SlotArea::Bauble, "ui.section_bauble.text", 4),
];

/// Какое значение показывает полоса (перерисовка из живой сущности).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BarValue {
    Hp,
    Hunger,
    Armor,
}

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
fn entity_title(entity: &SimEntity, loc: &Localization) -> String {
    loc.format(
        "ui.inspector_title.text",
        &[
            loc.get(entity_kind_key(entity.kind)),
            &entity.id.to_string(),
        ],
    )
}

/// Строит окно инспектора существа и возвращает корень.
pub(super) fn spawn_inspector_window(
    commands: &mut Commands,
    font: &UiFont,
    loc: &Localization,
    entity: &SimEntity,
    owner_id: u64,
    position: Vec2,
    z_index: i32,
) -> Entity {
    let title = entity_title(entity, loc);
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

        spawn_stat_bar(
            panel,
            font,
            loc.get("ui.bar_health.text"),
            entity.hp,
            entity.kind.max_hp(),
            style::BAR_HP,
            InspectorBarFill { owner: owner_id, kind: BarValue::Hp },
            InspectorBarValueText { owner: owner_id, kind: BarValue::Hp },
        );
        spawn_stat_bar(
            panel,
            font,
            loc.get("ui.bar_hunger.text"),
            entity.hunger.value(),
            HUNGER_MAX,
            style::BAR_HUNGER,
            InspectorBarFill { owner: owner_id, kind: BarValue::Hunger },
            InspectorBarValueText { owner: owner_id, kind: BarValue::Hunger },
        );
        if entity.mind.is_some() {
            let armor = entity
                .mind
                .as_ref()
                .map(|mind| armor_rating(&mind.inventory))
                .unwrap_or(0.0);
            spawn_stat_bar(
                panel,
                font,
                loc.get("ui.bar_armor.text"),
                armor,
                ARMOR_RATING_MAX,
                style::BAR_ARMOR,
                InspectorBarFill { owner: owner_id, kind: BarValue::Armor },
                InspectorBarValueText { owner: owner_id, kind: BarValue::Armor },
            );

            for (area, label_key, count) in SECTIONS {
                let label = loc.get(label_key);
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

/// Слот инвентаря существа: общий виджет слота.
fn spawn_inspector_slot(
    row: &mut ChildSpawnerCommands,
    owner: u64,
    area: SlotArea,
    index: usize,
    font: &UiFont,
) {
    spawn_item_slot(row, font, InspectorSlot { owner, area, index }, 1.0, "");
}
