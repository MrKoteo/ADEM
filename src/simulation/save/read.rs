//! Чтение сохранения: разбор байтов в состояние симуляции со строгой
//! валидацией (битый или подменённый файл даёт `SaveError`, а не панику).
//! Структурные проверки уровня формата — в `validate.rs`, поля уровня
//! записи проверяются здесь. Разделы формата — в doc-комментарии
//! `save/mod.rs`.

use crate::simulation::chunk::{ChunkExtras, SparseLayer, TerrainTiles, CHUNK_TILES};
use crate::simulation::climate::build_climate_maps;
use crate::simulation::heightmap::Heightmap;
use crate::simulation::entities::{EntityKind, EntityState, EntityStore, Facing, Gender, HumanMind, SimEntity};
use crate::simulation::items::{
    Inventory, ItemKind, ItemStack, ItemTag, SlotArea, ARMOR_SLOTS, BAUBLE_SLOTS, CLOTHES_SLOTS,
    MISC_SLOTS,
};
use crate::simulation::needs::NeedKind;
use crate::simulation::objects::{BuildingKind, ObjectKind, ObjectStage, WorldObject};
use crate::simulation::scheduler::{Scheduler, SchedulerSnapshot, Task, TaskKind};
use crate::simulation::settlement::{Settlement, Settlements};
use crate::simulation::tile::{ResourceKind, TileType};
use crate::simulation::world::{ChunkPos, HutClaim, TilePos, World, WorldPos};
use super::validate::{validate_container_layer, validate_scheduler_tick, validate_world_size};
use super::{SaveError, SaveHeader, SavedControl, SavedGame, MAGIC, SAVE_FORMAT_VERSION};
mod entities;
mod reader;
mod scheduler;
mod world;

use entities::{read_entities, read_settlements};
use reader::Reader;
use scheduler::read_task_kind;
use world::{
    read_heightmap, read_hut_claims, read_item_entities, read_mine_tunnels, read_projectile,
    read_resource_layers, read_sparse_containers, read_sparse_crops, read_sparse_items,
    read_sparse_objects, read_stuck_spear,
};

