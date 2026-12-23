//! Сборка мешей terrain-блоков, рабочие буферы и выборка поверхности.

use super::*;

/// Блок всегда несёт 16×16 ячеек LOD (`block_tiles_for_lod(lod) == 16 << lod`),
/// поэтому рабочие массивы ячеек имеют фиксированный размер.
const BLOCK_CELLS: usize = LOD0_BLOCK_TILES as usize;
const BLOCK_STRIDE: usize = BLOCK_CELLS + 1;
const BLOCK_CELL_COUNT: usize = BLOCK_CELLS * BLOCK_CELLS;
const BLOCK_ELEV_COUNT: usize = BLOCK_STRIDE * BLOCK_STRIDE;

/// Переиспользуемые буферы сборки меша блока: `counts` не зависит от
/// конкретного блока, а массивы ячеек не требуют аллокаций и очистки.
pub(crate) struct BlockMeshScratch {
    pub(super) counts: Vec<u32>,
    /// Индекс атласа ячейки (`tile_atlas_index`), `None` — пусто/не рисуется.
    /// Хранится сразу индексом: второй проход не гоняет его через `TileType`.
    pub(super) kinds: [Option<u8>; BLOCK_CELL_COUNT],
    /// Высоты ячеек блока в мировых единицах с рамкой по левому/нижнему краю:
    /// `stride = cells + 1`, ячейка `(cx, cy)` лежит в
    /// `(cy + 1) * stride + (cx + 1)`. Рамка заранее хранит высоту соседа за
    /// границей блока (море/пусто/рельеф), чтобы горячий проход не ходил в
    /// мир повторно. Угол рамки не используется.
    pub(super) elev: [f32; BLOCK_ELEV_COUNT],
    /// Множество затронутых блоков при dirty-перестройке (не выделяется
    /// на каждую правку тайла).
    pub(super) blocks: HashSet<BlockPos>,
}

impl Default for BlockMeshScratch {
    fn default() -> Self {
        Self {
            counts: Vec::new(),
            kinds: [None; BLOCK_CELL_COUNT],
            elev: [0.0; BLOCK_ELEV_COUNT],
            blocks: HashSet::default(),
        }
    }
}

/// Пул вершинных буферов terrain-мешей. `Mesh` владеет своими `Vec`, поэтому
/// при удалении блока атрибуты извлекаются обратно (`despawn_block`) и
/// используются для следующего меша. Без пула каждая пересборка LOD-0 блока
/// аллоцировала позиции/UV/индексы/цвет заново.
///
/// Наборов несколько: при сборке сцены нового LOD блоки строятся пачкой,
/// и одного набора не хватало — буферы аллоцировались почти на каждый меш.
/// Пул небольшой: набор — это ≤ 3072 вершины (~100 КБ), 8 наборов < 1 МБ.
#[derive(Default)]
pub(crate) struct MeshBufferPool {
    free: Vec<MeshBuffers>,
}

impl MeshBufferPool {
    /// Забирает буферы под новую сборку (они пустеют, ёмкость сохраняется).
    fn take(&mut self) -> MeshBuffers {
        self.free.pop().unwrap_or_default()
    }

    /// Возвращает буферы в пул; сверх предела — просто отпускает.
    fn give(&mut self, buffers: MeshBuffers) {
        if self.free.len() < MAX_POOLED_MESHES {
            self.free.push(buffers);
        }
    }

    /// Возвращает буферы удалённого меша в пул.
    pub(super) fn reclaim(&mut self, mut mesh: Mesh) {
        let positions = match mesh.remove_attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(values)) => values,
            _ => Vec::new(),
        };
        let uvs = match mesh.remove_attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(VertexAttributeValues::Float32x2(values)) => values,
            _ => Vec::new(),
        };
        let uv_b = match mesh.remove_attribute(Mesh::ATTRIBUTE_UV_1) {
            Some(VertexAttributeValues::Float32x2(values)) => values,
            _ => Vec::new(),
        };
        let indices = match mesh.indices_mut().map(|indices| {
            std::mem::replace(indices, Indices::U16(Vec::new()))
        }) {
            Some(Indices::U16(values)) => values,
            _ => Vec::new(),
        };
        if positions.capacity() == 0 {
            // Нечего переиспользовать (пустой/чужой меш).
            return;
        }
        self.give(MeshBuffers {
            positions,
            uvs,
            uv_b,
            indices,
        });
    }
}

