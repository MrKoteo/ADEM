//! Отсечение видимых блоков и расчёт LOD.

use super::*;

/// Координаты terrain-блока в сетке блоков.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct BlockPos {
    pub x: i32,
    pub y: i32,
}

/// Ключ видимой области: пока камера/окно не изменились, список видимых
/// блоков не пересобирается (сортировка и HashSet на 1000+ блоков — не
/// бесплатные). `step` входит в ключ: сетка видимых блоков зависит от LOD.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct VisibleKey {
    pub(super) translation: Vec3,
    pub(super) rotation: Quat,
    pub(super) scale: f32,
    pub(super) viewport: Vec2,
    pub(super) near: f32,
    pub(super) far: f32,
    pub(super) world_tiles: i32,
    pub(super) step: i32,
}

/// Кэш видимой области между кадрами. `pending` — только те блоки, которые
/// нужно построить (fallback/отсутствующие), отсортированные от центра
/// экрана; готовые блоки сюда не попадают.
#[derive(Default)]
pub(crate) struct VisibleCache {
    pub(super) key: Option<VisibleKey>,
    pub(super) blocks: Vec<BlockPos>,
    pub(super) set: HashSet<BlockPos>,
    pub(super) pending: Vec<BlockPos>,
    pub(super) cursor: usize,
    pub(super) pending_ready: bool,
}

/// Две видимые области: активная сцена и строящаяся сцена другого LOD.
/// Сетки блоков у них разные (16/32/64 тайлов), поэтому кэши раздельные.
#[derive(Default)]
pub(crate) struct VisibleCaches {
    pub(super) active: VisibleCache,
    pub(super) incoming: VisibleCache,
    /// Буфер списка невидимых блоков активной сцены (переиспользуется).
    pub(super) stale: Vec<BlockPos>,
}

impl VisibleCache {
    /// Видимость изменилась: список блоков и очередь сборки нужно обновить.
    pub(super) fn invalidate_build_queue(&mut self) {
        self.pending_ready = false;
        self.pending.clear();
        self.cursor = 0;
    }
    /// Сбрасывает только очередь сборки (например, после очистки сцены),
    /// не пересчитывая видимую область.
    pub(super) fn reset_build_queue(&mut self) {
        self.pending_ready = false;
        self.pending.clear();
        self.cursor = 0;
    }
}

/// Пересобирает видимую область, если камера/окно/LOD изменились.
/// Возвращает `true`, если список видимых блоков изменился.
pub(super) fn ensure_visible(
    cache: &mut VisibleCache,
    key: VisibleKey,
    step: i32,
    blocks_per_side: i32,
    world_tiles: i32,
    camera: &Transform,
    half_view: Vec2,
    margin: f32,
    near: f32,
    far: f32,
) -> bool {
    if cache.key == Some(key) {
        return false;
    }
    cache.blocks.clear();
    let cull = ViewCull::new(camera, half_view, margin, near, far, world_tiles, step);
    cull.collect(
        0,
        0,
        blocks_per_side,
        blocks_per_side,
        &mut cache.blocks,
    );
    cache.set.clear();
    cache.set.extend(cache.blocks.iter().copied());
    cache.key = Some(key);
    cache.invalidate_build_queue();
    true
}

/// Сколько блоков по стороне нужно для мира из `tiles` тайлов.
pub(super) fn blocks_per_side(tiles: i32, step: i32) -> i32 {
    (tiles + step - 1) / step
}

/// Предпосчитанные данные отсечения видимой области. Оси камеры и границы
/// вида одинаковы для всех узлов квадродерева, поэтому считаются один раз
/// на `ensure_visible`.
struct ViewCull {
    cam: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    /// Покомпонентные `abs` осей: полуразмер AABB проецируется ими без выбора углов.
    right_abs: Vec3,
    up_abs: Vec3,
    forward_abs: Vec3,
    half_view: Vec2,
    margin: f32,
    near: f32,
    far: f32,
    world_tiles: i32,
    step: i32,
}

