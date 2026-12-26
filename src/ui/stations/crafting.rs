//! Сетка крафта станции 3×3 и кузнечный стол: временные UI-ячейки
//! (возвращаются в инвентарь при закрытии окна), подбор рецепта по
//! категориям станции, слот результата с массовым крафтом.

use bevy::input::mouse::MouseButton;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::app::localization::Localization;
use crate::app::state::{CommandQueueRes, GameState};
use crate::simulation::commands::Command;
use crate::simulation::crafts::{CrafterKind, GRID_SLOTS};
use crate::simulation::items::{ItemKind, ItemStack};
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::KnowledgeSet;
use crate::ui::bottom_panel::FitIcon;
use crate::ui::icons::UiIcons;
use crate::ui::inventory::{craft_result_click, CraftingUi, ICON_BOX, SLOT_GAP, SLOT_SIZE};
use crate::ui::stations::shared::{
    paint_slot, spawn_addressed_slot, spawn_craft_slot, StationResultSlot, StationSlotCount,
    StationToolSlot,
};
use crate::ui::style;
use crate::ui::{CraftBookRes, UiFont};

use super::StationUi;

/// Группы рецептов станции (верстак наследует ручные, кузнечный — свои).
pub fn station_categories(kind: ObjectKind) -> &'static [CrafterKind] {
    let Some(kind) = kind.building_kind() else {
        return &[];
    };
    match kind {
        BuildingKind::Workshop => CrafterKind::Workshop.recipe_chain(),
        BuildingKind::SmithingTable => CrafterKind::SmithingTable.recipe_chain(),
        _ => &[],
    }
}

/// Слоты инструментов кузнечного стола (ряд из четырёх).
pub(crate) fn spawn_smithing_tools(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    loc: &Localization,
) {
    panel
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(4.0),
            ..default()
        })
        .with_children(|block| {
            block.spawn((
                Text::new(loc.get("ui.tools.text")),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 13.0.into(),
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
                    for index in 0..4 {
                        spawn_addressed_slot::<StationToolSlot>(row, index, font);
                    }
                });
        });
}

/// Сетка крафта станции 3×3 + слот результата.
pub(crate) fn spawn_station_crafting(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    loc: &Localization,
) {
    panel
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(4.0),
            ..default()
        })
        .with_children(|block| {
            block.spawn((
                Text::new(loc.get("ui.craft.text")),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 13.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
            ));
            block
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(12.0),
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|row| {
                    row.spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(SLOT_GAP),
                        ..default()
                    })
                    .with_children(|grid| {
                        let mut idx = 0usize;
                        for _ in 0..3 {
                            grid.spawn(Node {
                                flex_direction: FlexDirection::Row,
                                column_gap: Val::Px(SLOT_GAP),
                                ..default()
                            })
                            .with_children(|r| {
                                for _ in 0..3 {
                                    let i = idx;
                                    idx += 1;
                                    spawn_craft_slot(r, i, font);
                                }
                            });
                        }
                    });
                    spawn_station_result(row, font);
                });
        });
}

/// Слот результата станции.
fn spawn_station_result(row: &mut ChildSpawnerCommands, font: &UiFont) {
    row.spawn((
        Button,
        Node {
            width: Val::Px(SLOT_SIZE),
            height: Val::Px(SLOT_SIZE),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(style::SURFACE),
        BorderColor::all(style::BORDER),
        Hovered::default(),
        StationResultSlot,
    ))
    .with_children(|slot| {
        slot.spawn((ImageNode::default(), Node::default()))
            .insert(FitIcon { box_px: ICON_BOX });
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
                font_size: 12.0.into(),
                ..default()
            },
            TextColor(style::TEXT),
            StationSlotCount,
        ));
    });
}

