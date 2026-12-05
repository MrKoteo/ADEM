//! Рендер рыбалки: тонкая чёрная леска от удочки к поплавку, поплавок и
//! всплеск при клёве.
//!
//! Симуляция хранит только состояние заброса (`HumanMind::fishing`); здесь
//! оно превращается в две сущности — линию (`Mesh2d`) и поплавок
//! (`Sprite` из атласа частиц). Обе обновляются каждый кадр: леска следует
//! за интерполированной позицией игрока, поплавок стоит на воде и качается.
//! Всплеск при клёве уходит в общий `ParticleSpawner`.

use bevy::camera::{Camera, Camera2d, Projection};
use bevy::prelude::*;
use bevy::sprite_render::{AlphaMode2d, ColorMaterial};

use crate::app::camera::update_camera_transforms;
use crate::app::state::{GameMode, GameState, SimTick, TickAccumulator, controlled_render_pos};
use crate::simulation::TILE_SIZE;

use super::combat::{FX_Z_LIFT, WEAPON_HAND_LIFT, unit_quad_mesh};
use super::isometric::world_position;
use super::particles::{ParticleSpawner, spawn_particles};
use super::textures::{ParticleKind, TextureAtlases};

/// Толщина лески на экране, пикселей. Мировая толщина пересчитывается из
/// масштаба камеры каждый кадр, чтобы линия не жирнела при зуме.
const LINE_SCREEN_PX: f32 = 1.0;
/// Цвет лески
const LINE_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.8);
/// Размер поплавка относительно тайла.
const BOBBER_SIZE_TILES: f32 = 0.24;
/// Амплитуда покачивания поплавка на воде, тайлов.
const BOBBER_BOB_TILES: f32 = 0.04;
/// Глубина просадки поплавка при клёве, тайлов.
const BOBBER_DIP_TILES: f32 = 0.22;
/// Длительность просадки при клёве, секунд.
const BITE_DIP_SECS: f32 = 0.35;
/// Цвет брызг при клёве (умножение на текстуру всплеска).
const SPLASH_COLOR: Color = Color::srgba(0.5, 0.75, 1.0, 0.75);

/// Живые визуалы рыбалки: две сущности и общие ассеты линии.
#[derive(Resource, Default)]
struct FishingVisuals {
    line: Option<Entity>,
    bobber: Option<Entity>,
    line_mesh: Option<Handle<Mesh>>,
    line_material: Option<Handle<ColorMaterial>>,
    /// Тик последнего показанного клёва: смена значения запускает всплеск.
    last_bite_tick: u64,
    /// Остаток просадки поплавка, секунд.
    dip: f32,
}

