//! Каналы dirty-тайлов: что именно изменилось на тайле, для рендера.
//!
//! Один смешанный список заставлял рендер перестраивать terrain-меш всего
//! блока (4096 ячеек) даже при изменении объекта или предмета на земле —
//! а меш при этом получался идентичным. Разделение на «рельеф» и «декор»
//! позволяет рендеру декор обновлять дешёвой пересборкой дочерних спрайтов,
//! не трогая меш. Обычные данные без Bevy — канал наполняет симуляция,
//! расходует рендер.

use std::collections::HashSet;

use super::chunk::CHUNK_SIZE;
use super::world::{ChunkPos, TilePos};

/// Изменённые тайлы с прошлого кадра, по каналам причин изменения.
/// Наполняется применением команд и задачами растительности, изымается
/// рендером. Один тайл может попасть в оба канала — рендер обработает
/// оба (rebuild блока покрывает и декор).
///
/// Дубли внутри канала отсекаются множествами: растительность и команды
/// могут пометить один тайл несколько раз за кадр, а пересборка блока
/// из-за этого не должна повторяться.
#[derive(Default)]
pub struct DirtyTiles {
    /// Изменился рельеф (`set_terrain`): меш блока нужно пересобрать.
    pub terrain: Vec<TilePos>,
    /// Изменились объекты/предметы в этих чанках: рендер обновляет декор
    /// блока целиком, поэтому конкретный тайл здесь не нужен. До 256
    /// изменённых тайлов одного чанка схлопываются в одну запись.
    pub decor: Vec<ChunkPos>,
    /// Быстрый фильтр дублей канала рельефа (в `Vec` не попадает).
    terrain_seen: HashSet<TilePos>,
    /// Быстрый фильтр дублей канала декора.
    decor_seen: HashSet<ChunkPos>,
}

impl DirtyTiles {
    /// Отмечает тайл изменённым рельефом (повторный вызов за кадр — no-op).
    pub fn terrain(&mut self, pos: TilePos) {
        if self.terrain_seen.insert(pos) {
            self.terrain.push(pos);
        }
    }
    /// Отмечает чанк с изменённым объектом/предметом (повтор — no-op).
    pub fn decor(&mut self, pos: TilePos) {
        if pos.x < 0 || pos.y < 0 {
            return;
        }
        let chunk = ChunkPos {
            x: pos.x as u32 / CHUNK_SIZE as u32,
            y: pos.y as u32 / CHUNK_SIZE as u32,
        };
        if self.decor_seen.insert(chunk) {
            self.decor.push(chunk);
        }
    }
    /// Есть ли изменения любого канала. Пока читается только тестами.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.terrain.is_empty() && self.decor.is_empty()
    }
    /// Обычная покадровая очистка: ёмкости коллекций сохраняются для
    /// переиспользования буферов.
    pub fn clear(&mut self) {
        self.terrain.clear();
        self.decor.clear();
        self.terrain_seen.clear();
        self.decor_seen.clear();
    }

    /// Полное освобождение при перегенерации/загрузке мира: новый мир может
    /// иметь совсем другой масштаб изменений.
    pub fn release(&mut self) {
        *self = Self::default();
    }

    /// Срезает аномально большие ёмкости после массового редактирования.
    /// Вызывается после очистки: если после всплеска осталось больше порога,
    /// буферы уменьшаются один раз до рабочего размера.
    pub fn trim_excess(&mut self) {
        const RETAIN_CAPACITY: usize = 8192;
        const SHRINK_THRESHOLD: usize = 65_536;
        if self.terrain.capacity() > SHRINK_THRESHOLD {
            self.terrain.shrink_to(RETAIN_CAPACITY);
        }
        if self.decor.capacity() > SHRINK_THRESHOLD {
            self.decor.shrink_to(RETAIN_CAPACITY);
        }
        if self.terrain_seen.capacity() > SHRINK_THRESHOLD {
            self.terrain_seen.shrink_to(RETAIN_CAPACITY);
        }
        if self.decor_seen.capacity() > SHRINK_THRESHOLD {
            self.decor_seen.shrink_to(RETAIN_CAPACITY);
        }
    }

    /// Забирает не больше `max` тайлов канала рельефа, оставляя остальные
    /// в очереди. Нужно для разрежения пересборок на дальних LOD: рендер
    /// обрабатывает порцию за окно, а не весь накопленный список разом.
    /// Порядок не важен — тайлы группируются по блокам при перестройке.
    #[cfg(test)] // удобная обёртка для тестов; рендер пишет в свой буфер
    pub fn take_terrain_batch(&mut self, max: usize) -> Vec<TilePos> {
        let mut batch = Vec::new();
        self.take_terrain_batch_into(max, &mut batch);
        batch
    }
    /// Рендер держит переданный буфер между кадрами и не аллоцирует вектор на каждое окно пересборки.
    pub fn take_terrain_batch_into(&mut self, max: usize, out: &mut Vec<TilePos>) {
        out.clear();
        let take = self.terrain.len().min(max);
        if take == 0 {
            return;
        }
        out.extend_from_slice(&self.terrain[..take]);
        self.terrain.drain(..take);
        for pos in out.iter() {
            self.terrain_seen.remove(pos);
        }
    }
}