/// Сколько наборов вершинных буферов держим между сборками.
const MAX_POOLED_MESHES: usize = 8;

/// Буферы одной сборки, изъятые из пула.
#[derive(Default)]
struct MeshBuffers {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    uv_b: Vec<[f32; 2]>,
    indices: Vec<u16>,
}

/// Публичная обёртка без внешнего scratch — для тестов и разовых вызовов.
#[cfg(test)]
pub(crate) fn build_block_mesh(
    world: &World,
    block: BlockPos,
    lod: u32,
    tile_uv: &[[f32; 4]],
) -> Option<Mesh> {
    let step = block_tiles_for_lod(lod);
    build_block_mesh_cached(
        world,
        block,
        lod,
        step,
        tile_uv,
        &mut BlockMeshScratch::default(),
        &mut MeshBufferPool::default(),
    )
}

/// Строит меш блока с переиспользованием рабочих буферов. `step` — сторона
/// блока в тайлах для данного LOD (16/32/64/…): на ближнем LOD dirty-правка
/// пересобирает только меш чанка.
pub(crate) fn build_block_mesh_cached(
    world: &World,
    block: BlockPos,
    lod: u32,
    step: i32,
    tile_uv: &[[f32; 4]],
    scratch: &mut BlockMeshScratch,
    pool: &mut MeshBufferPool,
) -> Option<Mesh> {
    // CPU-копия вершин в MainWorld нужна только LOD 0: там правка тайла
    // пересобирает блок часто, и буферы ходят через пул. На дальних LOD
    // меш живёт только в RENDER_WORLD: иначе блоки держали бы в ОЗУ полную копию вершин.
    let keep_main = lod == 0;
    let cells = BLOCK_CELLS;
    let stride = BLOCK_STRIDE;
    debug_assert_eq!(step, block_tiles_for_lod(lod));
    let cell_tiles = 1_i32 << lod;
    let world_tiles = world.size.tiles() as i32;
    let base_x = block.x * step;
    let base_y = block.y * step;
    let tile_kinds = TileType::non_empty_count();
    // Один буфер счётчиков на весь блок: `cell_kind` очищает его на месте,
    // поэтому горячий путь не выделяет память на каждую ячейку.
    // Каждый накопитель счётчиков сам очищает `counts` перед заполнением;
    // массивы ячеек полностью перезаписываются ниже, поэтому чистить их
    // между блоками не нужно.
    scratch.counts.resize(tile_kinds, 0);
    let counts = &mut scratch.counts;
    let kinds = &mut scratch.kinds;
    let elev = &mut scratch.elev;

    // LOD 0: блок ровно совпадает с чанком (16×16), значит индексы ячеек
    // совпадают с линейными индексами тайлов чанка. Пер-ячеечный
    // `cell_surface` (поиск чанка, проверки границ, `counts.fill` по всем
    // видам и `dominant_atlas_index`) для 256 ячеек-однотайловок — лишняя
    // работа, а LOD 0 пересобирается чаще всех.
    const _: () = assert!(LOD0_BLOCK_TILES == CHUNK_SIZE as i32);
    let chunk_aligned = lod == 0
        && step == LOD0_BLOCK_TILES
        && base_x >= 0  &&  base_y >= 0
        && base_x + step <= world_tiles  &&  base_y + step <= world_tiles;

    // Высота ячейки в мировых единицах; пустая ячейка — 0.0 (в стенках она
    // не участвует, но как сосед даёт нулевую высоту).
    let elevation_of = |index: Option<u8>, height: u8| {
        if index.is_some() {
            height_to_world(height)
        } else {
            0.0
        }
    };

    if chunk_aligned {
        // Мир выровнен на чанк (`WorldSize`).
        let chunk = world.chunk(ChunkPos {
            x: block.x as u32,
            y: block.y as u32,
        });
        // `get` у `TerrainTiles`/`Heightmap` корректно отдаёт и `Uniform` поэтому оба пути безопасны.
        if let (TerrainTiles::Uniform(kind), Some(height)) = (&chunk.terrain, chunk.heights.uniform_value()) {
            let index = tile_atlas_index(*kind);
            kinds.fill(index);
            let elevation = elevation_of(index, height);
            for cy in 0..cells {
                let row = (cy + 1) * stride + 1;
                elev[row..row + cells].fill(elevation);
            }
        } else {
            for cy in 0..cells {
                for cx in 0..cells {
                    let idx = cy * cells + cx;
                    let index = tile_atlas_index(chunk.terrain.get(idx));
                    kinds[idx] = index;
                    elev[(cy + 1) * stride + cx + 1] = elevation_of(index, chunk.heights.get(idx));
                }
            }
        }
    } else {
        for cy in 0..cells {
            for cx in 0..cells {
                let x0 = base_x + cx as i32 * cell_tiles;
                let y0 = base_y + cy as i32 * cell_tiles;
                let (index, height) = cell_surface(world, x0, y0, cell_tiles, world_tiles, counts);
                kinds[cy * cells + cx] = index;
                elev[(cy + 1) * stride + cx + 1] = elevation_of(index, height);
            }
        }
    }
    // Рамка: левый столбец (cx = −1) и нижняя строка (cy = −1).
    for cy in 0..cells {
        elev[(cy + 1) * stride] = border_elevation(
            world,
            base_x - cell_tiles,
            base_y + cy as i32 * cell_tiles,
            cell_tiles,
            world_tiles,
            counts,
        );
    }
    for cx in 0..cells {
        elev[cx + 1] = border_elevation(
            world,
            base_x + cx as i32 * cell_tiles,
            base_y - cell_tiles,
            cell_tiles,
            world_tiles,
            counts,
        );
    }
    // Точный размер буферов: без него Vec растёт реаллокациями (квад на
    // ячейку + до двух стенок), а при сборке новой сцены пул почти пуст.
    let mut quads = 0_usize;
    for cy in 0..cells {
        for cx in 0..cells {
            if kinds[cy * cells + cx].is_none() {
                continue;
            }
            let idx = (cy + 1) * stride + cx + 1;
            let elevation = elev[idx];
            quads += 1;
            if elev[idx - 1] < elevation {
                quads += 1;
            }
            if elev[idx - stride] < elevation {
                quads += 1;
            }
        }
    }
    // Пустой блок не трогает пул: незачем трогать буферы.
    if quads == 0 {
        return None;
    }
    // Буферы берутся из пула: при пересборке блоков их ёмкость переходит от удалённых мешей. 
    // Мешам без MainWorld-копии пул бесполезен (после extraction атрибуты из MainWorld удаляются).
    let MeshBuffers {
        mut positions,
        mut uvs,
        mut uv_b,
        mut indices,
    } = if keep_main {
        pool.take()
    } else {
        MeshBuffers::default()
    };
    positions.clear();
    uvs.clear();
    uv_b.clear();
    indices.clear();
    positions.reserve(quads * 4);
    uvs.reserve(quads * 4);
    uv_b.reserve(quads * 4);
    indices.reserve(quads * 6);
    // `UV_1.x` — тип грани (0 верх, 1 стенка −X, 2 стенка −Y), `UV_1.y` —
    // контактная тень. Оба значения постоянны на кваде, но интерполируются
    // как обычные UV: шейдер округляет тип грани.
    const FACE_TOP: u8 = 0;
    const FACE_NEG_X: u8 = 1;
    const FACE_NEG_Y: u8 = 2;
    let mut push_quad = |points: [[f32; 3]; 4], texture_uvs: [[f32; 2]; 4], face: u8| {
        let base = positions.len() as u16;
        positions.extend(points);
        uvs.extend(texture_uvs);
        let face = face as f32;
        uv_b.extend(if face == FACE_TOP as f32 {
            [[face, 1.0]; 4]
        } else {
            [
                [face, 0.0],
                [face, 0.0],
                [face, 1.0],
                [face, 1.0],
            ]
        });
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    let point = |x: f32, y: f32, elevation: f32| {
        [x * WORLD_TILE_SIZE, y * WORLD_TILE_SIZE, elevation]
    };
    for cy in 0..cells {
        for cx in 0..cells {
            let Some(index) = kinds[cy * cells + cx] else {
                continue;
            };
            let cell_elev = (cy + 1) * stride + cx + 1;
            let elevation = elev[cell_elev];
            let lx0 = cx as f32 * cell_tiles as f32;
            let ly0 = cy as f32 * cell_tiles as f32;
            let lx1 = lx0 + cell_tiles as f32;
            let ly1 = ly0 + cell_tiles as f32;
            let top_uv = atlas_uv_coordinates(tile_uv[index as usize]);

            push_quad(
                [
                    point(lx0, ly0, elevation),
                    point(lx1, ly0, elevation),
                    point(lx1, ly1, elevation),
                    point(lx0, ly1, elevation),
                ],
                top_uv,
                FACE_TOP,
            );
            // Очень низкие стенки (< 0.3 тайла) заливаем основным цветом
            // тайла: выборка одного текселя дешевле растянутого атласа. UV центра
            // считаем лениво — у большинства ячеек плоских стенок нет.
            // Соседи уже посчитаны в рамке: левый (col −1) и нижний (row −1).
            for (neighbor_elevation, face) in [
                (elev[cell_elev - 1], FACE_NEG_X),
                (elev[cell_elev - stride], FACE_NEG_Y),
            ] {
                if neighbor_elevation >= elevation {
                    continue;
                }
                let wall = match face {
                    FACE_NEG_X => [
                        point(lx0, ly1, neighbor_elevation),
                        point(lx0, ly0, neighbor_elevation),
                        point(lx0, ly0, elevation),
                        point(lx0, ly1, elevation),
                    ],
                    _ => [
                        point(lx0, ly0, neighbor_elevation),
                        point(lx1, ly0, neighbor_elevation),
                        point(lx1, ly0, elevation),
                        point(lx0, ly0, elevation),
                    ],
                };
                let wall_uv = if elevation - neighbor_elevation < FLAT_WALL_MAX_WORLD {
                    let [u0, v0, u1, v1] = tile_uv[index as usize];
                    let center = [(u0 + u1) * 0.5, (v0 + v1) * 0.5];
                    [center; 4]
                } else {
                    top_uv
                };
                push_quad(wall, wall_uv, face);
            }
        }
    }

    debug_assert_eq!(positions.len(), quads * 4);
    debug_assert_eq!(indices.len(), quads * 6);

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        if keep_main {
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD
        } else {
            RenderAssetUsages::RENDER_WORLD
        },
    );
    let vertex_count = positions.len();
    // Меш блока не превышает 3072 вершин (16×16 ячеек × до 3 квадов):
    // u16-индексы вдвое компактнее u32 и меньше грузят индексовый буфер.
    debug_assert!(vertex_count <= u16::MAX as usize, "terrain block fits u16 indices");
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv_b);
    mesh.insert_indices(Indices::U16(indices));
    // Нормали не считаем: материал terrain unlit, освещение по нормалям
    // не считается, а без атрибута Bevy не включает VERTEX_NORMALS в шейдере.
    Some(mesh)
}