/// Кэш результата станции: рецепт пересчитывается только при смене
/// сетки, инструментов, вида станции или набора знаний.
#[derive(Default)]
pub(crate) struct StationResultCache {
    key: Option<(
        ObjectKind,
        [Option<ItemStack>; GRID_SLOTS],
        [Option<ItemKind>; 4],
        Option<KnowledgeSet>,
    )>,
    result: Option<ItemStack>,
    locked: bool,
}

/// Показывает в слоте результата станции предмет по текущей сетке и
/// инструментам (синий — доступен, красный — не изучен).
pub(crate) fn refresh_station_result(
    mut commands: Commands,
    station: Res<StationUi>,
    craft: Res<CraftingUi>,
    state: Res<GameState>,
    book: Res<CraftBookRes>,
    icons: Res<UiIcons>,
    mut cache: Local<StationResultCache>,
    mut results: Query<(&mut BorderColor, &Children), With<StationResultSlot>>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut Text>,
) {
    if !station.crafting_active() {
        return;
    }
    let Some(kind) = station.kind else {
        return;
    };
    let known = state.controlled_mind().map(|mind| mind.knowledge);
    let tools = [
        station.tools[0].map(|stack| stack.kind),
        station.tools[1].map(|stack| stack.kind),
        station.tools[2].map(|stack| stack.kind),
        station.tools[3].map(|stack| stack.kind),
    ];
    let key = (kind, craft.slots, tools, known);
    if cache.key != Some(key) {
        cache.key = Some(key);
        let held_tools: Vec<ItemKind> = tools.into_iter().flatten().collect();
        let recipe = book
            .0
            .matching_recipe_for(station_categories(kind), &craft.slots, &held_tools);
        cache.result = recipe.map(|recipe| recipe.result);
        cache.locked = recipe.is_some_and(|recipe| {
            let Some(known) = known else {
                return true;
            };
            let Some(world) = state.world.as_ref() else {
                return true;
            };
            !recipe.knowledge_satisfied(&known, &world.knowledge)
        });
    }
    let result = cache.result;
    let locked = cache.locked;
    for (mut border, children) in &mut results {
        paint_slot(
            &mut commands,
            &mut border,
            children,
            &mut images,
            &mut texts,
            &icons,
            result,
            result.is_some(),
        );
        if result.is_some() && locked {
            *border = BorderColor::all(style::RED);
        }
    }
}

/// Клик по слоту результата верстака/кузнечного стола: общие с инвентарём
/// правила — ЛКМ один крафт, Shift+ЛКМ максимум, Shift+ПКМ половина.
pub(crate) fn on_station_result_activated(
    activate: On<Activate>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    station: Res<StationUi>,
    mut craft: ResMut<CraftingUi>,
    book: Res<CraftBookRes>,
    mut state: ResMut<GameState>,
    mut queue: ResMut<CommandQueueRes>,
    results: Query<(), With<StationResultSlot>>,
) {
    if !results.contains(activate.entity) {
        return;
    }
    let left_click = mouse.just_released(MouseButton::Left);
    let right_click = mouse.just_released(MouseButton::Right);
    if !left_click && !right_click {
        return;
    }
    let Some(kind) = station.kind else {
        return;
    };
    let Some(p) = state.controlled_mind() else {
        return;
    };
    let known = p.knowledge;
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let held_tools: Vec<ItemKind> = station.tools.iter().flatten().map(|s| s.kind).collect();
    let Some(recipe) = book
        .0
        .matching_recipe_for(station_categories(kind), &craft.slots, &held_tools)
        .cloned()
    else {
        return;
    };
    if !recipe.knowledge_satisfied(&known, &world.knowledge) {
        return;
    }
    let Some(p) = state.controlled_mind_mut() else {
        return;
    };
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let crafted = craft_result_click(
        &recipe,
        &mut craft.slots,
        &mut p.inventory,
        left_click,
        right_click,
        shift,
    );
    if crafted > 0 {
        queue.0.push(Command::PlayerCraft { count: crafted });
    }
    if shift || left_click {
        craft.selected = None;
    }
}
