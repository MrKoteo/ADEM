//! Перерисовка окон инспектора из живой симуляции: полосы, слоты,
//! подписи, подсветка наведения и рамка активного окна.

use std::fmt::Write as _;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::app::state::{CommandQueueRes, GameState};
use crate::simulation::armor::{ARMOR_RATING_MAX, rating as armor_rating};
use crate::simulation::commands::Command;
use crate::simulation::hunger::HUNGER_MAX;
use crate::simulation::items::ItemStack;
use crate::ui::bottom_panel::FitDone;
use crate::ui::icons::UiIcons;
use crate::ui::style;
use crate::ui::window::WindowCloseButton;
use crate::ui::set_text_if_neq;

use super::layout::{
    BarValue, InspectorBarFill, InspectorBarValueText, InspectorInfoText,
    InspectorKnowledgeText, InspectorRoleButton, InspectorRoleText, InspectorSlotCount,
    InspectorSlotVisual, format_bar_value,
};
use super::{InspectorRoot, InspectorSlot, InspectorUi};

/// Обновляет заполнение и числовые подписи полос HP/голода/брони.
pub(crate) fn refresh_inspector_stats(
    state: Res<GameState>,
    mut fills: Query<(&InspectorBarFill, &mut Node)>,
    value_texts: Query<(Entity, &InspectorBarValueText)>,
    mut texts: Query<&mut Text>,
) {
    let Some(world) = state.world.as_ref() else {
        return;
    };
    for (fill, mut node) in &mut fills {
        let Some(entity) = world.entities.get(fill.owner) else {
            continue;
        };
        let (value, max) = bar_amount(entity, fill.kind);
        let ratio = if max > 0.0 {
            (value / max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let want = Val::Percent(ratio * 100.0);
        if node.width != want {
            node.width = want;
        }
    }
    for (entity, marker) in &value_texts {
        let Some(sim) = world.entities.get(marker.owner) else {
            continue;
        };
        let Ok(text) = texts.get_mut(entity) else {
            continue;
        };
        let (value, max) = bar_amount(sim, marker.kind);
        let want = format_bar_value(value, max);
        set_text_if_neq(text, &want);
    }
}

fn bar_amount(entity: &crate::simulation::entities::SimEntity, kind: BarValue) -> (f32, f32) {
    match kind {
        BarValue::Hp => (entity.hp, entity.kind.max_hp()),
        BarValue::Hunger => (entity.hunger.value(), HUNGER_MAX),
        BarValue::Armor => (
            entity
                .mind
                .as_ref()
                .map(|mind| armor_rating(&mind.inventory))
                .unwrap_or(0.0),
            ARMOR_RATING_MAX,
        ),
    }
}

/// Обновляет иконки и счётчики слотов инвентаря своего существа.
pub(crate) fn refresh_inspector_slots(
    mut commands: Commands,
    state: Res<GameState>,
    icons: Res<UiIcons>,
    slots: Query<(&InspectorSlot, &Children)>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut Text, With<InspectorSlotCount>>,
    mut scratch: Local<String>,
) {
    let Some(world) = state.world.as_ref() else {
        return;
    };
    // Пустой слот — прозрачная 1×1 текстура из `ImageNode::default()`.
    let empty_icon = ImageNode::default().image;
    for (slot, children) in &slots {
        let stack = world
            .entities
            .get(slot.owner)
            .and_then(|entity| entity.mind.as_ref())
            .and_then(|mind| mind.inventory.get(slot.slot_ref()));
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

/// Общая перерисовка содержимого слота инспектора: иконка и счётчик
/// меняются только при реальной разнице, хендл иконки клонируется лишь
/// при смене (без лишних refcount-операций каждый кадр).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_item_slot(
    commands: &mut Commands,
    children: &Children,
    images: &mut Query<&mut ImageNode>,
    texts: &mut Query<&mut Text, With<InspectorSlotCount>>,
    icons: &UiIcons,
    stack: Option<ItemStack>,
    empty_icon: &Handle<Image>,
    scratch: &mut String,
) {
    for child in children.iter() {
        if let Ok(mut image) = images.get_mut(child) {
            let want_icon = stack
                .map(|stack| icons.item(stack.kind))
                .unwrap_or(empty_icon);
            if &image.image != want_icon {
                image.image = want_icon.clone();
                commands.entity(child).remove::<FitDone>();
            }
        }
        if let Ok(mut text) = texts.get_mut(child) {
            scratch.clear();
            if let Some(stack) = stack.filter(|stack| stack.count > 1) {
                let _ = write!(scratch, "{}", stack.count);
            }
            if text.as_str() != scratch.as_str() {
                text.0.clear();
                text.0.push_str(scratch);
            }
        }
    }
}

/// Обновляет строки пола/возраста, роли и изучения.
pub(crate) fn refresh_inspector_info(
    state: Res<GameState>,
    info_texts: Query<(Entity, &InspectorInfoText)>,
    role_texts: Query<(Entity, &InspectorRoleText)>,
    knowledge_texts: Query<(Entity, &InspectorKnowledgeText)>,
    mut texts: Query<&mut Text>,
    mut scratch: Local<String>,
) {
    let Some(world) = state.world.as_ref() else {
        return;
    };
    for (entity, marker) in &info_texts {
        let Some(sim) = world.entities.get(marker.owner) else {
            continue;
        };
        let Ok(text) = texts.get_mut(entity) else {
            continue;
        };
        let want = format!(
            "Пол: {} · Возраст: {} / {} лет",
            sim.gender.label(),
            sim.age_years(),
            sim.lifespan_years()
        );
        set_text_if_neq(text, &want);
    }
    for (entity, marker) in &role_texts {
        let Some(mind) = world.entities.get(marker.owner).and_then(|sim| sim.mind.as_ref()) else {
            continue;
        };
        let Ok(text) = texts.get_mut(entity) else {
            continue;
        };
        let want = format!("Роль: {}", mind.social_role.label());
        set_text_if_neq(text, &want);
    }
    for (entity, marker) in &knowledge_texts {
        let Some(mind) = world.entities.get(marker.owner).and_then(|sim| sim.mind.as_ref()) else {
            continue;
        };
        let Ok(text) = texts.get_mut(entity) else {
            continue;
        };
        scratch.clear();
        let _ = write!(
            scratch,
            "Изучено: {}/{}",
            mind.knowledge.count(),
            world.knowledge.len()
        );
        if let Some(index) = mind.studying
            && let Some(info) = world.knowledge.get(index)
        {
            let _ = write!(scratch, " · Изучает: {}", info.name);
        }
        set_text_if_neq(text, scratch.as_str());
    }
}

/// Подсветка наведения на слотах/кнопках и рамка активного окна.
pub(crate) fn update_interactive_visuals(
    inspector: Res<InspectorUi>,
    mut visuals: ParamSet<(
        Query<(&Hovered, &mut BackgroundColor, &mut BorderColor), With<InspectorSlotVisual>>,
        Query<(&Hovered, &mut BackgroundColor), With<InspectorRoleButton>>,
        Query<(&WindowCloseButton, &Hovered, &mut BackgroundColor)>,
        Query<(Entity, &InspectorRoot, &mut BorderColor)>,
    )>,
) {
    {
        let mut slots = visuals.p0();
        for (hovered, mut background, mut border) in &mut slots {
            let hovered = hovered.get();
            let want_bg = if hovered {
                style::SLOT_HOVER
            } else {
                style::SLOT_BACKGROUND
            };
            if background.0 != want_bg {
                background.0 = want_bg;
            }
            let want_border = BorderColor::all(if hovered {
                style::SLOT_BORDER_HOVER
            } else {
                style::BORDER
            });
            if *border != want_border {
                *border = want_border;
            }
        }
    }
    {
        let mut buttons = visuals.p1();
        for (hovered, mut background) in &mut buttons {
            let want = if hovered.get() {
                style::WINDOW_SURFACE_HOVER
            } else {
                style::WINDOW_SURFACE
            };
            if background.0 != want {
                background.0 = want;
            }
        }
    }
    {
        let mut close_buttons = visuals.p2();
        for (_, hovered, mut background) in &mut close_buttons {
            let want = if hovered.get() {
                style::CLOSE_HOVER
            } else {
                Color::NONE
            };
            if background.0 != want {
                background.0 = want;
            }
        }
    }
    let active = inspector.active_root();
    let mut roots = visuals.p3();
    for (entity, _, mut border) in &mut roots {
        let want = BorderColor::all(if Some(entity) == active {
            style::WINDOW_BORDER_ACTIVE
        } else {
            style::WINDOW_BORDER
        });
        if *border != want {
            *border = want;
        }
    }
}

/// Клик по кнопке роли циклически меняет её через команду симуляции.
pub(crate) fn on_role_activated(
    activate: On<Activate>,
    buttons: Query<&InspectorRoleButton>,
    state: Res<GameState>,
    mut queue: ResMut<CommandQueueRes>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let Some(current) = world
        .entities
        .get(button.id)
        .and_then(|entity| entity.mind.as_ref())
        .map(|mind| mind.social_role)
    else {
        return;
    };
    queue.0.push(Command::SetRole {
        id: button.id,
        role: current.next(),
    });
}
