//! Частицы: лёгкие декоративные всплески из отдельного атласа частиц.
//!
//! Система не зависит от рыбалки: любой код кладёт заявку в
//! `ParticleSpawner`, а `spawn_particles` создаёт спрайты и `update_particles`
//! двигает их по реальному времени. Частицы — косметика, поэтому не входят
//! в симуляцию и не сохраняются.
//!
//! Скорость и гравитация хранятся в мировых координатах, уже повёрнутых
//! камерой на момент спавна: всплеск летит «вверх по экрану», даже если
//! камеру потом повернут.

use bevy::prelude::*;

use crate::app::state::GameState;
use crate::simulation::rng::SplitMix64;

use super::textures::{ParticleKind, TextureAtlases};

/// Заявка на одну частицу.
#[derive(Clone, Copy)]
pub(crate) struct ParticleSpawn {
    pub(crate) kind: ParticleKind,
    pub(crate) position: Vec3,
    /// Поворот квада к камере на момент спавна.
    pub(crate) rotation: Quat,
    pub(crate) velocity: Vec3,
    pub(crate) gravity: Vec3,
    pub(crate) drag: f32,
    pub(crate) lifetime: f32,
    pub(crate) size: f32,
    pub(crate) color: Color,
}

/// Очередь частиц на спавн. Пишут игровые системы, читает `spawn_particles`.
#[derive(Resource)]
pub(crate) struct ParticleSpawner {
    pending: Vec<ParticleSpawn>,
    rng: SplitMix64,
}

impl Default for ParticleSpawner {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            rng: SplitMix64::new(0xA1B2_C3D4_E5F6_0718),
        }
    }
}

impl ParticleSpawner {
    /// Всплеск из `count` частиц: разлёт в стороны-вверх в экранной
    /// плоскости камеры. Начальные скорости и гравитация сразу переводятся
    /// в мировые координаты.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn burst(
        &mut self,
        kind: ParticleKind,
        origin: Vec3,
        camera_rotation: Quat,
        count: usize,
        speed: f32,
        lifetime: f32,
        size: f32,
        color: Color,
    ) {
        for _ in 0..count {
            let angle = self.rng.next_f32() * std::f32::consts::TAU;
            let magnitude = speed * (0.4 + self.rng.next_f32() * 0.8);
            let local_velocity = Vec3::new(
                angle.cos() * magnitude * 0.6,
                (angle.sin() * 0.5 + 0.5) * magnitude,
                0.0,
            );
            let offset = camera_rotation
                * Vec3::new(
                    (self.rng.next_f32() - 0.5) * size,
                    (self.rng.next_f32() - 0.5) * size,
                    0.0,
                );
            self.pending.push(ParticleSpawn {
                kind,
                position: origin + offset,
                rotation: camera_rotation,
                velocity: camera_rotation * local_velocity,
                gravity: camera_rotation * Vec3::NEG_Y * (speed * 1.5),
                drag: 1.5,
                lifetime: lifetime * (0.7 + self.rng.next_f32() * 0.6),
                size: size * (0.7 + self.rng.next_f32() * 0.6),
                color,
            });
        }
    }
}

/// Живая частица: движение по реальному времени и затухание.
#[derive(Component)]
struct Particle {
    velocity: Vec3,
    gravity: Vec3,
    drag: f32,
    age: f32,
    lifetime: f32,
    color: Color,
}

/// Создаёт спрайты из очереди заявок. Публичная для порядка систем:
/// рыбалка пишет заявки до этого кадра.
pub(crate) fn spawn_particles(
    mut commands: Commands,
    atlases: Option<Res<TextureAtlases>>,
    mut spawner: ResMut<ParticleSpawner>,
) {
    if spawner.pending.is_empty() {
        return;
    }
    let Some(atlases) = atlases else {
        return;
    };
    for spawn in spawner.pending.drain(..) {
        let texture = atlases.particle(spawn.kind);
        let sprite = Sprite {
            image: atlases.image(texture).clone(),
            texture_atlas: Some(TextureAtlas {
                layout: atlases.layout(texture).clone(),
                index: texture.index as usize,
            }),
            custom_size: Some(Vec2::splat(spawn.size)),
            color: spawn.color,
            ..default()
        };
        commands.spawn((
            sprite,
            Transform::from_translation(spawn.position).with_rotation(spawn.rotation),
            Particle {
                velocity: spawn.velocity,
                gravity: spawn.gravity,
                drag: spawn.drag,
                age: 0.0,
                lifetime: spawn.lifetime,
                color: spawn.color,
            },
        ));
    }
}

/// Двигает частицы и убирает отжившие. На паузе эффект замирает вместе
/// с миром.
fn update_particles(
    time: Res<Time>,
    state: Res<GameState>,
    mut commands: Commands,
    mut particles: Query<(Entity, &mut Particle, &mut Transform, &mut Sprite)>,
) {
    if state.paused {
        return;
    }
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    for (entity, mut particle, mut transform, mut sprite) in &mut particles {
        particle.age += dt;
        if particle.age >= particle.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        let gravity = particle.gravity;
        particle.velocity += gravity * dt;
        let drag = particle.drag;
        particle.velocity *= (1.0 - drag * dt).max(0.0);
        transform.translation += particle.velocity * dt;
        let fade = 1.0 - particle.age / particle.lifetime;
        let color = particle.color;
        sprite.color = color.with_alpha(color.alpha() * fade);
    }
}

/// Плагин частиц: очередь, спавн и обновление.
pub struct ParticlePlugin;

impl Plugin for ParticlePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ParticleSpawner>()
            .add_systems(Update, (spawn_particles, update_particles).chain());
    }
}