/// Синхронизирует леску и поплавок с состоянием рыбалки захваченного
/// существа.
fn update_fishing_visuals(
    mut commands: Commands,
    state: Res<GameState>,
    acc: Res<TickAccumulator>,
    time: Res<Time>,
    cameras: Query<(&Camera, &Transform, &Projection), With<Camera2d>>,
    atlases: Option<Res<TextureAtlases>>,
    mut visuals: ResMut<FishingVisuals>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut spawner: ResMut<ParticleSpawner>,
) {
    // Во время фонового сохранения мир временно в потоке: не трогаем
    // визуалы, они показывают замороженный кадр.
    let Some(world) = state.world.as_ref() else {
        if state.saving {
            return;
        }
        clear(&mut commands, &mut visuals);
        return;
    };

    let fishing = if state.mode == GameMode::Player {
        state
            .controlled_entity()
            .and_then(|entity| entity.mind.as_ref())
            .and_then(|mind| mind.fishing)
    } else {
        None
    };
    let Some(fishing) = fishing else {
        visuals.last_bite_tick = 0;
        visuals.dip = 0.0;
        clear(&mut commands, &mut visuals);
        return;
    };
    let Some(atlases) = atlases else {
        return;
    };
    let Ok((_camera, camera_transform, projection)) = cameras.single() else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let Some(player) = state
        .controlled_entity()
        .map(|entity| controlled_render_pos(entity, &acc))
    else {
        return;
    };

    let camera_rotation = camera_transform.rotation;
    let player_world = world_position(world, Vec2::new(player.x, player.y));
    // Удочка в руках: та же точка, что у копья и лука (не голова).
    let rod_tip = player_world + camera_rotation * (Vec3::Z * FX_Z_LIFT + Vec3::Y * WEAPON_HAND_LIFT);
    let bobber_base = world_position(
        world,
        Vec2::new(fishing.bobber.x as f32 + 0.5, fishing.bobber.y as f32 + 0.5),
    ) + camera_rotation * Vec3::Z * FX_Z_LIFT;

    // Новый клёв: всплеск частиц и просадка поплавка.
    if fishing.bite_tick != 0 && fishing.bite_tick != visuals.last_bite_tick {
        visuals.last_bite_tick = fishing.bite_tick;
        visuals.dip = BITE_DIP_SECS;
        spawner.burst(
            ParticleKind::WaterSplash,
            bobber_base,
            camera_rotation,
            6,
            TILE_SIZE * 3.0,
            0.55,
            TILE_SIZE * 0.18,
            SPLASH_COLOR,
        );
    }
    visuals.dip = (visuals.dip - time.delta_secs()).max(0.0);

    // Покачивание на воде + просадка при клёве.
    let idle = (time.elapsed_secs() * 2.0).sin() * TILE_SIZE * BOBBER_BOB_TILES;
    let dip = if visuals.dip > 0.0 {
        let progress = 1.0 - visuals.dip / BITE_DIP_SECS;
        (progress * std::f32::consts::PI).sin() * TILE_SIZE * BOBBER_DIP_TILES
    } else {
        0.0
    };
    let bobber_pos = bobber_base + camera_rotation * Vec3::Y * (idle - dip);

    // Линия: единичный квад, растянутый от кончика удочки до поплавка.
    // Меш и материал создаются один раз и переиспользуются.
    let line_mesh = visuals
        .line_mesh
        .get_or_insert_with(|| meshes.add(unit_quad_mesh()))
        .clone();
    let line_material = visuals
        .line_material
        .get_or_insert_with(|| {
            materials.add(ColorMaterial {
                color: LINE_COLOR,
                alpha_mode: AlphaMode2d::Blend,
                ..default()
            })
        })
        .clone();

    // Проекция на плоскость экрана: в изометрии разница по глубине
    // (локальная Z) не должна растягивать линию, иначе поплавок «проезжает»
    // по вертикали почти вдвое дальше, чем нужно.
    let line_vector = camera_rotation.inverse() * (bobber_pos - rod_tip);
    let projected = Vec2::new(line_vector.x, line_vector.y);
    let length = projected.length();
    let angle = projected.y.atan2(projected.x);
    let width = (LINE_SCREEN_PX * ortho.scale).clamp(0.05, 8.0);
    let line_transform = Transform::from_translation((rod_tip + bobber_pos) * 0.5)
        .with_rotation(camera_rotation * Quat::from_rotation_z(angle))
        .with_scale(Vec3::new(length.max(0.001), width, 1.0));

    match visuals.line {
        Some(entity) => {
            commands.entity(entity).insert(line_transform);
        }
        None => {
            let entity = commands
                .spawn((
                    Mesh2d(line_mesh),
                    MeshMaterial2d(line_material),
                    line_transform,
                ))
                .id();
            visuals.line = Some(entity);
        }
    }

    // Поплавок — спрайт из отдельного атласа частиц, развёрнутый к камере.
    let bobber_texture = atlases.particle(ParticleKind::FishingHook);
    let bobber_sprite = Sprite {
        image: atlases.image(bobber_texture).clone(),
        texture_atlas: Some(TextureAtlas {
            layout: atlases.layout(bobber_texture).clone(),
            index: bobber_texture.index as usize,
        }),
        custom_size: Some(Vec2::splat(TILE_SIZE * BOBBER_SIZE_TILES)),
        ..default()
    };
    let bobber_transform = Transform::from_translation(bobber_pos + camera_rotation * Vec3::Z * 0.01)
        .with_rotation(camera_rotation);
    match visuals.bobber {
        Some(entity) => {
            commands.entity(entity).insert((bobber_sprite, bobber_transform));
        }
        None => {
            let entity = commands.spawn((bobber_sprite, bobber_transform)).id();
            visuals.bobber = Some(entity);
        }
    }
}

/// Снимает леску и поплавок; общие меш и материал остаются в ресурсе.
fn clear(commands: &mut Commands, visuals: &mut FishingVisuals) {
    if let Some(entity) = visuals.line.take() {
        commands.entity(entity).despawn();
    }
    if let Some(entity) = visuals.bobber.take() {
        commands.entity(entity).despawn();
    }
}

/// Плагин визуализации рыбалки.
pub struct FishingPlugin;

impl Plugin for FishingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FishingVisuals>().add_systems(
            Update,
            update_fishing_visuals
                .after(SimTick)
                .after(update_camera_transforms)
                .before(spawn_particles),
        );
    }
}
