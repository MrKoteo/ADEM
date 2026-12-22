//! Указатели для рендера: какие существа и дроп-предметы лежат в чанке.
//!
//! Индекс существует только когда его включил рендер
//! (см.`World::enable_render_indices`). Симуляция без GUI его не создаёт;
//! при включённом индексе перемещения обновляют одну
//! запись, а рендер обходит только чанки вблизи камеры.

use std::collections::HashMap;

use super::entities::SimEntity;
use super::item_entity::ItemEntity;
use super::world::{World, WorldPos};

/// Размер ячейки индекса в тайлах совпадает с чанком мира.
pub(crate) const RENDER_CHUNK_TILES: i32 = 16;

fn chunk_key(pos: WorldPos) -> (i32, i32) {
    (
        (pos.x / RENDER_CHUNK_TILES as f32).floor() as i32,
        (pos.y / RENDER_CHUNK_TILES as f32).floor() as i32,
    )
}

/// Разреженный индекс id → чанк и чанк → id.
#[derive(Default, Debug)]
pub(crate) struct RenderChunkIndex {
    cells: HashMap<(i32, i32), Vec<u64>>,
    chunks: HashMap<u64, (i32, i32)>,
}

impl RenderChunkIndex {
    pub(crate) fn insert(&mut self, id: u64, pos: WorldPos) {
        let key = chunk_key(pos);
        if let Some(old) = self.chunks.insert(id, key) {
            if old == key {
                return;
            }
            self.remove_from_cell(id, old);
        }
        self.cells.entry(key).or_default().push(id);
    }

    pub(crate) fn update(&mut self, id: u64, pos: WorldPos) {
        let new_key = chunk_key(pos);
        if self.chunks.get(&id) == Some(&new_key) {
            return;
        }
        if let Some(old) = self.chunks.insert(id, new_key) {
            self.remove_from_cell(id, old);
        }
        self.cells.entry(new_key).or_default().push(id);
    }

    pub(crate) fn remove(&mut self, id: u64) {
        if let Some(key) = self.chunks.remove(&id) {
            self.remove_from_cell(id, key);
        }
    }

    fn remove_from_cell(&mut self, id: u64, key: (i32, i32)) {
        let Some(cell) = self.cells.get_mut(&key) else {
            return;
        };
        if let Some(position) = cell.iter().position(|&value| value == id) {
            cell.swap_remove(position);
        }
        if cell.is_empty() {
            self.cells.remove(&key);
        }
    }

    /// Обходит id во всех чанках прямоугольника.
    pub(crate) fn for_each_in_chunks(
        &self,
        min_cx: i32,
        max_cx: i32,
        min_cy: i32,
        max_cy: i32,
        mut visit: impl FnMut(u64),
    ) {
        if min_cx > max_cx || min_cy > max_cy {
            return;
        }
        for cy in min_cy..=max_cy {
            for cx in min_cx..=max_cx {
                if let Some(cell) = self.cells.get(&(cx, cy)) {
                    for &id in cell {
                        visit(id);
                    }
                }
            }
        }
    }

    pub(crate) fn memory_bytes(&self) -> u64 {
        let cells = (self.cells.capacity() as u64) * (std::mem::size_of::<(i32, i32)>() as u64 + std::mem::size_of::<Vec<u64>>() as u64 + 1) * 8 / 7;
        let entries: u64 = self
            .cells
            .values()
            .map(|cell| cell.capacity() as u64 * std::mem::size_of::<u64>() as u64)
            .sum();
        let owners = (self.chunks.capacity() as u64) * (std::mem::size_of::<u64>() as u64 + std::mem::size_of::<(i32, i32)>() as u64 + 1) * 8 / 7;
        cells + entries + owners
    }
}

impl World {
    /// Включает рендерные индексы существ и дропа. Идемпотентно; вызывается
    /// только системами рендера, поэтому headless-симуляция их не создаёт.
    pub(crate) fn enable_render_indices(&mut self) {
        if self.entities.render_index.is_none() {
            let mut index = RenderChunkIndex::default();
            for entity in &self.entities.entities {
                index.insert(entity.id, entity.pos);
            }
            self.entities.render_index = Some(index);
        }
        if self.item_entities.render_index.is_none() {
            let mut index = RenderChunkIndex::default();
            for item in &self.item_entities.items {
                index.insert(item.id, item.pos);
            }
            self.item_entities.render_index = Some(index);
        }
    }

    /// Существа из чанков, пересекающих квадрат `center ± radius_tiles`.
    /// Если рендерный индекс ещё не включён (headless/тесты), обходит всех
    /// существ — безопасный, но медленный путь.
    pub(crate) fn for_each_render_entity_near(
        &self,
        center: WorldPos,
        radius_tiles: f32,
        mut visit: impl FnMut(&SimEntity),
    ) {
        let Some(index) = self.entities.render_index.as_ref() else {
            for entity in self.entities.iter() {
                visit(entity);
            }
            return;
        };
        let min = chunk_key(WorldPos {
            x: center.x - radius_tiles,
            y: center.y - radius_tiles,
        });
        let max = chunk_key(WorldPos {
            x: center.x + radius_tiles,
            y: center.y + radius_tiles,
        });
        let entities = &self.entities;
        index.for_each_in_chunks(min.0, max.0, min.1, max.1, |id| {
            if let Some(entity) = entities.get(id) {
                visit(entity);
            }
        });
    }

