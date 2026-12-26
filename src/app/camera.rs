//! Фиксированная изометрическая 3D-камера: зум, панорамирование и следование за игроком.

use bevy::camera::{Camera, Camera2d, Camera3d, OrthographicProjection, Projection};
use bevy::input::mouse::{MouseButton, MouseMotion, MouseWheel};
use bevy::input_focus::InputFocus;
use bevy::light::cluster::ClusterConfig;
use bevy::prelude::*;
use bevy::ui_widgets::TextInput;

use crate::app::input::move_dir;
use crate::app::settings::Settings;
use crate::app::state::{GameMode, GameState, SimTick, TickAccumulator, controlled_render_pos};
use crate::rendering::isometric::{
    WORLD_TILE_SIZE, terrain_elevation, terrain_tile_from_viewport, world_position,
};
use crate::simulation::{TilePos, World};
use crate::ui::inventory::InventoryUi;
use crate::ui::pause_menu::BindingCapture;
use crate::ui::stations::StationUi;
use crate::ui::text_input_focused;

const ZOOM_MIN: f32 = 0.08;
const ZOOM_MAX: f32 = 200.0;
const ZOOM_STEP: f32 = 0.12;
const DEFAULT_SCALE: f32 = 2.0;
const CAMERA_YAW: f32 = 5.0 * std::f32::consts::FRAC_PI_4;
const CAMERA_PITCH: f32 = std::f32::consts::FRAC_PI_6;
const CAMERA_SPEED_SCREEN_FRACTION: f32 = 0.5;
const CAMERA_HEIGHT_SPRING_OMEGA: f32 = 20.0;

/// Точка, на которую направлены камеры; ориентация камеры фиксирована.
#[derive(Resource)]
pub(crate) struct CameraTarget {
    pub target: Vec3,
    height_velocity: f32,
    following_player: bool,
}

impl CameraTarget {
    fn new(world_size: u32) -> Self {
        let center = world_size as f32 * WORLD_TILE_SIZE * 0.5;
        Self {
            target: Vec3::new(center, center, 0.0),
            height_velocity: 0.0,
            following_player: false,
        }
    }

    /// Ставит камеру точно в центр мира (высота — поверхность). Вызывается
    /// один раз после перегенерации/загрузки мира и вручную по L.
    pub(crate) fn center_on_world(&mut self, world_size: u32, height: f32) {
        let center = world_size as f32 * WORLD_TILE_SIZE * 0.5;
        self.target = Vec3::new(center, center, height);
        self.height_velocity = 0.0;
        self.following_player = false;
    }

    fn stop_following(&mut self) {
        self.following_player = false;
        self.height_velocity = 0.0;
    }

    fn camera_transform(
        &self,
        distance: f32,
        orientation: &CameraOrientation,
    ) -> Transform {
        Transform {
            translation: self.target + orientation.direction * distance,
            rotation: orientation.rotation,
            ..default()
        }
    }
}

/// Тайл, реально видимый под центром вьюпорта: луч через центр экрана
/// пересекает поверхность рельефа с учётом высот, а не проекцию точки
/// прицела на плоскость. `None` — центр смотрит мимо мира.
pub(crate) fn viewport_center_tile(
    camera: &Camera,
    camera_transform: &Transform,
    world: &World,
) -> Option<TilePos> {
    let center = camera.logical_viewport_size()? * 0.5;
    let tile = terrain_tile_from_viewport(
        camera,
        &GlobalTransform::from(*camera_transform),
        center,
        world,
    )?;
    world.contains_tile(tile).then_some(tile)
}

#[derive(Resource)]
pub(crate) struct CameraOrientation {
    direction: Vec3,
    rotation: Quat,
    /// Горизонтальные оси камеры на плоскости земли (для панорамирования).
    ground_right: Vec3,
    ground_up: Vec3,
}

