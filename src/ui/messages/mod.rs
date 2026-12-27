//! Система сообщений игроку: общий канал очереди и actionbar.

pub mod actionbar;

use bevy::prelude::*;

use crate::app::localization::Localization;
use crate::app::state::{GameState, PlayerNotices};
use crate::simulation::mine;
use crate::simulation::notices::WorldNotice;
use crate::simulation::prospecting;
use crate::simulation::tile::ResourceKind;

pub struct MessagesPlugin;

impl Plugin for MessagesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(actionbar::ActionbarPlugin)
            .add_systems(Update, collect_notices.before(actionbar::update_actionbar));
    }
}

/// Имя ресурса для строки сообщения (ключ локализации предмета).
fn resource_name_key(kind: ResourceKind) -> Option<&'static str> {
    match kind {
        ResourceKind::Copper => Some("item.raw_copper.name"),
        ResourceKind::Tin => Some("item.raw_tin.name"),
        _ => None,
    }
}

/// Переводит уведомления симуляции в сообщения actionbar для
/// контролируемого существа.
fn collect_notices(
    mut pending: ResMut<PlayerNotices>,
    state: Res<GameState>,
    localization: Res<Localization>,
    actionbar: Option<ResMut<actionbar::ActionbarUi>>,
) {
    let Some(mut actionbar) = actionbar else {
        pending.0.clear();
        return;
    };
    let controlled = state.controlled;
    for notice in pending.0.drain(..) {
        if Some(notice.actor()) != controlled {
            continue;
        }
        let text = match notice {
            WorldNotice::ProspectFound { deposits, .. } => {
                let mut parts = Vec::with_capacity(deposits.len());
                for (kind, amount) in deposits {
                    let Some(key) = resource_name_key(kind) else {
                        continue;
                    };
                    let percent = format!("{:.1}", prospecting::content_percent(amount));
                    parts.push(localization.format(
                        "ui.actionbar_prospect_entry.text",
                        &[localization.get(key), &percent],
                    ));
                }
                parts.join(", ")
            }
            WorldNotice::ProspectNone { .. } => {
                localization.get("ui.actionbar_prospect_none.text").to_string()
            }
            WorldNotice::ToolTooWeak { .. } => {
                localization.get("ui.actionbar_tool_too_weak.text").to_string()
            }
            WorldNotice::PickaxeRequired { .. } => {
                let efficiency = format!("{:.1}", mine::MINE_MIN_PICKAXE_EFFICIENCY);
                localization.format("ui.actionbar_pickaxe_required.text", &[&efficiency])
            }
            WorldNotice::InventoryFull { .. } => {
                localization.get("ui.actionbar_inventory_full.text").to_string()
            }
            WorldNotice::NotEnoughMaterials { .. } => {
                localization.get("ui.actionbar_not_enough_materials.text").to_string()
            }
        };
        if !text.is_empty() {
            actionbar.push(text);
        }
    }
}