impl ViewCull {
    fn new(
        camera: &Transform,
        half_view: Vec2,
        margin: f32,
        near: f32,
        far: f32,
        world_tiles: i32,
        step: i32,
    ) -> Self {
        let right = camera.rotation * Vec3::X;
        let up = camera.rotation * Vec3::Y;
        let forward = camera.rotation * -Vec3::Z;
        Self {
            cam: camera.translation,
            right,
            up,
            forward,
            right_abs: right.abs(),
            up_abs: up.abs(),
            forward_abs: forward.abs(),
            half_view,
            margin,
            near,
            far,
            world_tiles,
            step,
        }
    }
    /// Проекция AABB участка на ось камеры: `(low, high)`. Центр и
    /// полуразмер дают тот же диапазон, что выбор min/max по знаку оси,
    /// но без ветвлений.
    fn projected(&self, axis: Vec3, axis_abs: Vec3, offset: Vec3, half: Vec3) -> (f32, f32) {
        let mid = axis.dot(offset);
        let radius = axis_abs.dot(half);
        (mid - radius, mid + radius)
    }

    /// Пересечение участка с видом и признак «целиком внутри». Второй флаг
    /// позволяет добавить весь прямоугольник без обхода потомков.
    fn region(&self, bx0: i32, by0: i32, bx1: i32, by1: i32) -> (bool, bool) {
        let min = Vec3::new(
            (bx0 * self.step) as f32 * WORLD_TILE_SIZE,
            (by0 * self.step) as f32 * WORLD_TILE_SIZE,
            0.0,
        );
        let max = Vec3::new(
            (bx1 * self.step).min(self.world_tiles) as f32 * WORLD_TILE_SIZE,
            (by1 * self.step).min(self.world_tiles) as f32 * WORLD_TILE_SIZE,
            MAX_WORLD_HEIGHT,
        );
        let center = (min + max) * 0.5;
        let half = (max - min) * 0.5;
        let offset = center - self.cam;

        let (screen_left, screen_right) = self.projected(self.right, self.right_abs, offset, half);
        let (screen_bottom, screen_top) = self.projected(self.up, self.up_abs, offset, half);
        let (depth_near, depth_far) = self.projected(self.forward, self.forward_abs, offset, half);

        let left = -self.half_view.x - self.margin;
        let right = self.half_view.x + self.margin;
        let bottom = -self.half_view.y - self.margin;
        let top = self.half_view.y + self.margin;

        let intersects = screen_right >= left
            && screen_left <= right
            && screen_top >= bottom
            && screen_bottom <= top
            && depth_far >= self.near
            && depth_near <= self.far;
        let fully_inside = screen_left >= left
            && screen_right <= right
            && screen_bottom >= bottom
            && screen_top <= top
            && depth_near >= self.near
            && depth_far <= self.far;
        (intersects, fully_inside)
    }

    fn collect(&self, bx0: i32, by0: i32, bx1: i32, by1: i32, visible: &mut Vec<BlockPos>) {
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        let (intersects, fully_inside) = self.region(bx0, by0, bx1, by1);
        if !intersects {
            return;
        }
        // Участок целиком в виде — все его блоки видимы, обход не нужен.
        if fully_inside {
            for by in by0..by1 {
                for bx in bx0..bx1 {
                    visible.push(BlockPos { x: bx, y: by });
                }
            }
            return;
        }
        if bx1 - bx0 == 1 && by1 - by0 == 1 {
            visible.push(BlockPos { x: bx0, y: by0 });
            return;
        }

        let mid_x = bx0 + (bx1 - bx0 + 1) / 2;
        let mid_y = by0 + (by1 - by0 + 1) / 2;
        // Пустые диапазоны (сторона 1) не рекурсируют: их проверка заведомо
        // дала бы false.
        for (x0, x1) in [(bx0, mid_x), (mid_x, bx1)] {
            if x0 >= x1 {
                continue;
            }
            for (y0, y1) in [(by0, mid_y), (mid_y, by1)] {
                if y0 >= y1 {
                    continue;
                }
                self.collect(x0, y0, x1, y1, visible);
            }
        }
    }
}

