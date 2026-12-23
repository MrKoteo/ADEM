//! Отсечение спрайтов по ортографической камере.

use super::*;

/// Консервативный отсекатель спрайтов в плоскости земли: две линейные
/// проекции на экранные оси камеры вместо матричного `world_to_viewport`
/// и поиска чанка ради высоты на каждую сущность. Точная проверка
/// viewport'а остаётся второй ступенью, поэтому отсекатель обязан быть
/// шире экрана: учитывает размер спрайта, наклон камеры (по вертикали
/// экрана земля растянута) и разброс высот рельефа.
pub(crate) struct GroundCull {
    /// Положение камеры, спроецированное на плоскость земли (мировые px).
    origin: Vec2,
    /// Экранная горизонталь/вертикаль в координатах плоскости земли.
    right: Vec2,
    up: Vec2,
    right_limit: f32,
    up_min: f32,
    up_max: f32,
}

impl GroundCull {
    pub(crate) fn new(
        camera_transform: &Transform,
        ortho: &OrthographicProjection,
        viewport: Vec2,
        margin_world_px: f32,
    ) -> Self {
        let rotation = camera_transform.rotation;
        let right = (rotation * Vec3::X).truncate();
        let up = (rotation * Vec3::Y).truncate();
        let up_axis = rotation * Vec3::Y;
        let half = viewport * (ortho.scale * 0.5);
        let margin = margin_world_px;
        // Вклад высоты рельефа (0..MAX_WORLD_HEIGHT) в экранную вертикаль:
        // точки на разной высоте проецируются в разные строки.
        let z_low = up_axis.z * (0.0 - camera_transform.translation.z);
        let z_high = up_axis.z * (MAX_WORLD_HEIGHT - camera_transform.translation.z);
        let (z_low, z_high) = if z_low <= z_high {
            (z_low, z_high)
        } else {
            (z_high, z_low)
        };
        let right_limit = half.x + margin + (rotation * Vec3::X).z.abs() * MAX_WORLD_HEIGHT;
        Self {
            origin: camera_transform.translation.truncate(),
            right,
            up,
            right_limit,
            up_min: -(half.y + margin) - z_high,
            up_max: (half.y + margin) - z_low,
        }
    }

    /// Может ли точка земли `ground` (мировые px) попасть на экран.
    #[inline]
    pub(crate) fn contains(&self, ground: Vec2) -> bool {
        let delta = ground - self.origin;
        let horizontal = self.right.dot(delta);
        if horizontal.abs() > self.right_limit {
            return false;
        }
        let vertical = self.up.dot(delta);
        vertical >= self.up_min && vertical <= self.up_max
    }

    /// Диапазон чанков, которые могут попасть в кадр (включительно).
    /// Использует те же оси и границы, что `contains`, плюс запас в один
    /// чанк на интерполяцию между тиками. Нужен, чтобы обходить только
    /// чанки рядом с камерой через render index.
    pub(crate) fn chunk_range(&self, chunks_per_side: i32) -> (i32, i32, i32, i32) {
        let det = self.right.x * self.up.y - self.right.y * self.up.x;
        let (min_x, max_x, min_y, max_y);
        if det.abs() > 1e-4 {
            let mut lo = Vec2::splat(f32::INFINITY);
            let mut hi = Vec2::splat(f32::NEG_INFINITY);
            for a in [-self.right_limit, self.right_limit] {
                for b in [self.up_min, self.up_max] {
                    let dx = (a * self.up.y - self.right.y * b) / det;
                    let dy = (self.right.x * b - a * self.up.x) / det;
                    let point = self.origin + Vec2::new(dx, dy);
                    lo = lo.min(point);
                    hi = hi.max(point);
                }
            }
            min_x = lo.x;
            max_x = hi.x;
            min_y = lo.y;
            max_y = hi.y;
        } else {
            // Вырожденная проекция: берём заведомо широкий квадрат.
            let radius = (self.right_limit + self.up_min.abs().max(self.up_max.abs())) / det.abs().max(0.1);
            min_x = self.origin.x - radius;
            max_x = self.origin.x + radius;
            min_y = self.origin.y - radius;
            max_y = self.origin.y + radius;
        }
        let chunk_span = (CHUNK_SIZE as f32) * WORLD_TILE_SIZE;
        let extra = 1;
        let min_cx = ((min_x / chunk_span).floor() as i32 - extra).max(0);
        let max_cx = ((max_x / chunk_span).floor() as i32 + extra).min(chunks_per_side - 1);
        let min_cy = ((min_y / chunk_span).floor() as i32 - extra).max(0);
        let max_cy = ((max_y / chunk_span).floor() as i32 + extra).min(chunks_per_side - 1);
        (min_cx, max_cx, min_cy, max_cy)
    }
}

/// Точное отсечение спрайта по ортографической камере без матрицы
/// `world_to_viewport`: проекция точки на оси камеры и сравнение с
/// границами `projection.area` (в мировых единицах).
#[derive(Clone, Copy)]
pub(crate) struct OrthoCull {
    origin: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    min: Vec2,
    max: Vec2,
    near: f32,
    far: f32,
}

impl OrthoCull {
    /// `viewport` — логический размер окна. Границы считаются из него и
    /// `ortho.scale`, а не из `ortho.area`: `area` пересчитывается Bevy позже
    /// (в PostUpdate после распространения камер), и в Update она устаревшая.
    pub(crate) fn new(
        transform: &Transform,
        ortho: &OrthographicProjection,
        viewport: Vec2,
        margin: f32,
    ) -> Self {
        let rotation = transform.rotation;
        let half = viewport * (ortho.scale * 0.5);
        let padding = Vec2::splat(margin);
        Self {
            origin: transform.translation,
            right: rotation * Vec3::X,
            up: rotation * Vec3::Y,
            forward: rotation * -Vec3::Z,
            min: -half - padding,
            max: half + padding,
            near: ortho.near,
            far: ortho.far,
        }
    }

    #[inline]
    pub(crate) fn contains(&self, point: Vec3) -> bool {
        let delta = point - self.origin;
        let x = self.right.dot(delta);
        if x < self.min.x || x > self.max.x {
            return false;
        }
        let y = self.up.dot(delta);
        if y < self.min.y || y > self.max.y {
            return false;
        }
        let depth = self.forward.dot(delta);
        depth >= self.near && depth <= self.far
    }
}
