//! Ввод режима игрока внутри шахты: выбор секции, прокопка туннеля и
//! добыча по зажатой ЛКМ.

use bevy::prelude::*;

use crate::app::input::player::HarvestHold;
use crate::app::state::CommandQueueRes;
use crate::simulation::commands::Command;
use crate::simulation::mine;
use crate::simulation::{TilePos, World};

/// Обрабатывает ЛКМ внутри шахты. Возвращает `true`, если ввод поглощён
/// механикой шахты и обычная добыча/ломание не должны срабатывать.
pub(crate) fn handle_inside_mine_click(
    world: &World,
    inside_mine: TilePos,
    tile: TilePos,
    keys: &ButtonInput<KeyCode>,
    placing_tunnel: bool,
    pressed: bool,
    just_pressed: bool,
    delta_secs: f32,
    hold: &mut HarvestHold,
    queue: &mut CommandQueueRes,
) -> bool {
    if !pressed {
        hold.reset();
        return true;
    }
    if placing_tunnel {
        if just_pressed && mine::mine_can_expand(world, inside_mine, tile) {
            queue.0.push(Command::PlayerExpandMine { pos: tile });
        }
        hold.reset();
        return true;
    }
    if keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
        if just_pressed && mine::mine_territory_contains(world, inside_mine, tile) {
            queue.0.push(Command::PlayerSelectMineSection { pos: tile });
        }
        hold.reset();
        return true;
    }
    if just_pressed {
        queue.0.push(Command::PlayerMine);
        hold.start();
        return true;
    }
    if hold.ready_after(delta_secs) {
        queue.0.push(Command::PlayerMine);
    }
    true
}