/// Читает только заголовок сохранения (для списка слотов).
///
/// `bytes` может быть префиксом файла: функция читает ровно столько,
/// сколько нужно, и не требует, чтобы данные кончались вместе с заголовком.
pub fn read_header(bytes: &[u8]) -> Result<SaveHeader, SaveError> {
    let mut r = Reader::new(bytes);
    let magic = r.read_bytes(4)?;
    if magic != MAGIC {
        return Err(SaveError::BadMagic);
    }
    let format_version = r.read_u32()?;
    let len = r.read_u8()? as usize;
    let game_version = String::from_utf8_lossy(r.read_bytes(len)?).into_owned();
    let seed = r.read_u64()?;
    let tick = r.read_u64()?;
    let world_side = r.read_u32()?;
    Ok(SaveHeader {
        format_version,
        game_version,
        seed,
        tick,
        world_side,
    })
}
/// Разбирает байты сохранения целиком. Строгая проверка: лишние данные
/// в конце файла считаются повреждением, а не расширением формата.
pub fn load_game(bytes: &[u8]) -> Result<SavedGame, SaveError> {
    let header = read_header(bytes)?;
    if header.format_version != SAVE_FORMAT_VERSION {
        return Err(SaveError::UnsupportedFormat {
            found: header.format_version,
            expected: SAVE_FORMAT_VERSION,
        });
    }

    let mut r = Reader::new(bytes);
    // Пропускаем заголовок: разбор повторяет read_header по позициям.
    r.skip(4 + 4 + 1 + header.game_version.len())?;
    let seed = r.read_u64()?;
    let tick = r.read_u64()?;
    let side = r.read_u32()?;

    // Мир: размер обязан быть корректным — WorldSize::new иначе зажал бы его.
    let size = validate_world_size(side)?;
    let chunks_per_side = World::chunks_per_side(size);
    let ambient = r.read_f32()?;
    let saved_cps = r.read_u32()?;
    if saved_cps != chunks_per_side {
        return Err(SaveError::BadData("число чанков не совпадает с размером"));
    }

    let mut chunks = Vec::with_capacity((chunks_per_side * chunks_per_side) as usize);
    for _ in 0..chunks_per_side * chunks_per_side {
        let tag = r.read_u8()?;
        let terrain = match tag {
            0 => TerrainTiles::Uniform(
                TileType::from_discriminant(r.read_u8()?).ok_or(SaveError::BadData("вид тайла"))?,
            ),
            1 => {
                let mut arr = Box::new([TileType::Empty; CHUNK_TILES]);
                for slot in arr.iter_mut() {
                    *slot = TileType::from_discriminant(r.read_u8()?)
                        .ok_or(SaveError::BadData("вид тайла"))?;
                }
                TerrainTiles::Full(arr)
            }
            _ => return Err(SaveError::BadData("тип слоя рельефа")),
        };
        let heights = read_heightmap(&mut r)?;
        let resources = read_resource_layers(&mut r)?;
        let objects = read_sparse_objects(&mut r)?;
        let items = read_sparse_items(&mut r)?;
        let crops = read_sparse_crops(&mut r)?;
        let containers = read_sparse_containers(&mut r)?;
        // Контейнер существует только у тайла станции и по размеру совпадает
        // с ёмкостью её вида; разъехавшиеся слои — повреждение.
        validate_container_layer(&objects, &containers)?;
        let extras = if resources.is_empty()
            && items.is_empty()
            && crops.is_empty()
            && containers.is_empty()
        {
            None
        } else {
            Some(Box::new(ChunkExtras {
                resources,
                items,
                crops,
                containers,
            }))
        };
        chunks.push(crate::simulation::chunk::Chunk {
            terrain,
            heights,
            objects,
            extras,
        });
    }

    // Существа.
    let entities = read_entities(&mut r)?;

    // Поселения.
    let settlements = read_settlements(&mut r, size.tiles())?;

    let hut_claims = read_hut_claims(&mut r, side)?;
    let mines = read_mine_tunnels(&mut r, side)?;

    // Снаряды и воткнутые копья.
    let next_projectile_id = r.read_u64()?;
    let projectiles_len = r.read_u32()?;
    if projectiles_len > 1_000_000 {
        return Err(SaveError::BadData("слишком много снарядов"));
    }
    let mut projectiles = Vec::with_capacity(projectiles_len as usize);
    let mut previous_projectile = 0_u64;
    for _ in 0..projectiles_len {
        let projectile = read_projectile(&mut r)?;
        if projectile.id == 0 || projectile.id >= next_projectile_id || projectile.id <= previous_projectile {
            return Err(SaveError::BadData("id снаряда"));
        }
        previous_projectile = projectile.id;
        projectiles.push(projectile);
    }
    let spears_len = r.read_u32()?;
    if spears_len > 1_000_000 {
        return Err(SaveError::BadData("слишко много воткнутых копьёв"));
    }
    let mut stuck_spears = Vec::with_capacity(spears_len as usize);
    for _ in 0..spears_len {
        stuck_spears.push(read_stuck_spear(&mut r)?);
    }

    // Item-сущности дропа.
    let item_entities = read_item_entities(&mut r, side)?;

    // Планировщик.
    let sched_tick = r.read_u64()?;
    validate_scheduler_tick(sched_tick, tick)?;
    let next_id = r.read_u64()?;
    let cancelled_len = r.read_u64()?;
    let mut cancelled = Vec::with_capacity(cancelled_len.min(1 << 20) as usize);
    for _ in 0..cancelled_len {
        cancelled.push(r.read_u64()?);
    }
    let buckets = r.read_u64()?;
    let mut near = Vec::with_capacity(buckets.min(4096) as usize);
    for _ in 0..buckets {
        let count = r.read_u64()?;
        let mut bucket = Vec::with_capacity(count.min(1 << 20) as usize);
        for _ in 0..count {
            let id = r.read_u64()?;
            let kind = read_task_kind(&mut r, chunks_per_side)?;
            bucket.push(Task { id, kind });
        }
        near.push(bucket);
    }
    let far_len = r.read_u64()?;
    let mut far = Vec::with_capacity(far_len.min(1 << 20) as usize);
    for _ in 0..far_len {
        let far_tick = r.read_u64()?;
        let id = r.read_u64()?;
        let kind = read_task_kind(&mut r, chunks_per_side)?;
        far.push((far_tick, Task { id, kind }));
    }

    // Управление: id захваченного существа и флаг ИИ.
    let controlled = match r.read_u8()? {
        0 => None,
        1 => Some(r.read_u64()?),
        _ => return Err(SaveError::BadData("тег захвата")),
    };
    let controlled_ai = match r.read_u8()? {
        0 => false,
        1 => true,
        _ => return Err(SaveError::BadData("флаг ИИ захвата")),
    };
    let control = SavedControl {
        controlled,
        controlled_ai,
    };

    // Лишние данные в конце файла считаются повреждением.
    if r.remaining() != 0 {
        return Err(SaveError::BadData("лишние данные в конце файла"));
    }

    let scheduler = Scheduler::from_snapshot(SchedulerSnapshot {
        current_tick: sched_tick,
        near,
        far,
        next_id,
        cancelled,
    });
    let (climate, moisture) = build_climate_maps(size.tiles(), seed);

    let mut world = World {
        size,
        seed,
        chunks_per_side,
        chunks,
        entities,
        ambient_temperature_c: ambient,
        climate,
        moisture,
        projectiles,
        stuck_spears,
        next_projectile_id,
        item_entities,
        // Прогресс ломания и рубки — транзиент: после загрузки зажатие начинать заново.
        building_breaks: std::collections::HashMap::new(),
        tree_chops: std::collections::HashMap::new(),
        fauna_scratch: Default::default(),
        entity_scratch: Default::default(),
        ai_scratch: Default::default(),
        land_scratch: Default::default(),
        item_scratch: Default::default(),
        // Статичные данные подгружает app-слой после загрузки мира.
        knowledge: Default::default(),
        craft_book: Default::default(),
        settlements,
        hut_claims,
        mines,
        notices: Vec::new(),
        object_index: Default::default(),
        render_dirty: Vec::new(),
    };
    for (&pos, claim) in &world.hut_claims {
        if !world
            .object_at(pos)
            .is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Hut))
        {
            return Err(SaveError::BadData("заявка дома без дома"));
        }
        for &resident in &claim.residents {
            if resident != 0 && world.entities.get(resident).is_none() {
                return Err(SaveError::BadData("житель дома не найден"));
            }
        }
    }
    world.rebuild_object_index();
    if let Some(id) = control.controlled {
        if id == 0 || world.entities.get(id).is_none() {
            return Err(SaveError::BadData("захваченное существо не найдено"));
        }
    } else if control.controlled_ai {
        return Err(SaveError::BadData("флаг ИИ без захвата"));
    }
    Ok(SavedGame {
        seed,
        tick,
        world,
        scheduler,
        control,
    })
}
