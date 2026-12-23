//! Геометрия placeholder-блоков.

use super::*;

/// Общие меши placeholder-блоков: по одному на индекс атласа. Квад
/// единичный (0..1 в плоскости XY), поэтому один меш обслуживает все
/// заглушки одного вида тайла; размер и высота приходят из `Transform`.
#[derive(Default)]
pub(super) struct FallbackQuads {
    quads: Vec<Option<Handle<Mesh>>>,
}

impl FallbackQuads {
    /// Меш для вида тайла; создаётся при первом обращении.
    fn handle(
        &mut self,
        meshes: &mut Assets<Mesh>,
        index: u8,
        tile_uv: &[[f32; 4]],
    ) -> Handle<Mesh> {
        let index = index as usize;
        if self.quads.len() <= index {
            self.quads.resize(index + 1, None);
        }
        self.quads[index]
            .get_or_insert_with(|| meshes.add(fallback_quad_mesh(index as u8, tile_uv)))
            .clone()
    }
}

pub(super) fn build_fallback_block(
    commands: &mut Commands,
    render: &mut TerrainRender,
    meshes: &mut Assets<Mesh>,
    world: &World,
    material: &Handle<TerrainMaterial>,
    block: BlockPos,
    lod: u32,
    tile_uv: &[[f32; 4]],
    counts: &mut Vec<u32>,
) -> BuiltBlock {
    let step = block_tiles_for_lod(lod);
    let surface = fallback_block_surface(world, block, step, counts);
    // Меш общий на вид тайла (единичный квад), поэтому в `BuiltBlock::mesh`
    // его нет: `despawn_block` не должен удалять ассет из кэша.
    let mesh = surface.as_ref().map(|surface| {
        render
            .fallback_quads
            .handle(meshes, surface.index, tile_uv)
    });
    // Размер и высота заглушки — в Transform: сам меш единичный.
    let transform = match &surface {
        Some(surface) => Transform::from_translation(
            block_origin(block, step) + Vec3::Z * surface.elevation,
        )
        .with_scale(Vec3::new(
            surface.width_tiles * WORLD_TILE_SIZE,
            surface.height_tiles * WORLD_TILE_SIZE,
            1.0,
        )),
        None => Transform::from_translation(block_origin(block, step)),
    };
    // Fallback-блок всегда принадлежит активной сцене: видимость по умолчанию
    // (`Inherited` для root-сущности = видима).
    // Заглушка — единичный квад [0,1]² на z = 0; масштаб задаёт Transform.
    let aabb = Aabb::from_min_max(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0));
    let entity = spawn_block_entity(
        commands,
        transform,
        mesh.as_ref(),
        material,
        Visibility::default(),
        aabb,
    );
    BuiltBlock {
        entity: entity.id(),
        mesh: None,
        decor_meshes: Vec::new(),
        // LOD fallback-блока — реальный LOD сетки: по нему выводится размер
        // блока (шаг) и решается, нужна ли полная пересборка.
        lod,
        fallback: true,
    }
}

/// Данные плоской заглушки блока, не зависящие от меша: доминирующий вид
/// тайла, средняя высота и размер участка у края мира.
struct FallbackSurface {
    index: u8,
    elevation: f32,
    width_tiles: f32,
    height_tiles: f32,
}

fn fallback_block_surface(
    world: &World,
    block: BlockPos,
    step: i32,
    counts: &mut Vec<u32>,
) -> Option<FallbackSurface> {
    let sample_step = (step / 8).max(1);
    let base_x = block.x * step;
    let base_y = block.y * step;
    let world_tiles = world.size.tiles() as i32;
    let tile_kinds = TileType::non_empty_count();
    // Счётчики видов — из общего scratch: при массовом заполнении вида это
    // тысячи placeholder'ов, и вектор на каждый — лишний мусор для аллокатора.
    counts.clear();
    counts.resize(tile_kinds, 0);

    for y in (0..step).step_by(sample_step as usize) {
        for x in (0..step).step_by(sample_step as usize) {
            let tile = TilePos {
                x: base_x + x,
                y: base_y + y,
            };
            if tile.x >= world_tiles || tile.y >= world_tiles {
                continue;
            }
            if let Some(index) = tile_atlas_index(world.terrain_kind(tile)) {
                counts[index as usize] += 1;
            }
        }
    }
    // `dominant_atlas_index` уже возвращает индекс атласа: обратное
    // превращение в `TileType` и снова в индекс было лишним round-trip.
    let index = dominant_atlas_index(counts)?;
    Some(FallbackSurface {
        index,
        elevation: height_to_world(cell_height(world, base_x, base_y, step, world_tiles)),
        width_tiles: (world_tiles - base_x).clamp(0, step) as f32,
        height_tiles: (world_tiles - base_y).clamp(0, step) as f32,
    })
}

/// Единичный квад заглушки: UV вида тайла, `UV_1 = [0,1]` (верхняя грань,
/// контактная тень выключена). Масштаб и высота задаются Transform'ом.
fn fallback_quad_mesh(index: u8, tile_uv: &[[f32; 4]]) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        atlas_uv_coordinates(tile_uv[index as usize]).to_vec(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, vec![[0.0, 1.0]; 4]);
    mesh.insert_indices(Indices::U16([0, 1, 2, 0, 2, 3].into()));
    // Нормали не считаем: материал terrain unlit (см. ensure_ground_material),
    // шейдер без атрибута нормали компилируется без VERTEX_NORMALS.
    mesh
}
