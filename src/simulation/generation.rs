//! Процедурная генерация карты: Heightmap — источник истины.
//!
//! Схема:
//! 1. Базовое поле высот: архетип карты из seed, domain warp, континенты,
//!    гребневый шум гор и спад к краям. Всё ниже уровня моря сразу получает
//!    0 — океан/море плоские без постобработки.
//! 2. Сглаживание и термальная эрозия: плавные склоны, пологие берега.
//! 3. Гидрология: бессточное заполнение депрессий, водосборы, реки, озёра.
//!    BFS-выравнивание осталось только у озёр (у моря высота уже 0).
//! 4. Классификация: тип тайла выводится из итоговой высоты, климата
//!    (температура и влажность — постоянные карты 2×2) и воды.
//! 5. Объекты, ресурсы и дикая природа — отдельными RNG-потоками.
//!
//! `HeightField` — временный буфер генерации (1 Б/тайл); в чанки он
//! записывается один раз в конце и освобождается до установки мира.

pub(crate) mod height;
mod coast;
mod hydrology;

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng}; // Bevy 0.20 / rand 0.10: RngExt вместо Rng

use super::chunk::{SparseLayer, TerrainTiles, CHUNK_SIZE, CHUNK_TILES};
use super::climate::CLIMATE_CELL_TILES;
use super::entities::EntityKind;
use super::heightmap::{Heightmap, HEIGHT_MAX};
use super::objects::{CHERRY_BUSH_CHANCE, WorldObject};
use super::tile::{ResourceKind, TileType};
use super::world::{TilePos, World, WorldPos, WorldSize};

use coast::{
    apply_shore_ramp, apply_water_depth, limit_soil_slope, raise_land_above_water, CoastField,
};
use height::{
    erode_thermal, fill_base_heights, smooth_heights, HeightField, MapArchetype, BEACH_BAND_SUB,
    HEIGHT_SUB, MOUNTAIN_HEIGHT, STONE_HEIGHT, TREE_LINE_SUB,
};
use hydrology::{build_hydrology, WaterKind};
use super::noise::{fbm, smoothstep};

#[cfg(test)] // используется тестами через `generation::*`
pub(crate) use height::{elevation_at, height_for_elevation};

/// Масштаб шума мха, тайлов: мелкий масштаб даёт пятна-области, а не крап.
const MOSS_SCALE: f32 = 20.0;
/// Порог мшистости: доля лесной травы, зарастающей мхом.
/// Меньше - больше мха.
const MOSS_THRESHOLD: f32 = 0.64;
/// Максимальная ширина пляжа от воды, тайлов.
const BEACH_MAX_DIST: u8 = 2;

/// Сгенерировать мир: рельеф + вода + ресурсы + объекты + существа.
#[cfg(test)] // синхронный вариант для тестов; игра идёт через cancellable
pub fn generate_world(size: WorldSize, seed: u64) -> World {
    generate_world_cancellable(size, seed, &|| false, &|_| {})
        .expect("generation without cancellation always completes")
}

/// Доли прогресса этапов генерации (аргумент колбэка — 0..=1). Значения
/// подобраны по замерам: долгие проходы — базовые высоты, гидрология и
/// береговая карта; остальные двигают планку мелкими шагами.
const STAGE_HEIGHTS: f32 = 0.25;
const STAGE_SMOOTH: f32 = 0.30;
const STAGE_ERODE: f32 = 0.34;
const STAGE_HYDROLOGY: f32 = 0.62;
const STAGE_COAST: f32 = 0.72;
const STAGE_SHORE_RAMP: f32 = 0.76;
const STAGE_SLOPE: f32 = 0.79;
const STAGE_RAISE: f32 = 0.81;
const STAGE_CLASSIFY: f32 = 0.92;
const STAGE_CONTENT: f32 = 0.96;
const STAGE_WILDLIFE: f32 = 0.98;

/// Генерация мира с проверкой отмены на каждом проходе и отчётом о прогрессе
/// (`progress` получает долю 0..=1 — для прогресса-бара в UI). Архетип
/// выбирается детерминированно из seed.
#[cfg(test)]
pub fn generate_world_cancellable(
    size: WorldSize,
    seed: u64,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(f32),
) -> Option<World> {
    generate_world_with_archetype(size, seed, None, cancelled, progress)
}

