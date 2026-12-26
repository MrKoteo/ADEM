use super::*;
use bevy::camera::{CameraProjection, RenderTargetInfo};

/// Камера с орфографической проекцией и вьюпортом 1280×720 для проверки
/// луча через центр экрана без запуска приложения.
fn test_camera() -> Camera {
    let ortho = OrthographicProjection {
        scale: 2.0,
        near: 0.1,
        far: 100_000.0,
        ..OrthographicProjection::default_3d()
    };
    let mut camera = Camera::default();
    camera.computed.clip_from_view = ortho.get_clip_from_view();
    camera.computed.target_info = Some(RenderTargetInfo {
        physical_size: UVec2::new(1280, 720),
        scale_factor: 1.0,
    });
    camera
}

/// Центр экрана видит верх поднятого тайла на луче, а не тайл под точкой
/// прицела на плоскости: высота рельефа учитывается при пикинге.
#[test]
fn viewport_center_tile_uses_visible_terrain_height() {
    use crate::simulation::{TileType, WorldSize};

    let mut world = World::new(WorldSize::new(128), 1);
    let side = world.size.tiles() as i32;
    for y in 0..side {
        for x in 0..side {
            world.set_terrain(TilePos { x, y }, TileType::Grass);
        }
    }
    let flat = TilePos { x: 32, y: 32 };
    let target = Vec3::new(
        (flat.x as f32 + 0.5) * WORLD_TILE_SIZE,
        (flat.y as f32 + 0.5) * WORLD_TILE_SIZE,
        0.0,
    );
    let orientation = CameraOrientation::default();
    let camera_target = CameraTarget {
        target,
        height_velocity: 0.0,
        following_player: false,
    };
    let transform = camera_target.camera_transform(128.0 * WORLD_TILE_SIZE * 2.0, &orientation);
    let camera = test_camera();
    assert_eq!(viewport_center_tile(&camera, &transform, &world), Some(flat));

    // Гора на луче выше прицела закрывает центр экрана: без учёта высоты показывался бы тайл под точкой прицела (flat).
    let raised = TilePos { x: 24, y: 24 };
    world.set_terrain(raised, TileType::Mountain);
    world.set_height(raised, 150);
    let seen = viewport_center_tile(&camera, &transform, &world).expect("центр экрана должен видеть гору");
    assert_eq!(seen, raised);
    assert_eq!(world.height(seen), Some(150));
}

#[test]
fn height_spring_moves_toward_target_without_overshooting() {
    let target = 40.0;
    let (mut position, mut velocity) = (0.0, 0.0);

    for _ in 0..30 {
        (position, velocity) = critically_damped_step(position, velocity, target, 1.0 / 60.0, 20.0);
        assert!((0.0..=target).contains(&position));
        assert!(velocity >= 0.0);
    }

    assert!((position - target).abs() < 0.1);
    assert!(velocity.abs() < 1.0);
}

#[test]
fn height_spring_handles_rapid_target_reversals_without_overshooting() {
    let (mut position, mut velocity) = (0.0, 0.0);
    for target in [40.0, 0.0, 40.0, 0.0, 40.0, 0.0] {
        for _ in 0..3 {
            let previous = position;
            (position, velocity) =
                critically_damped_step(position, velocity, target, 1.0 / 60.0, 20.0);
            assert!((previous.min(target)..=previous.max(target)).contains(&position));
        }
    }
    for _ in 0..60 {
        (position, velocity) =
            critically_damped_step(position, velocity, 0.0, 1.0 / 60.0, 20.0);
    }

    assert!((0.0..=40.0).contains(&position));
    assert!(position < 0.1);
    assert!(velocity.abs() < 1.0);
}
