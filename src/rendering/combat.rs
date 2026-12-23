//! Рендер боевой системы: эффекты оружия, снаряды в полёте, воткнутые копья.
//!
//! Бой считается в симуляции (`simulation/combat.rs`); здесь только
//! визуализация. Эффекты оружия — косметика по сообщению `WeaponFx`
//! (дуга лезвия и выпад уходят и на промахе). Снаряды и воткнутые копья
//! рисуются только для видимой области — как существа.
//!
//! Состав модуля:
//! - `weapon_fx` — эффекты оружия;
//! - `projectiles` — спрайты снарядов и воткнутых копий.

use bevy::platform::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::{Camera, Camera2d, Projection};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use bevy::prelude::*;
use bevy::sprite_render::{AlphaMode2d, ColorMaterial};

use crate::app::input::{WeaponFx, WeaponFxKind};
use crate::app::camera::update_camera_transforms;
use crate::app::state::{GameMode, GameState, SimTick, TickAccumulator, controlled_render_pos};
use crate::rendering::isometric::{WORLD_TILE_SIZE, world_position};
use crate::simulation::time::TICKS_PER_SEC;
use crate::simulation::{ItemKind, ProjectileKind, StuckSpear, TILE_SIZE};

use super::textures::{AtlasTexture, TextureAtlases};


mod projectiles;
mod weapon_fx;

pub(crate) use projectiles::FX_Z_LIFT;
pub(crate) use weapon_fx::WEAPON_HAND_LIFT;
use projectiles::{ProjectileSprites, SPRITE_ANGLE_OFFSET, StuckSpearSprites, atlas_sprite, update_projectile_sprites, update_stuck_spear_sprites};
use weapon_fx::{SwingFx, spawn_weapon_fx, update_weapon_fx};

/// Единичный квадрат с центром в нуле (для лески и прочих линий).
pub(crate) fn unit_quad_mesh() -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-0.5_f32, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
    );
    mesh.insert_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
    mesh
}

/// Плагин боевых визуализаций.
pub struct CombatFxPlugin;

impl Plugin for CombatFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SwingFx>()
            .init_resource::<ProjectileSprites>()
            .init_resource::<StuckSpearSprites>()
            .add_systems(
                Update,
                (spawn_weapon_fx, update_weapon_fx)
                    .chain()
                    .after(update_camera_transforms),
            )
            .add_systems(
                Update,
                (update_projectile_sprites, update_stuck_spear_sprites)
                    .after(SimTick)
                    .after(update_camera_transforms),
            );
    }
}