/// Начало блока в координатах 3D-сетки. `step` — сторона блока в тайлах
/// (зависит от LOD сцены).
pub(crate) fn block_origin(block: BlockPos, step: i32) -> Vec3 {
    Vec3::new(
        (block.x * step) as f32,
        (block.y * step) as f32,
        0.0,
    ) * WORLD_TILE_SIZE
}

/// Квадрат расстояния от центра блока до точки (для порядка построения).
pub(super) fn block_distance_sq(block: BlockPos, point: Vec2, step: i32) -> f32 {
    let base = Vec2::new(
        (block.x * step) as f32,
        (block.y * step) as f32,
    );
    let center = (base + Vec2::splat(step as f32 * 0.5)) * WORLD_TILE_SIZE;
    center.distance_squared(point)
}

/// Подбирает LOD так, чтобы агрегированная ячейка была не меньше `TARGET_CELL_PX`.
pub(crate) fn lod_for_scale(scale: f32) -> u32 {
    let ratio = (TARGET_CELL_PX * scale / TILE_SIZE).max(1.0);
    let lod = ratio.log2().ceil();
    if lod <= 0.0 {
        0
    } else {
        (lod as u32).min(MAX_LOD)
    }
}

/// Решение по переходу LOD на этот кадр.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LodTransition {
    /// Перехода нет: активный LOD совпадает с желаемым.
    None,
    /// Камера вернулась к активному LOD — строящуюся сцену отменяем.
    Cancel,
    /// Продолжаем строить сцену желаемого LOD.
    Continue,
    /// Желаемый LOD сменился в процессе строительства — начинаем заново.
    Start,
}

/// Сопоставляет желаемый LOD камеры, активный LOD и LOD строящейся сцены.
pub(crate) fn lod_transition_for(
    desired: u32,
    active: u32,
    incoming: Option<u32>,
) -> LodTransition {
    match (desired == active, incoming) {
        (true, None) => LodTransition::None,
        (true, Some(_)) => LodTransition::Cancel,
        (false, Some(lod)) if lod == desired => LodTransition::Continue,
        (false, _) => LodTransition::Start,
    }
}

#[cfg(test)]
mod visible_cull_tests {
    use super::*;

    /// Ранний выход «участок целиком в виде» не должен менять набор
    /// видимых блоков по сравнению с проверкой каждого листа.
    #[test]
    fn fully_inside_shortcut_matches_leaf_culling() {
        let world_tiles = 1024;
        let step = 16;
        let blocks_per_side = blocks_per_side(world_tiles, step);
        let target = Vec3::new(
            512.0 * WORLD_TILE_SIZE,
            512.0 * WORLD_TILE_SIZE,
            100.0,
        );
        let offsets = [
            Vec3::new(5_000.0, 0.0, 5_000.0),
            Vec3::new(20_000.0, 20_000.0, 20_000.0),
            Vec3::new(40_000.0, -2_000.0, 500.0),
        ];

        for offset in offsets {
            let transform =
                Transform::from_translation(target + offset).looking_at(target, Vec3::Z);
            // Малый вид — только пересечения; крупный — участок целиком в
            // кадре, то есть ранний выход по `fully_inside`.
            for half_view in [Vec2::new(1600.0, 900.0), Vec2::splat(50_000.0)] {
                let cull = ViewCull::new(
                    &transform,
                    half_view,
                    160.0,
                    0.0,
                    100_000.0,
                    world_tiles,
                    step,
                );

                let mut fast = Vec::new();
                cull.collect(
                    0,
                    0,
                    blocks_per_side,
                    blocks_per_side,
                    &mut fast,
                );

                let mut slow = Vec::new();
                for by in 0..blocks_per_side {
                    for bx in 0..blocks_per_side {
                        if cull.region(bx, by, bx + 1, by + 1).0 {
                            slow.push(BlockPos { x: bx, y: by });
                        }
                    }
                }

                fast.sort_by_key(|block| (block.x, block.y));
                slow.sort_by_key(|block| (block.x, block.y));
                assert_eq!(
                    fast, slow,
                    "набор видимых блоков разошёлся: {offset}, {half_view}"
                );
            }
        }
    }
}