pub(super) fn atlas_uv_coordinates(uv: [f32; 4]) -> [[f32; 2]; 4] {
    let [u0, v0, u1, v1] = uv;
    [[u0, v1], [u1, v1], [u1, v0], [u0, v0]]
}

/// Средняя высота участка для placeholder-блока: на дальних LOD блок
/// покрывает до 1024² тайлов, и честный обход был бы миллионом чтений на
/// каждую плоскую заглушку. Для заглушки достаточно сетки 8×8 по участку.
/// За пределами мира — уровень моря, чтобы у края не появлялся обрыв.
pub(super) fn cell_height(world: &World, x0: i32, y0: i32, cell: i32, world_tiles: i32) -> u8 {
    let sample = if cell > 32 { (cell / 8) as usize } else { 1 };
    let mut sum = 0_u32;
    let mut count = 0_u32;
    for y in (0..cell).step_by(sample) {
        let ty = y0 + y;
        if ty < 0 || ty >= world_tiles { continue; }
        for x in (0..cell).step_by(sample) {
            let tx = x0 + x;
            if tx < 0 || tx >= world_tiles { continue; }
            if let Some(h) = world.height(TilePos { x: tx, y: ty }) {
                sum += u32::from(h);
                count += 1;
            }
        }
    }
    sum.checked_div(count)
        .map(|a| a as u8)
        .unwrap_or(crate::simulation::SEA_LEVEL)
}