/// Генерация мира с фиксированным архетипом рельефа (`None` — выбор по seed).
pub fn generate_world_with_archetype(
    size: WorldSize,
    seed: u64,
    archetype: Option<MapArchetype>,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(f32),
) -> Option<World> {
    progress(0.0);
    let mut world = World::new(size, seed);
    let n = size.tiles() as i32;
    let archetype = archetype.unwrap_or_else(|| MapArchetype::for_seed(seed));

    let mut heights = HeightField::new(n as usize);
    // Глубина ниже уровня моря по исходной высоте: только для поиска моря.
    let mut sea_depth = vec![0_u8; (n * n) as usize];
    if !fill_base_heights(
        &mut heights,
        &mut sea_depth,
        n,
        seed,
        archetype,
        cancelled,
        &|fraction| progress(STAGE_HEIGHTS * fraction),
    ) {
        return None;
    }
    progress(STAGE_HEIGHTS);
    // Плавность до квантования: глобальное сглаживание и эрозия в u16.
    if !smooth_heights(&mut heights, &sea_depth, n, cancelled) {
        return None;
    }
    progress(STAGE_SMOOTH);
    if !erode_thermal(&mut heights, &sea_depth, n, cancelled) {
        return None;
    }
    progress(STAGE_ERODE);
    let mut water = build_hydrology(&mut heights, &sea_depth, n, cancelled)?;
    drop(sea_depth);
    progress(STAGE_HYDROLOGY);
    // Единая карта берега: расстояние до воды/суши, уровень и вид ближайшей
    // воды. Используется глубиной, пляжами, влажностью и береговым пандусом.
    let coast = CoastField::build(&heights, &water, n, cancelled)?;
    progress(STAGE_COAST);
    apply_water_depth(&mut water, &coast);
    if !apply_shore_ramp(&mut heights, &coast, n, cancelled) {
        return None;
    }
    progress(STAGE_SHORE_RAMP);
    if !limit_soil_slope(&mut heights, &water, n, cancelled) {
        return None;
    }
    progress(STAGE_SLOPE);
    if !raise_land_above_water(&mut heights, &water, n, cancelled) {
        return None;
    }
    progress(STAGE_RAISE);

    // Классификация — построчный обход чанков: прогресс внутри этапа, чтобы
    // планка не замирала на самом долгом после гидрологии проходе.
    let span = STAGE_CLASSIFY - STAGE_RAISE;
    let classify_progress = |fraction: f32| progress(STAGE_RAISE + span * fraction);
    if !classify_and_write(
        &mut world,
        &heights,
        &water,
        &coast,
        seed,
        cancelled,
        &classify_progress,
    ) {
        return None;
    }
    // Вода и берег нужны были только классификации; высоты — ещё содержимому.
    drop(water);
    drop(coast);
    progress(STAGE_CLASSIFY);
    if !place_content(&mut world, &heights, seed, cancelled) {
        return None;
    }
    drop(heights);
    if !place_ore_veins(&mut world, seed, cancelled) {
        return None;
    }
    progress(STAGE_CONTENT);

    let mut rng = StdRng::seed_from_u64(seed ^ 0x5EED_AAAA_BBBB_CCCC);
    if !spawn_wildlife(&mut world, &mut rng, cancelled) || !spawn_rabbits(&mut world, &mut rng, cancelled) {
        return None;
    }
    progress(STAGE_WILDLIFE);

    // Слои рельефа/высот уже собраны через `from_tiles` (однородные чанки
    // сразу Uniform), а правки глины в `place_content` сжаты на месте.
    let chunks_per_side = world.chunks_per_side as usize;
    for index in 0..world.chunks.len() {
        if index % chunks_per_side == 0 && cancelled() {
            return None;
        }
        if index % chunks_per_side == 0 {
            progress(
                STAGE_WILDLIFE + (1.0 - STAGE_WILDLIFE) * (index / chunks_per_side) as f32 / chunks_per_side as f32,
            );
        }
    }
    // Чанки писались напрямую — индекс объектов строится после генерации.
    world.rebuild_object_index();
    progress(1.0);

    Some(world)
}

