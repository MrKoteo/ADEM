//! Читаемое представление рельефа для поведения существ.

use super::*;
use super::store::LandSearchScratch;

/// Только читаемый вид рельефа для ИИ существ. Отдельный тип позволяет
/// одновременно менять список существ и читать чанки мира.
pub(super) struct TerrainView<'a> {
    pub(super) chunks: &'a [Chunk],
    pub(super) chunks_per_side: u32,
    pub(super) side: i32,
}

impl TerrainView<'_> {
    /// Вид рельефа под непрерывной позицией; `None` — вне мира.
    pub(super) fn terrain_at(&self, pos: WorldPos) -> Option<TileType> {
        self.terrain_tile(pos.x.floor() as i32, pos.y.floor() as i32)
    }

    /// Вид рельефа в тайле; `None` — вне мира.
    pub(super) fn terrain_tile(&self, tx: i32, ty: i32) -> Option<TileType> {
        if tx < 0 || ty < 0 || tx >= self.side || ty >= self.side {
            return None;
        }
        let (chunk, index) = split_tile(TilePos { x: tx, y: ty });
        Some(
            self.chunks[(chunk.y * self.chunks_per_side + chunk.x) as usize]
                .terrain
                .get(index as usize),
        )
    }

    /// Высота тайла; `None` — вне мира.
    pub(super) fn height_tile(&self, tx: i32, ty: i32) -> Option<u8> {
        if tx < 0 || ty < 0 || tx >= self.side || ty >= self.side {
            return None;
        }
        let (chunk, index) = split_tile(TilePos { x: tx, y: ty });
        Some(
            self.chunks[(chunk.y * self.chunks_per_side + chunk.x) as usize]
                .heights
                .get(index as usize),
        )
    }

    /// Проходим ли шаг из `from` в `to` — по общим правилам мира:
    /// `movement::can_enter` (вода проходима вплавь, лёд — нет) и
    /// `movement::blocks_climb` (подъём круче 16 уровней блокирует шаг,
    /// спуск разрешён). В пределах одного тайла высота не меняется.
    pub(super) fn passable(&self, from: WorldPos, to: WorldPos) -> bool {
        let from_tile = (from.x.floor() as i32, from.y.floor() as i32);
        let to_tile = (to.x.floor() as i32, to.y.floor() as i32);
        if !movement::can_enter(
            self.terrain_tile(from_tile.0, from_tile.1),
            self.terrain_tile(to_tile.0, to_tile.1),
        ) {
            return false;
        }
        if from_tile == to_tile {
            return true;
        }
        !movement::blocks_climb(
            self.height_tile(from_tile.0, from_tile.1),
            self.height_tile(to_tile.0, to_tile.1),
        )
    }

    /// Вода ли под позицией (любая глубина).
    pub(super) fn is_water(&self, pos: WorldPos) -> bool {
        matches!(self.terrain_at(pos), Some(kind) if kind.is_water())
    }

    /// Лёгкая проверка прямой «от—до»: нет ли на пути глубокой воды
    /// (DeepWater/Ocean). 8 проб по отрезку; мелководье и реки 1–2 тайла
    /// не мешают — через них существо переходит вброд. Для BFS-точности
    /// не претендует, только отсеивает заведомо «пловцовые» цели брожения.
    pub(super) fn line_avoids_deep_water(&self, from: WorldPos, to: WorldPos) -> bool {
        const SAMPLES: usize = 8;
        for step in 1..=SAMPLES {
            let t = step as f32 / SAMPLES as f32;
            let point = WorldPos {
                x: from.x + (to.x - from.x) * t,
                y: from.y + (to.y - from.y) * t,
            };
            if self.terrain_at(point).is_some_and(TileType::is_deep_water) {
                return false;
            }
        }
        true
    }

    /// Суша ли под позицией (вне мира сушей не считается).
    pub(super) fn is_land(&self, pos: WorldPos) -> bool {
        matches!(self.terrain_at(pos), Some(kind) if !kind.is_water())
    }

    /// Ближайшая суша от позиции: BFS по проходимой воде, первый берег
    /// в фиксированном порядке соседей. Возвращает центр тайла суши.
    /// `None` — в пределах `LAND_SEARCH_LIMIT` суши нет.
    pub(super) fn nearest_land(
        &self,
        start: WorldPos,
        scratch: &mut LandSearchScratch,
    ) -> Option<WorldPos> {
        let sx = start.x.floor() as i32;
        let sy = start.y.floor() as i32;

        // Буферы переиспользуются между вызовами: BFS в воде — не редкость.
        let visited = &mut scratch.visited;
        let queue = &mut scratch.queue;
        visited.clear();
        queue.clear();
        visited.insert((sx, sy));
        queue.push_back((sx, sy));

        while let Some((x, y)) = queue.pop_front() {
            for (dx, dy) in LAND_NEIGHBORS {
                let nx = x + dx;
                let ny = y + dy;
                if !visited.insert((nx, ny)) {
                    continue;
                }
                let Some(kind) = self.terrain_tile(nx, ny) else {
                    continue;
                };
                if !kind.is_water() {
                    return Some(WorldPos::of_tile_center(TilePos { x: nx, y: ny }));
                }
                // Уходим от берега только по мелководью: глубина и океан
                // для ИИ — не маршрут (вплавь существо может, но тонет).
                if !kind.is_deep_water() {
                    queue.push_back((nx, ny));
                }
                if visited.len() >= LAND_SEARCH_LIMIT {
                    return None;
                }
            }
        }
        None
    }
}