/// Высота соседа за границей блока: за краем мира — уровень моря, пустая
/// ячейка — 0.0, иначе средняя высота участка.
fn border_elevation(
    world: &World,
    x0: i32,
    y0: i32,
    cell: i32,
    world_tiles: i32,
    counts: &mut [u32],
) -> f32 {
    let inside_world = x0 < world_tiles
        && y0 < world_tiles
        && x0 + cell > 0
        && y0 + cell > 0;
    if !inside_world {
        return crate::rendering::isometric::SEA_WORLD_HEIGHT;
    }
    let (index, height) = cell_surface(world, x0, y0, cell, world_tiles, counts);
    if index.is_some() {
        height_to_world(height)
    } else {
        0.0
    }
}

/// Индекс атласа и средняя высота ячейки LOD. Оба слоя читаются одним
/// проходом: на дальних LOD это вдвое меньше чтений тайлов, чем два
/// независимых обхода (`cell_kind` + `cell_height`). За пределами мира
/// высота — море. Возвращается именно индекс атласа, а не `TileType`:
/// второй проход сборки меша рисует по индексу, и промежуточный тип был
/// бы лишним round-trip'ом на каждую ячейку.
fn cell_surface(
    world: &World,
    x0: i32,
    y0: i32,
    cell: i32,
    world_tiles: i32,
    counts: &mut [u32],
) -> (Option<u8>, u8) {
    let chunk_side = CHUNK_SIZE as i32;
    // Ячейка LOD 0–4 (1–16 тайлов) целиком лежит в одном чанке: берём
    // `TerrainTiles`/`Heightmap` один раз и читаем тайлы напрямую.
    if cell <= chunk_side
        && x0 >= 0  &&  y0 >= 0
        && x0 + cell <= world_tiles  &&  y0 + cell <= world_tiles
        && x0 % chunk_side + cell <= chunk_side  &&  y0 % chunk_side + cell <= chunk_side
    {
        // После проверки границ координаты неотрицательны: беззнаковые
        // деление/остаток на степень двойки компилируются в сдвиг и маску.
        let wx = x0 as u32;
        let wy = y0 as u32;
        let chunk_size = CHUNK_SIZE as u32;
        let chunk = world.chunk(ChunkPos {
            x: wx / chunk_size,
            y: wy / chunk_size,
        });
        let local_x = (wx % chunk_size) as usize;
        let local_y = (wy % chunk_size) as usize;
        let height_uniform = chunk.heights.uniform_value();

        // Ячейка из одного тайла (LOD 0 и соседние клетки по краю блока):
        // счётчики видов и выбор доминанты не нужны — сразу индекс атласа.
        if cell == 1 {
            let idx = local_y * CHUNK_SIZE + local_x;
            let height = height_uniform.unwrap_or_else(|| chunk.heights.get(idx));
            return (tile_atlas_index(chunk.terrain.get(idx)), height);
        }
        let terrain_uniform = match &chunk.terrain {
            TerrainTiles::Uniform(kind) => Some(*kind),
            TerrainTiles::Full(_) => None,
        };
        if let (Some(kind), Some(height)) = (terrain_uniform, height_uniform) {
            return (tile_atlas_index(kind), height);
        }
        if let Some(kind) = terrain_uniform {
            // Вид один на всю ячейку; нужна только средняя высота.
            let width = cell as usize;
            let mut sum = 0_u32;
            match &chunk.heights {
                Heightmap::Uniform(height) => return (tile_atlas_index(kind), *height),
                Heightmap::Full(tiles) => {
                    for y in 0..width {
                        let row = (local_y + y) * CHUNK_SIZE + local_x;
                        for &value in &tiles[row..row + width] {
                            sum += u32::from(value);
                        }
                    }
                }
            }
            return (
                tile_atlas_index(kind),
                (sum / (width * width) as u32) as u8,
            );
        }

        // Вид неоднородный. Читаем срезы `Full`-слоёв напрямую.
        let TerrainTiles::Full(kind_tiles) = &chunk.terrain else {
            unreachable!("terrain is Full after the uniform branch");
        };
        let width = cell as usize;
        counts.fill(0);
        for y in 0..width {
            let row = (local_y + y) * CHUNK_SIZE + local_x;
            for &kind in &kind_tiles[row..row + width] {
                if let Some(index) = tile_atlas_index(kind) {
                    counts[index as usize] += 1;
                }
            }
        }
        let height = if let Some(height) = height_uniform {
            height
        } else {
            let Heightmap::Full(height_tiles) = &chunk.heights else {
                unreachable!("heightmap is Full when not uniform");
            };
            let mut sum = 0_u32;
            for y in 0..width {
                let row = (local_y + y) * CHUNK_SIZE + local_x;
                for &value in &height_tiles[row..row + width] {
                    sum += u32::from(value);
                }
            }
            (sum / (width * width) as u32) as u8
        };
        return (dominant_atlas_index(counts), height);
    }

    // Крупная ячейка (LOD 3+) пересекает чанки: идём по чанкам и читаем слои напрямую.
    counts.fill(0);
    let mut sum = 0_u32;
    let mut count = 0_u32;
    let x_start = x0.max(0);
    let y_start = y0.max(0);
    let x_end = (x0 + cell).min(world_tiles);
    let y_end = (y0 + cell).min(world_tiles);
    let chunk_size = CHUNK_SIZE as u32;
    let mut y = y_start;
    while y < y_end {
        let wy = y as u32;
        let chunk_y = wy / chunk_size;
        let y_stop = y_end.min((chunk_y as i32 + 1) * chunk_side);
        let mut x = x_start;
        while x < x_end {
            let wx = x as u32;
            let chunk_x = wx / chunk_size;
            let x_stop = x_end.min((chunk_x as i32 + 1) * chunk_side);
            let chunk = world.chunk(ChunkPos {
                x: chunk_x,  y: chunk_y,
            });
            let local_x = (wx % chunk_size) as usize;
            let local_y = (wy % chunk_size) as usize;
            let width = (x_stop - x) as usize;
            let height = (y_stop - y) as usize;
            let area = (width * height) as u32;
            let terrain_uniform = match &chunk.terrain {
                TerrainTiles::Uniform(kind) => Some(*kind),
                TerrainTiles::Full(_) => None,
            };
            let height_uniform = chunk.heights.uniform_value();
            // Однородный вид/высоты чанка умножаются на площадь сразу.
            if let Some(kind) = terrain_uniform && let Some(index) = tile_atlas_index(kind) {
                counts[index as usize] += area;
            }
            if let Some(height) = height_uniform {
                sum += u32::from(height) * area;
            }
            if terrain_uniform.is_none() || height_uniform.is_none() {
                // Срезы `Full`-слоёв — без match и проверки индекса на каждый тайл.
                let kinds = match &chunk.terrain {
                    TerrainTiles::Full(tiles) => Some(&tiles[..]),
                    TerrainTiles::Uniform(_) => None,
                };
                let heights = match &chunk.heights {
                    Heightmap::Full(tiles) => Some(&tiles[..]),
                    Heightmap::Uniform(_) => None,
                };
                for row in 0..height {
                    let base = (local_y + row) * CHUNK_SIZE + local_x;
                    let end = base + width;
                    if let Some(kinds) = kinds {
                        for &kind in &kinds[base..end] {
                            if let Some(index) = tile_atlas_index(kind) {
                                counts[index as usize] += 1;
                            }
                        }
                    }
                    if let Some(heights) = heights {
                        for &value in &heights[base..end] {
                            sum += u32::from(value);
                        }
                    }
                }
            }
            count += area;
            x = x_stop;
        }
        y = y_stop;
    }
    let index = dominant_atlas_index(counts);
    let height = sum
        .checked_div(count)
        .map(|average| average as u8)
        .unwrap_or(crate::simulation::SEA_LEVEL);
    (index, height)
}

/// Выбирает самый частый индекс тайла; при равенстве — меньший индекс.
pub(crate) fn dominant_atlas_index(counts: &[u32]) -> Option<u8> {
    let mut best_count = 0;
    let mut best_index = None;
    for (index, &count) in counts.iter().enumerate() {
        if count > best_count {
            best_count = count;
            best_index = Some(index as u8);
        }
    }
    best_index
}

/// Индекс тайла в атласе; `Empty` не рисуется.
pub(crate) fn tile_atlas_index(kind: TileType) -> Option<u8> {
    match kind {
        TileType::Empty => None,
        other => Some(other as u8 - 1),
    }
}