/// Классифицирует тайлы и записывает рельеф/высоты в чанки.
fn classify_and_write(
    world: &mut World,
    heights: &HeightField,
    water: &[WaterKind],
    coast: &CoastField,
    seed: u64,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(f32),
) -> bool {
    let n = world.size.tiles() as i32;
    let width = n as usize;
    let chunks_per_side = world.chunks_per_side as usize;
    // Прибрежная добавка влажности и мох считаются без полноразмерных
    // временных карт: для текущего ряда чанков нужна лишь узкая полоса
    // ячеек 2×2, а не side² буферов на весь мир.
    const CELL: usize = CLIMATE_CELL_TILES as usize;
    const CELLS_PER_CHUNK: usize = CHUNK_SIZE / CELL;
    let mut moss = MossRows::new(n as usize, seed);
    let climate = &world.climate;
    let moisture_map = &world.moisture;

    for cy in 0..chunks_per_side {
        if cy % 8 == 0 && cancelled() {
            return false;
        }
        if cy % 8 == 0 {
            progress(cy as f32 / chunks_per_side as f32);
        }
        moss.prepare_row(cy, CELLS_PER_CHUNK);
        for cx in 0..chunks_per_side {
            let chunk_index = cy * chunks_per_side + cx;
            let base_x = (cx * CHUNK_SIZE) as i32;
            let base_y = (cy * CHUNK_SIZE) as i32;

            // Прибрежный бонус каждой ячейки 2×2 этого чанка (8×8 ячеек).
            let mut coastal = [[0.0_f32; CELLS_PER_CHUNK]; CELLS_PER_CHUNK];
            for (by, row) in coastal.iter_mut().enumerate() {
                let cell_y = cy * CELLS_PER_CHUNK + by;
                let sample_y = (cell_y * CELL + CELL / 2).min(n as usize - 1);
                for (bx, slot) in row.iter_mut().enumerate() {
                    let cell_x = cx * CELLS_PER_CHUNK + bx;
                    let sample_x = (cell_x * CELL + CELL / 2).min(n as usize - 1);
                    let distance = coast.land_distance(sample_y * width + sample_x) as f32;
                    *slot = 0.18 * (1.0 - smoothstep(distance / 12.0));
                }
            }

            let mut tiles = [TileType::Empty; CHUNK_TILES];
            let mut tile_heights = [0_u8; CHUNK_TILES];
            for ly in 0..CHUNK_SIZE {
                let y = base_y + ly as i32;
                for lx in 0..CHUNK_SIZE {
                    let x = base_x + lx as i32;
                    let index = y as usize * width + x as usize;
                    let local = ly * CHUNK_SIZE + lx;
                    let height_sub = heights.get(x, y);
                    let height = quantize_height(height_sub);
                    let annual_temperature = climate.annual_temperature_c(x, y, height);
                    let bonus = coastal[ly / CELL][lx / CELL];
                    let moisture = (moisture_map.moisture_at(x, y) + bonus
                        - (height as f32 / HEIGHT_MAX as f32) * 0.10)
                        .clamp(0.0, 1.0);
                    let moss_value = moss.at(x, y);
                    tile_heights[local] = height;
                    let beach = beach_kind_at(heights, water, coast, index, x, y);
                    tiles[local] = classify_tile(
                        water[index],
                        height,
                        beach,
                        annual_temperature,
                        moisture,
                        moss_value,
                    );
                }
            }

            let chunk = &mut world.chunks[chunk_index];
            chunk.terrain = TerrainTiles::from_tiles(&tiles);
            chunk.heights = Heightmap::from_tiles(&tile_heights);
        }
    }
    true
}

/// Квантует подуровни генерации в итоговый `u8` 0..255.
#[inline]
fn quantize_height(height: u16) -> u8 {
    ((height + HEIGHT_SUB / 2) / HEIGHT_SUB).min(HEIGHT_MAX as u16) as u8
}