impl Default for CameraOrientation {
    fn default() -> Self {
        let (sin_yaw, cos_yaw) = CAMERA_YAW.sin_cos();
        let (sin_pitch, cos_pitch) = CAMERA_PITCH.sin_cos();
        let direction = Vec3::new(
            cos_yaw * cos_pitch,
            sin_yaw * cos_pitch,
            sin_pitch,
        );
        let rotation = Transform::from_translation(direction)
            .looking_at(Vec3::ZERO, Vec3::Z)
            .rotation;
        let ground_right = (rotation * Vec3::X).with_z(0.0).normalize_or_zero();
        let ground_up = (rotation * Vec3::Y).with_z(0.0).normalize_or_zero();

        Self {
            direction,
            rotation,
            ground_right,
            ground_up,
        }
    }
}

#[derive(Component)]
pub(crate) struct WorldCamera;

#[derive(Component)]
pub(crate) struct OverlayCamera;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(CameraTarget::new(256))
            .init_resource::<CameraOrientation>()
            .add_systems(Startup, spawn_camera)
            .add_systems(
                Update,
                (
                    zoom_system,
                    editor_move_system,
                    pan_system,
                    recenter_on_world_change,
                    center_camera_key,
                    follow_player,
                    update_camera_transforms,
                )
                    .chain()
                    .after(SimTick),
            );
    }
}

fn modal_menu_open(state: &GameState) -> bool {
    state.active_menu.is_some()
}

