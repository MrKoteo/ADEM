//! Категории инструментов и содержимое подменю: наборы кнопок базового
//! вида и открытых подменю, их иконки и русские названия для тултипов.

use crate::app::state::{GameState, HeightTool, LensKind, SimSpeed, Tool, ToolCategory};
use crate::simulation::entities::EntityKind;
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::tile::TileType;
use bevy::prelude::*;

use crate::ui::icons::UiIcons;

use super::{ButtonContent, PanelAction, PanelItem, PanelMenu};

/// Размещаемые тайлы в порядке кнопок (Empty не ставится).
const PLACEABLE_TILES: [TileType; 19] = [
    TileType::Water,
    TileType::DeepWater,
    TileType::Ocean,
    TileType::Sand,
    TileType::Dirt,
    TileType::Grass,
    TileType::ForestGrass,
    TileType::Stone,
    TileType::Mountain,
    TileType::Clay,
    TileType::Farmland,
    TileType::Moss,
    TileType::Mud,
    TileType::Podzol,
    TileType::Gravel,
    TileType::Ice,
    TileType::River,
    TileType::Lava,
    TileType::Cobblestone,
];

/// Кисти высот в порядке кнопок категории Height.
const HEIGHT_TOOLS: [HeightTool; 3] = [
    HeightTool::Raise,
    HeightTool::Lower,
    HeightTool::Smooth,
];

/// Инструмент категории по индексу в сетке. Постройки — только в категории
/// Buildings, объекты — в Objects.
fn tool_at(category: ToolCategory, index: usize) -> Option<Tool> {
    match category {
        ToolCategory::Tiles => PLACEABLE_TILES.get(index).copied().map(Tool::Tile),
        ToolCategory::Objects => ObjectKind::ALL.get(index).copied().map(Tool::Object),
        ToolCategory::Buildings => BuildingKind::ALL.get(index).copied().map(Tool::Building),
        ToolCategory::Entities => EntityKind::ALL.get(index).copied().map(Tool::Entity),
        ToolCategory::Height => HEIGHT_TOOLS.get(index).copied().map(Tool::Height),
    }
}

/// Подпись кнопки кисти высот (короткая, для квадратной кнопки).
fn height_tool_label(tool: HeightTool) -> &'static str {
    match tool {
        HeightTool::Raise => "+",
        HeightTool::Lower => "−",
        HeightTool::Smooth => "≈",
    }
}

/// Иконка кнопки категории в базовом виде панели.
fn category_icon(category: ToolCategory, icons: &UiIcons) -> &Handle<Image> {
    match category {
        ToolCategory::Tiles => icons.tile(TileType::Grass),
        ToolCategory::Objects => icons.object(ObjectKind::Tree),
        ToolCategory::Buildings => icons.object(ObjectKind::Building(BuildingKind::Campfire)),
        ToolCategory::Entities => icons.entity(EntityKind::Wolf),
        ToolCategory::Height => icons.tile(TileType::Mountain),
    }
}

// --- Названия для тултипов ---

/// Русское название тайла (тултипы панели редактора).
pub(crate) fn tile_name(kind: TileType) -> &'static str {
    match kind {
        TileType::Empty => "Пустота",
        TileType::Water => "Вода",
        TileType::Sand => "Песок",
        TileType::Dirt => "Земля",
        TileType::Grass => "Трава",
        TileType::ForestGrass => "Лесная трава",
        TileType::Stone => "Камень",
        TileType::Clay => "Глина",
        TileType::Farmland => "Пашня",
        TileType::DeepWater => "Глубокая вода",
        TileType::Ocean => "Океан",
        TileType::Mountain => "Гора",
        TileType::Moss => "Мох",
        TileType::Mud => "Грязь",
        TileType::Podzol => "Подзол",
        TileType::Gravel => "Гравий",
        TileType::Ice => "Лёд",
        TileType::River => "Река",
        TileType::Lava => "Лава",
        TileType::Cobblestone => "Булыжник",
    }
}

/// Русское название природного объекта или постройки.
pub(crate) fn object_kind_name(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Tree => "Дерево",
        ObjectKind::Bush => "Куст",
        ObjectKind::Rock => "Валун",
        ObjectKind::AppleTree => "Яблоня",
        ObjectKind::CherryBush => "Вишнёвый куст",
        ObjectKind::Building(kind) => crate::ui::construction::building_name(kind),
    }
}

/// Русское название вида существ.
pub(crate) fn entity_kind_name(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Wolf => "Волк",
        EntityKind::Human => "Человек",
        EntityKind::Rabbit => "Кролик",
    }
}