/// Тип тайла по итоговой высоте, температуре, влажности и пляжу.
fn classify_tile(
    water: WaterKind,
    height: u8,
    beach: BeachKind,
    annual_temperature_c: f32,
    moisture: f32,
    moss: f32,
) -> TileType {
    if water.is_water() {
        return match water {
            WaterKind::SeaShallow | WaterKind::Lake => TileType::Water,
            WaterKind::SeaDeep | WaterKind::LakeDeep => TileType::DeepWater,
            WaterKind::SeaOcean => TileType::Ocean,
            WaterKind::River => TileType::River,
            WaterKind::None => TileType::Empty,
        };
    }

    match beach {
        // Берега рек — всегда гравий; морские/озёрные — песок, кроме
        // холодных и высоких, где тоже уместнее гравий.
        BeachKind::Gravel => return TileType::Gravel,
        BeachKind::Sand => {
            return if annual_temperature_c < -5.0 || height > MOUNTAIN_HEIGHT {
                TileType::Gravel
            } else {
                TileType::Sand
            };
        }
        BeachKind::None => {}
    }

    if height >= MOUNTAIN_HEIGHT {
        return TileType::Mountain;
    }
    if height >= STONE_HEIGHT {
        return TileType::Stone;
    }

    // Биом по непрерывной влажности; мох — пятнами мелкого шума в лесу.
    if moisture < 0.30 {
        TileType::Dirt
    } else if moisture < 0.58 {
        TileType::Grass
    } else if moisture > 0.55 && annual_temperature_c > -5.0 && moss > MOSS_THRESHOLD {
        TileType::Moss
    } else {
        TileType::ForestGrass
    }
}

/// Окно строк карты мха в ячейках 2×2: нужно лишь несколько строк вокруг
/// текущего ряда чанков, а не вся карта side². Кольцо вмещает все строки,
/// которые могут понадобиться за один ряд чанков, плюс одну сверху/снизу.
const MOSS_WINDOW: usize = CHUNK_SIZE / CLIMATE_CELL_TILES as usize + 2;

/// Скользящий кэш строк карты мха по ячейкам 2×2. Буферы строк
/// переиспользуются между рядами чанков (без аллокаций на каждую строку).
struct MossRows {
    side: usize,
    cell: usize,
    n: usize,
    seed: u64,
    stamps: [usize; MOSS_WINDOW],
    rows: [Vec<u8>; MOSS_WINDOW],
}

impl MossRows {
    fn new(n: usize, seed: u64) -> Self {
        let cell = CLIMATE_CELL_TILES as usize;
        let side = n.div_ceil(cell);
        Self {
            side,
            cell,
            n,
            seed,
            stamps: [usize::MAX; MOSS_WINDOW],
            rows: std::array::from_fn(|_| vec![0_u8; side]),
        }
    }