fn spawn_camera(
    mut commands: Commands,
    state: Res<GameState>,
    mut camera_target: ResMut<CameraTarget>,
    orientation: Res<CameraOrientation>,
) {
    *camera_target = CameraTarget::new(state.world_size.tiles());
    let distance = state.world_size.tiles() as f32 * WORLD_TILE_SIZE * 2.0;
    let transform = camera_target.camera_transform(distance, &orientation);
    let far = distance * 3.0;
    let projection = OrthographicProjection {
        scale: DEFAULT_SCALE, near: 0.1, far,
        ..OrthographicProjection::default_3d()
    };
    commands.spawn((
        Camera3d::default(),
        Camera {
            order: 0,
            ..default()
        },
        // Реальных 3D-светов нет: все материалы unlit, свет костра —
        // собственный шейдер оверлея. Один кластер на весь фрустум вместо
        // полной кластеризации света Bevy (~2% кадра). Вариант None здесь
        // нельзя: bevy 0.20.1 для активной камеры с None всё равно строит
        // dummy-текстуру нулевого размера и падает на validation error.
        ClusterConfig::Single,
        Projection::Orthographic(projection.clone()),
        transform,
        WorldCamera,
    ));
    commands.spawn((
        Camera2d,
        Camera {
            order: 1,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        Projection::Orthographic(projection),
        transform,
        OverlayCamera,
    ));
}

/// Зажат Shift или Ctrl: колесо управляет зумом, а не выбором слота
/// хотбара. Общая проверка для зума и хотбара.
pub(crate) fn zoom_modifier_pressed(keys: &ButtonInput<KeyCode>) -> bool {
    keys.any_pressed([
        KeyCode::ShiftLeft,
        KeyCode::ShiftRight,
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
    ])
}

pub(crate) fn zoom_system(
    mut query: Query<&mut Projection, With<WorldCamera>>,
    mut wheel: MessageReader<MouseWheel>,
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<GameState>,
    inventory: Res<InventoryUi>,
    station: Res<StationUi>,
    scroll_owned: Res<crate::ui::widgets::WheelOwnedByUi>,
) {
    if wheel.is_empty() {
        return;
    }
    if modal_menu_open(&state) || inventory.open || station.open
        || scroll_owned.0
        || (state.mode == GameMode::Player && !zoom_modifier_pressed(&keys))
    {
        wheel.clear();
        return;
    }
    let delta: f32 = wheel.read().map(|event| event.y).sum();
    if delta.abs() < f32::EPSILON {
        return;
    }
    for mut projection in &mut query {
        let Projection::Orthographic(ortho) = &*projection else {
            continue;
        };
        let next_scale = (ortho.scale * (1.0 - delta * ZOOM_STEP)).clamp(ZOOM_MIN, ZOOM_MAX);
        if next_scale == ortho.scale {
            continue;
        }
        if let Projection::Orthographic(ortho) = &mut *projection {
            ortho.scale = next_scale;
        }
    }
}

fn editor_move_system(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    state: Res<GameState>,
    capture: Res<BindingCapture>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
    cameras: Query<(&Camera, &Projection), With<WorldCamera>>,
    orientation: Res<CameraOrientation>,
    mut camera_target: ResMut<CameraTarget>,
) {
    if state.mode != GameMode::Observer || modal_menu_open(&state) {
        return;
    }
    if capture.0.is_some() || text_input_focused(&focus, &text_inputs) {
        return;
    }
    let (dx, dy) = move_dir(&keys, &settings);
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    let Ok((camera, projection)) = cameras.single() else {
        return;
    };
    let scale = match projection {
        Projection::Orthographic(ortho) => ortho.scale,
        _ => DEFAULT_SCALE,
    };
    let viewport_height = camera
        .logical_viewport_size()
        .map(|size| size.y * scale)
        .unwrap_or(0.0);
    if viewport_height <= 0.0 {
        return;
    }
    camera_target.target += (orientation.ground_right * dx + orientation.ground_up * dy)
        * (CAMERA_SPEED_SCREEN_FRACTION * viewport_height * time.delta_secs());
}

fn pan_system(
    mut motion: MessageReader<MouseMotion>,
    buttons: Res<ButtonInput<MouseButton>>,
    state: Res<GameState>,
    cameras: Query<&Projection, With<WorldCamera>>,
    orientation: Res<CameraOrientation>,
    mut camera_target: ResMut<CameraTarget>,
) {
    if modal_menu_open(&state) || state.mode == GameMode::Player || !buttons.pressed(MouseButton::Right) {
        motion.clear();
        return;
    }
    let delta: Vec2 = motion.read().map(|event| event.delta).sum();
    if delta == Vec2::ZERO {
        return;
    }
    let Ok(projection) = cameras.single() else {
        return;
    };
    let scale = match projection {
        Projection::Orthographic(ortho) => ortho.scale,
        _ => 1.0,
    };
    camera_target.target += orientation.ground_right * (-delta.x * scale)
        + orientation.ground_up * (delta.y * scale);
}

/// Один раз центрирует камеру на мире после перегенерации/загрузки:
/// при уменьшении мира (8k → 256) прежняя точка осталась бы в пустоте за
/// границей карты. Следит за `GameState::world_epoch`, а не за размером:
/// смена сида при том же размере тоже должна вернуть камеру к центру.
fn recenter_on_world_change(
    state: Res<GameState>,
    mut camera_target: ResMut<CameraTarget>,
    mut last_epoch: Local<Option<u64>>,
) {
    if *last_epoch == Some(state.world_epoch) {
        return;
    }
    *last_epoch = Some(state.world_epoch);
    if state.world.is_some() {
        camera_target.center_on_world(state.world_size.tiles(), center_height(&state));
    }
}

/// Ручное центрирование камеры на мире по клавише L. Бинд системный
/// (не переназначается): работает в наблюдателе; в режиме игрока камера
/// следует за существом и всё равно перезапишет точку на этом же кадре.
fn center_camera_key(
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<GameState>,
    capture: Res<BindingCapture>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
    mut camera_target: ResMut<CameraTarget>,
) {
    if !keys.just_pressed(KeyCode::KeyL)
        || state.mode != GameMode::Observer
        || capture.0.is_some()
        || text_input_focused(&focus, &text_inputs)
        || modal_menu_open(&state)
        || state.world.is_none()
    {
        return;
    }
    camera_target.center_on_world(state.world_size.tiles(), center_height(&state));
}

/// Высота поверхности в центре мира: после появления слоя высот камера
/// должна смотреть на рельеф, а не на плоскость z=0 под ним.
fn center_height(state: &GameState) -> f32 {
    let side = state.world_size.tiles() as i32;
    let center = crate::simulation::TilePos { x: side / 2, y: side / 2 };
    state
        .world
        .as_ref()
        .map(|world| terrain_elevation(world, center))
        .unwrap_or(0.0)
}

fn follow_player(
    state: Res<GameState>,
    acc: Res<TickAccumulator>,
    time: Res<Time>,
    mut camera_target: ResMut<CameraTarget>,
) {
    let target = if state.mode == GameMode::Player {
        state.world.as_ref().zip(state.controlled_entity())
    } else {
        None
    };
    let Some((world, entity)) = target else {
        if camera_target.following_player || camera_target.height_velocity != 0.0 {
            camera_target.stop_following();
        }
        return;
    };
    let player_position = world_position(world, {
        let pos = controlled_render_pos(entity, &acc);
        Vec2::new(pos.x, pos.y)
    });
    if !camera_target.following_player {
        camera_target.target = player_position;
        camera_target.height_velocity = 0.0;
        camera_target.following_player = true;
        return;
    }
    if camera_target.target == player_position && camera_target.height_velocity == 0.0 {
        return;
    }

    camera_target.target.x = player_position.x;
    camera_target.target.y = player_position.y;
    (camera_target.target.z, camera_target.height_velocity) = critically_damped_step(
        camera_target.target.z,
        camera_target.height_velocity,
        player_position.z,
        time.delta_secs(),
        CAMERA_HEIGHT_SPRING_OMEGA,
    );
}

fn critically_damped_step(
    position: f32,
    velocity: f32,
    target: f32,
    delta_secs: f32,
    omega: f32,
) -> (f32, f32) {
    if position == target && velocity == 0.0 {
        return (target, 0.0);
    }
    let delta_secs = delta_secs.max(0.0);
    let offset = position - target;
    let decay = (-omega * delta_secs).exp();
    let c = velocity + omega * offset;
    let next_offset = (offset + c * delta_secs) * decay;
    let next_velocity = (velocity - omega * c * delta_secs) * decay;
    let next_position = target + next_offset;
    let next_position = if target >= position {
        next_position.clamp(position, target)
    } else {
        next_position.clamp(target, position)
    };
    let next_velocity = if next_position == target || next_position == position {
        0.0
    } else {
        next_velocity
    };
    (next_position, next_velocity)
}

pub(crate) fn update_camera_transforms(
    state: Res<GameState>,
    camera_target: Res<CameraTarget>,
    orientation: Res<CameraOrientation>,
    mut world_camera: Query<
        (&mut Transform, &mut Projection),
        (With<WorldCamera>, Without<OverlayCamera>),
    >,
    mut overlay_camera: Query<
        (&mut Transform, &mut Projection),
        (With<OverlayCamera>, Without<WorldCamera>),
    >,
) {
    let distance = state.world_size.tiles() as f32 * WORLD_TILE_SIZE * 2.0;
    let transform = camera_target.camera_transform(distance, &orientation);
    let Ok((mut world_transform, mut world_projection)) = world_camera.single_mut() else {
        return;
    };
    world_transform.set_if_neq(transform);
    let Projection::Orthographic(world_ortho) = &*world_projection else {
        return;
    };
    // Дальняя плоскость должна следовать за размером мира: far, назначенный
    // при старте для мира 256², резал дальний угол карт ~от 600 тайлов
    // (глубина дальнего угла ≈ 2.6·W больше far = 6·W₂₅₆). Точность
    // depth-буфера не страдает: для ортопроекции она равномерна и даже на
    // мире 16384² составляет ~0.1 юнита.
    let want_far = distance * 3.0;
    if (world_ortho.far - want_far).abs() > f32::EPSILON
        && let Projection::Orthographic(world_ortho) = &mut *world_projection
    {
        world_ortho.far = want_far;
    }
    let world_projection_changed = world_projection.is_changed();
    let Ok((mut overlay_transform, mut overlay_projection)) = overlay_camera.single_mut() else {
        return;
    };
    overlay_transform.set_if_neq(transform);
    if world_projection_changed || overlay_projection.is_added() {
        *overlay_projection = world_projection.clone();
    }
}

#[cfg(test)]
#[path = "../tests/camera.rs"]
mod tests;