    /// Существа из чанков прямоугольника (включительно). Если индекс ещё не
    /// включён, обходит всех существ — это безопасный, но медленный путь.
    pub(crate) fn for_each_render_entity_in_chunks(
        &self,
        min_cx: i32,
        max_cx: i32,
        min_cy: i32,
        max_cy: i32,
        mut visit: impl FnMut(&SimEntity),
    ) {
        let Some(index) = self.entities.render_index.as_ref() else {
            for entity in self.entities.iter() {
                visit(entity);
            }
            return;
        };
        let entities = &self.entities;
        index.for_each_in_chunks(min_cx, max_cx, min_cy, max_cy, |id| {
            if let Some(entity) = entities.get(id) {
                visit(entity);
            }
        });
    }

    /// Дроп-предметы из чанков прямоугольника (включительно).
    pub(crate) fn for_each_render_item_in_chunks(
        &self,
        min_cx: i32,
        max_cx: i32,
        min_cy: i32,
        max_cy: i32,
        mut visit: impl FnMut(&ItemEntity),
    ) {
        let Some(index) = self.item_entities.render_index.as_ref() else {
            for item in &self.item_entities.items {
                visit(item);
            }
            return;
        };
        let items = &self.item_entities;
        index.for_each_in_chunks(min_cx, max_cx, min_cy, max_cy, |id| {
            if let Some(item) = items.get(id) {
                visit(item);
            }
        });
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::entities::EntityKind;
    use crate::simulation::items::{ItemKind, ItemStack};
    use crate::simulation::WorldSize;

    #[test]
    fn entity_index_follows_spawn_move_and_remove() {
        let mut world = World::new(WorldSize::new(256), 1);
        let id = world.entities.spawn(
            EntityKind::Wolf,
            WorldPos { x: 2.0, y: 2.0 },
        );
        world.enable_render_indices();
        let ids_in = |world: &World, cx, cy| {
            let mut found = Vec::new();
            world.for_each_render_entity_in_chunks(cx, cx, cy, cy, |e| found.push(e.id));
            found
        };
        assert_eq!(ids_in(&world, 0, 0), vec![id]);
        assert!(ids_in(&world, 2, 0).is_empty());
        assert!(world.entities.move_to(id, WorldPos { x: 40.0, y: 2.0 }));
        assert!(ids_in(&world, 0, 0).is_empty());
        assert_eq!(ids_in(&world, 2, 0), vec![id]);

        let spawned = world.entities.spawn(
            EntityKind::Rabbit,
            WorldPos { x: 4.0, y: 4.0 },
        );
        assert_eq!(ids_in(&world, 0, 0), vec![spawned]);
        assert!(world.entities.remove(id));
        assert!(ids_in(&world, 2, 0).is_empty());
    }

    #[test]
    fn near_entity_query_uses_chunks_and_matches_fallback() {
        let mut world = World::new(WorldSize::new(256), 1);
        let left = world
            .entities
            .spawn(EntityKind::Wolf, WorldPos { x: 15.5, y: 16.0 });
        let right = world
            .entities
            .spawn(EntityKind::Rabbit, WorldPos { x: 17.0, y: 16.0 });
        let far = world
            .entities
            .spawn(EntityKind::Wolf, WorldPos { x: 50.0, y: 50.0 });
        let center = WorldPos { x: 16.0, y: 16.0 };
        let ids = |world: &World| {
            let mut ids = Vec::new();
            world.for_each_render_entity_near(center, 2.0, |entity| {
                if entity.pos.dist_squared(center) <= 4.0 {
                    ids.push(entity.id);
                }
            });
            ids.sort_unstable();
            ids
        };
        let before = ids(&world);
        assert_eq!(before, vec![left, right]);
        assert!(!before.contains(&far));

        world.enable_render_indices();
        let after = ids(&world);
        assert_eq!(before, after);
    }

    #[test]
    fn item_index_sees_new_drop_and_filters_by_chunk() {
        let mut world = World::new(WorldSize::new(256), 1);
        world.enable_render_indices();
        let stack = ItemStack { kind: ItemKind::Stick, tag: None, count: 1 };
        let id = world
            .item_entities
            .drop_stack(1, WorldPos { x: 50.0, y: 50.0 }, stack, 0);
        assert_ne!(id, 0);
        let mut chunk_3 = Vec::new();
        world.for_each_render_item_in_chunks(3, 3, 3, 3, |item| chunk_3.push(item.id));
        assert!(chunk_3.contains(&id), "дроп лежит в чанке (3,3)");
        let mut chunk_0 = Vec::new();
        world.for_each_render_item_in_chunks(0, 0, 0, 0, |item| chunk_0.push(item.id));
        assert!(chunk_0.is_empty());
        assert_eq!(world.item_entities.get(id).map(|item| item.id), Some(id));
    }
}