    fn ensure_row(&mut self, cell_y: usize) {
        let slot = cell_y % MOSS_WINDOW;
        if self.stamps[slot] == cell_y {
            return;
        }
        let y = (cell_y * self.cell + self.cell / 2).min(self.n - 1) as f32;
        for (cx, value) in self.rows[slot].iter_mut().enumerate() {
            let x = (cx * self.cell + self.cell / 2).min(self.n - 1) as f32;
            let moss = moss_at(x, y, self.seed);
            *value = (moss * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        self.stamps[slot] = cell_y;
    }

    /// Готовит строки мха для ряда чанков `cy`.
    fn prepare_row(&mut self, cy: usize, cells_per_chunk: usize) {
        let start = (cy * cells_per_chunk).saturating_sub(1).min(self.side - 1);
        let end = (cy * cells_per_chunk + cells_per_chunk).min(self.side - 1);
        for row in start..=end {
            self.ensure_row(row);
        }
    }

    /// Билинейная выборка, бит-в-бит совпадающая с полной картой мха.
    /// Строки для текущего ряда чанков подготовлены `prepare_row`.
    fn at(&self, x: i32, y: i32) -> f32 {
        let cell = self.cell as f32;
        let fx = x as f32 / cell - 0.5;
        let fy = y as f32 / cell - 0.5;
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let max = self.side as i32 - 1;
        let left = x0.clamp(0, max) as usize;
        let right = (x0 + 1).clamp(0, max) as usize;
        let top_y = y0.clamp(0, max) as usize;
        let bottom_y = (y0 + 1).clamp(0, max) as usize;
        let top_row = &self.rows[top_y % MOSS_WINDOW];
        let bottom_row = &self.rows[bottom_y % MOSS_WINDOW];
        let a = top_row[left] as f32;
        let b = top_row[right] as f32;
        let c = bottom_row[left] as f32;
        let d = bottom_row[right] as f32;
        let top = a + (b - a) * tx;
        let bottom = c + (d - c) * tx;
        (top + (bottom - top) * ty) / 255.0
    }
}

/// Мшистость тайла: мелкий шум — пятна мха, а не одиночный крап.
fn moss_at(x: f32, y: f32, seed: u64) -> f32 {
    let fx = x / MOSS_SCALE;
    let fy = y / MOSS_SCALE;
    fbm(fx + 211.0, fy + 137.0, seed ^ 0x0DD5_1DEA, 2)
}

/// Вид пляжа: обычный песчаный или гравийный (русла рек и холодные берега).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BeachKind {
    None,
    Sand,
    Gravel,
}

/// Вид пляжа тайла по единой береговой карте: суша в пределах
/// `BEACH_MAX_DIST` от воды и в полосе `BEACH_BAND_SUB` над её уровнем.
/// Считается на месте при классификации — без полноразмерной битовой карты.
#[inline]
fn beach_kind_at(
    heights: &HeightField,
    water: &[WaterKind],
    coast: &CoastField,
    index: usize,
    x: i32,
    y: i32,
) -> BeachKind {
    if water[index].is_water() {
        return BeachKind::None;
    }
    let distance = coast.land_distance(index);
    if distance == 0 || distance > BEACH_MAX_DIST {
        return BeachKind::None;
    }
    let level = coast.max_water_level(index);
    let height = heights.get(x, y);
    if height <= level || height > level + BEACH_BAND_SUB {
        return BeachKind::None;
    }
    // Берега рек — гравий, морей и озёр — песок (холод/высота
    // превратят его в гравий на классификации).
    if coast.max_water_kind(index) == WaterKind::River {
        BeachKind::Gravel
    } else {
        BeachKind::Sand
    }
}

/// Объекты, ресурсы и глина. Отдельный RNG-поток, чтобы правки объектов не
/// сдвигали шум рельефа.
fn place_content(
    world: &mut World,
    heights: &HeightField,
    seed: u64,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    let chunks_per_side = world.chunks_per_side as usize;
    let mut rng = StdRng::seed_from_u64(seed ^ 0x0B1E_C7A5_1234_5678);
    for cy in 0..chunks_per_side {
        if cancelled() {
            return false;
        }
        for cx in 0..chunks_per_side {
            let chunk = &mut world.chunks[cy * chunks_per_side + cx];
            // Объекты и ресурсы копятся в порядке обхода тайлов (индексы
            // строго возрастают) и одним блоком отдаются слою — без O(n)
            // сдвигов при каждой вставке.
            let mut objects = thin_vec::ThinVec::new();
            let mut clay = thin_vec::ThinVec::new();
            let mut terrain_changed = false;
            for ly in 0..CHUNK_SIZE {
                for lx in 0..CHUNK_SIZE {
                    let idx = ly * CHUNK_SIZE + lx;
                    let x = (cx * CHUNK_SIZE + lx) as i32;
                    let y = (cy * CHUNK_SIZE + ly) as i32;
                    let height = heights.get(x, y);
                    match chunk.terrain.get(idx) {
                        TileType::ForestGrass | TileType::Moss
                            if height < TREE_LINE_SUB =>
                        {
                            let r = rng.random::<f32>();
                            let object = if r < 0.18 {
                                Some(WorldObject::tree())
                            } else if r < 0.22 {
                                Some(WorldObject::apple_tree_with_fruit(
                                    rng.random_range(32..=80),
                                ))
                            } else if r < 0.25 {
                                Some(if rng.random::<f32>() < CHERRY_BUSH_CHANCE {
                                    WorldObject::cherry_bush_with_fruit(rng.random_range(32..=80))
                                } else {
                                    WorldObject::bush()
                                })
                            } else if r < 0.253 {
                                Some(WorldObject::rock(5 + rng.random_range(0..10)))
                            } else {
                                None
                            };
                            if let Some(object) = object {
                                objects.push((idx as u8, object));
                            }
                        }
                        TileType::Grass if height < TREE_LINE_SUB => {
                            if rng.random::<f32>() < 0.03 {
                                let object = if rng.random::<f32>() < CHERRY_BUSH_CHANCE {
                                    WorldObject::cherry_bush_with_fruit(rng.random_range(32..=80))
                                } else {
                                    WorldObject::bush()
                                };
                                objects.push((idx as u8, object));
                            }
                        }
                        TileType::Stone | TileType::Mountain | TileType::Gravel
                            if rng.random::<f32>() < 0.04 =>
                        {
                            objects.push((
                                idx as u8,
                                WorldObject::rock(5 + rng.random_range(0..10)),
                            ));
                        }
                        _ => {}
                    }

                    // Глина на низкой земле/траве; руды генерируются жилами
                    // отдельным проходом.
                    if matches!(
                        chunk.terrain.get(idx),
                        TileType::Grass | TileType::Dirt
                    ) && height < TREE_LINE_SUB
                        && rng.random::<f32>() < 0.02
                    {
                        terrain_changed |= chunk.terrain.set(idx, TileType::Clay);
                        clay.push((idx as u8, 30 + rng.random_range(0..50)));
                    }
                }
            }
            if terrain_changed {
                chunk.terrain.try_compress();
            }
            chunk.objects = SparseLayer::from_sorted(objects);
            if !clay.is_empty() {
                chunk
                    .extras_mut()
                    .resources
                    .set_layer(ResourceKind::Clay, SparseLayer::from_sorted(clay));
            }
        }
    }
    true
}

/// Средняя частота жил на чанк: медь — одна жила на 5×5 чанков,
/// олово — на 8×8 чанков. Балансировка — этими константами.
pub const COPPER_VEIN_CHANCE_PER_CHUNK: f32 = 1.0 / 25.0;
pub const TIN_VEIN_CHANCE_PER_CHUNK: f32 = 1.0 / 64.0;

/// Параметры жилы: большой радиус, вытянутость и запас в ядре.
const VEIN_RADIUS_MIN_TILES: i32 = 8;
const VEIN_RADIUS_MAX_TILES: i32 = 16;
const VEIN_ELONGATION_PERCENT_MIN: i32 = 150;
const VEIN_ELONGATION_PERCENT_MAX: i32 = 250;
const VEIN_CORE_AMOUNT_MIN: u16 = 20_000;
const VEIN_CORE_AMOUNT_MAX: u16 = 60_000;

/// Жила руды: вытянутый эллипс с плавным спадом запаса к краям.
struct OreVein {
    center: TilePos,
    radius_x: f32,
    radius_y: f32,
    cos: f32,
    sin: f32,
    core: f32,
    kind: ResourceKind,
}

impl OreVein {
    /// Запас в тайле на смещении от центра; 0 вне жилы.
    fn amount_at(&self, dx: i32, dy: i32) -> u16 {
        let dx = dx as f32;
        let dy = dy as f32;
        let lx = dx * self.cos + dy * self.sin;
        let ly = -dx * self.sin + dy * self.cos;
        let nx = lx / self.radius_x;
        let ny = ly / self.radius_y;
        let d2 = nx * nx + ny * ny;
        if d2 >= 1.0 {
            return 0;
        }
        let falloff = 1.0 - d2;
        (self.core * falloff * falloff).round().min(u16::MAX as f32) as u16
    }