/// Название кнопки панели для тултипа. `None` — тултип не нужен: плитки
/// времени (пауза, скорость) подписаны сами.
pub(crate) fn panel_action_tooltip(action: &PanelAction) -> Option<&'static str> {
    match action {
        PanelAction::TogglePause | PanelAction::SetSpeed(_) => None,
        PanelAction::OpenMenu(PanelMenu::Speed) => None,
        PanelAction::OpenMenu(PanelMenu::Tools(category)) => Some(match category {
            ToolCategory::Tiles => "Тайлы",
            ToolCategory::Objects => "Объекты",
            ToolCategory::Buildings => "Постройки",
            ToolCategory::Entities => "Существа",
            ToolCategory::Height => "Высота",
        }),
        PanelAction::OpenMenu(PanelMenu::Lenses) => Some("Линзы карты"),
        PanelAction::Back => Some("Назад"),
        PanelAction::SelectTool(tool) => Some(match tool {
            Tool::Tile(kind) => tile_name(*kind),
            Tool::Object(kind) => object_kind_name(*kind),
            Tool::Building(kind) => crate::ui::construction::building_name(*kind),
            Tool::Entity(kind) => entity_kind_name(*kind),
            Tool::Height(HeightTool::Raise) => "Поднять высоту",
            Tool::Height(HeightTool::Lower) => "Опустить высоту",
            Tool::Height(HeightTool::Smooth) => "Сгладить высоту",
        }),
        PanelAction::ToggleLens(kind) => Some(match kind {
            LensKind::Sentients => "Разумные существа",
            LensKind::Buildings => "Постройки",
        }),
    }
}

// --- Содержимое кнопок ---

/// Базовые кнопки: пауза, скорость, тайлы, объекты, существа.
pub(crate) fn base_items<'a>(
    state: &GameState,
    icons: &'a UiIcons,
) -> impl Iterator<Item = PanelItem<'a>> + 'a {
    let pause_icon = if state.paused {
        icons.play()
    } else {
        icons.pause()
    };
    let speed_label = state.speed.label();
    let pause = std::iter::once(PanelItem {
        action: PanelAction::TogglePause,
        content: ButtonContent::Pause(pause_icon),
    });
    // Кнопка скорости показывает текущее значение, подменю — все.
    let speed = std::iter::once(PanelItem {
        action: PanelAction::OpenMenu(PanelMenu::Speed),
        content: ButtonContent::Text(speed_label),
    });
    let categories = ToolCategory::ALL.into_iter().map(move |category| PanelItem {
        action: PanelAction::OpenMenu(PanelMenu::Tools(category)),
        content: ButtonContent::Icon(category_icon(category, icons)),
    });
    // Линзы карты: отдельное подменю переключателей (не инструменты —
    // клик по карте ничего не ставит).
    let lenses = std::iter::once(PanelItem {
        action: PanelAction::OpenMenu(PanelMenu::Lenses),
        content: ButtonContent::Icon(icons.entity(EntityKind::Human)),
    });
    pause.chain(speed).chain(categories).chain(lenses)
}

/// Элемент открытого подменю по индексу в порядке кнопок.
fn menu_item_at(menu: PanelMenu, index: usize, icons: &UiIcons) -> Option<PanelItem<'_>> {
    match menu {
        PanelMenu::Speed => {
            let speed = *SimSpeed::all().get(index)?;
            Some(PanelItem {
                action: PanelAction::SetSpeed(speed),
                content: ButtonContent::Text(speed.label()),
            })
        }
        PanelMenu::Tools(category) => {
            let tool = tool_at(category, index)?;
            let content = match tool {
                Tool::Tile(kind) => ButtonContent::Icon(icons.tile(kind)),
                Tool::Object(kind) => ButtonContent::Icon(icons.object(kind)),
                Tool::Building(kind) => {
                    ButtonContent::Icon(icons.object(ObjectKind::Building(kind)))
                }
                Tool::Entity(kind) => ButtonContent::Icon(icons.entity(kind)),
                Tool::Height(height_tool) => {
                    ButtonContent::Text(height_tool_label(height_tool))
                }
            };
            Some(PanelItem {
                action: PanelAction::SelectTool(tool),
                content,
            })
        }
        PanelMenu::Lenses => {
            let (kind, handle) = match index {
                0 => (LensKind::Sentients, icons.entity(EntityKind::Human)),
                1 => (
                    LensKind::Buildings,
                    icons.object(ObjectKind::Building(BuildingKind::Campfire)),
                ),
                _ => return None,
            };
            Some(PanelItem {
                action: PanelAction::ToggleLens(kind),
                content: ButtonContent::Icon(handle),
            })
        }
    }
}

/// Элементы открытого подменю в порядке кнопок.
pub(crate) fn menu_items<'a>(
    menu: PanelMenu,
    icons: &'a UiIcons,
) -> impl Iterator<Item = PanelItem<'a>> + 'a {
    let mut index = 0;
    std::iter::from_fn(move || {
        let item = menu_item_at(menu, index, icons)?;
        index += 1;
        Some(item)
    })
}