    fn apply(&self, world: &mut World) {
        let radius = self.radius_x.ceil() as i32;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let amount = self.amount_at(dx, dy);
                if amount == 0 {
                    continue;
                }
                let pos = TilePos {
                    x: self.center.x + dx,
                    y: self.center.y + dy,
                };
                if world.contains_tile(pos) {
                    world.add_resource(pos, self.kind, amount);
                }
            }
        }
    }
}

/// Генерирует рудные жилы под любыми тайлами; перекрытия суммируются
/// с насыщением, каждый вид хранится в своём слое. Отдельный RNG-поток.
fn place_ore_veins(world: &mut World, seed: u64, cancelled: &dyn Fn() -> bool) -> bool {
    let chunks_per_side = world.chunks_per_side;
    let mut rng = StdRng::seed_from_u64(seed ^ 0x0BE5_7E47_51A1_77E5);
    for cy in 0..chunks_per_side {
        if cancelled() {
            return false;
        }
        for cx in 0..chunks_per_side {
            for kind in [ResourceKind::Copper, ResourceKind::Tin] {
                let chance = match kind {
                    ResourceKind::Copper => COPPER_VEIN_CHANCE_PER_CHUNK,
                    ResourceKind::Tin => TIN_VEIN_CHANCE_PER_CHUNK,
                    _ => unreachable!(),
                };
                if rng.random::<f32>() >= chance {
                    continue;
                }
                let radius = rng.random_range(VEIN_RADIUS_MIN_TILES..=VEIN_RADIUS_MAX_TILES);
                let elongation = rng.random_range(
                    VEIN_ELONGATION_PERCENT_MIN..=VEIN_ELONGATION_PERCENT_MAX,
                ) as f32 / 100.0;
                let core = rng.random_range(VEIN_CORE_AMOUNT_MIN..=VEIN_CORE_AMOUNT_MAX) as f32;
                let angle = rng.random::<f32>() * std::f32::consts::PI;
                let (sin, cos) = angle.sin_cos();
                let center = TilePos {
                    x: cx as i32 * CHUNK_SIZE as i32  +  rng.random_range(0..CHUNK_SIZE as i32),
                    y: cy as i32 * CHUNK_SIZE as i32  +  rng.random_range(0..CHUNK_SIZE as i32),
                };
                let radius_x = radius as f32;
                let radius_y = radius as f32 / elongation;
                OreVein {
                    center,
                    radius_x,
                    radius_y,
                    cos,
                    sin,
                    core,
                    kind,
                }
                .apply(world);
            }
        }
    }
    true
}

/// Плотность заселения: одно существо на столько тайлов площади.
const TILES_PER_ANIMAL: u32 = 8192;
const MAX_ANIMALS: u32 = 64;

fn spawn_wildlife(
    world: &mut World,
    rng: &mut StdRng,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    let tiles = world.size.tiles();
    let count = (tiles * tiles / TILES_PER_ANIMAL).clamp(1, MAX_ANIMALS);
    let side = tiles as i32;
    let mut placed = 0_u32;
    let mut attempts = 0_u32;

    while placed < count && attempts < count * 100 {
        if cancelled() {
            return false;
        }
        attempts += 1;
        let pos = TilePos {
            x: rng.random_range(0..side),
            y: rng.random_range(0..side),
        };
        if world.terrain_kind(pos).is_water() {
            continue;
        }
        world
            .entities
            .spawn(EntityKind::Wolf, WorldPos::of_tile_center(pos));
        placed += 1;
    }
    true
}

/// Плотность кроликов: одно существо на столько тайлов площади.
const TILES_PER_RABBIT: u32 = 4096;
const MAX_RABBITS: u32 = 128;

fn spawn_rabbits(
    world: &mut World,
    rng: &mut StdRng,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    let tiles = world.size.tiles();
    let count = (tiles * tiles / TILES_PER_RABBIT).clamp(1, MAX_RABBITS);
    let side = tiles as i32;
    let mut placed = 0_u32;
    let mut attempts = 0_u32;

    while placed < count && attempts < count * 100 {
        if cancelled() {
            return false;
        }
        attempts += 1;
        let pos = TilePos {
            x: rng.random_range(0..side),
            y: rng.random_range(0..side),
        };
        if !matches!(
            world.terrain_kind(pos),
            TileType::Grass | TileType::ForestGrass
        ) {
            continue;
        }
        world
            .entities
            .spawn(EntityKind::Rabbit, WorldPos::of_tile_center(pos));
        placed += 1;
    }
    true
}
