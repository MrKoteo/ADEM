//! Тесты рендера: LOD и переходы, агрегация тайлов, атлас, меши блоков,
//! а также UI-виджеты, не требующие графики (EditableText).

use crate::rendering::{
    BlockPos, build_block_mesh, dominant_atlas_index, lod_for_scale,
};

/// UV-таблица тестового атласа тайлов: чистые тесты сборки меша не грузят
/// PNG, но обязаны передать корректную раскладку. Сетка 4×4, ячейка 36 px.
fn tile_uv_table() -> Vec<[f32; 4]> {
    const CELL: u32 = 36;
    const COLS: u32 = 5;
    const SIZE: f32 = COLS as f32 * CELL as f32;
    (0..crate::simulation::tile::TileType::non_empty_count())
        .map(|index| {
            let col = index as u32 % COLS;
            let row = index as u32 / COLS;
            let x = col * CELL + 2;
            let y = row * CELL + 2;
            [
                x as f32 / SIZE,
                y as f32 / SIZE,
                (x + 32) as f32 / SIZE,
                (y + 32) as f32 / SIZE,
            ]
        })
        .collect()
}
use crate::simulation::generation::generate_world;
use crate::simulation::tile::TileType;
use crate::simulation::world::WorldSize;
use crate::simulation::TILE_SIZE;

/// Квады подсветки шахты: рамка не перекрывает себя и не выходит за тайл,
/// все треугольники имеют одинаковый обход.
#[test]
fn mine_overlay_fill_and_border_cover_expected_area() {
    use crate::rendering::test_tile_overlay_meshes;
    use crate::simulation::TilePos;

    let world = crate::simulation::World::new(WorldSize::new(128), 1);
    let pos = TilePos { x: 2, y: 3 };
    let tile_size = TILE_SIZE * std::f32::consts::SQRT_2;
    let ((fill_pos, fill_idx), (border_pos, border_idx)) =
        test_tile_overlay_meshes(&world, pos);
    let area = |positions: &[[f32; 3]], indices: &[u32]| {
        let mut total = 0.0;
        let (triangles, _) = indices.as_chunks::<3>();
        for tri in triangles {
            let a = positions[tri[0] as usize];
            let b = positions[tri[1] as usize];
            let c = positions[tri[2] as usize];
            let cross = (b[0] - a[0]) * (c[1] - a[1])
                - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(cross > 0.0, "треугольник должен смотреть в камеру");
            total += cross * 0.5;
        }
        total
    };
    let full = tile_size * tile_size;
    assert!((area(&fill_pos, &fill_idx) - full).abs() < 0.01);
    let border_frac = 0.06;
    let expected_border = full * (4.0 * border_frac - 4.0 * border_frac * border_frac);
    assert!((area(&border_pos, &border_idx) - expected_border).abs() < 0.01);
    let x0 = pos.x as f32 * tile_size;
    let y0 = pos.y as f32 * tile_size;
    for vertex in fill_pos.iter().chain(border_pos.iter()) {
        assert!(vertex[0] >= x0 - 0.01 && vertex[0] <= x0 + tile_size + 0.01);
        assert!(vertex[1] >= y0 - 0.01 && vertex[1] <= y0 + tile_size + 0.01);
    }
}

/// LOD растёт при отдалении камеры: 0, пока ячейка не доросла до тайла,
/// затем +1 на каждое удвоение масштаба, и не выходит за предел.
/// Пороги вычисляются из TARGET_CELL_PX, чтобы тест не зависел от тюнинга.
#[test]
fn lod_grows_with_camera_scale() {
    use crate::rendering::{MAX_LOD, TARGET_CELL_PX};
    use crate::simulation::TILE_SIZE;

    let step = TILE_SIZE / TARGET_CELL_PX;
    assert_eq!(lod_for_scale(0.25), 0);
    assert_eq!(lod_for_scale(1.0), 0);
    assert_eq!(lod_for_scale(step), 0);
    assert_eq!(lod_for_scale(step * 2.0), 1);
    assert_eq!(lod_for_scale(step * 4.0), 2);
    assert_eq!(lod_for_scale(step * 8.0), 3);
    assert_eq!(lod_for_scale(step * 4096.0), MAX_LOD);
    assert_eq!(lod_for_scale(1_000_000.0), MAX_LOD);
}

/// Размер terrain-меша зависит от LOD: L0 — по чанкам 16×16 (правка тайла
/// не пересобирает весь блок), L1 — 32×32, дальше 16·2^LOD — блок всегда
/// несёт 16×16 ячеек. Шаг делит все размеры мира (кратные 16), поэтому блоки
/// всегда ложатся на сетку.
#[test]
fn terrain_block_size_follows_lod() {
    use crate::rendering::{block_tiles_for_lod, MAX_LOD};
    assert_eq!(block_tiles_for_lod(0), 16);
    assert_eq!(block_tiles_for_lod(1), 32);
    assert_eq!(block_tiles_for_lod(2), 64);
    for lod in 2..=MAX_LOD {
        let step = block_tiles_for_lod(lod);
        assert_eq!(step, 16 << lod);
        // Блок — всегда 16×16 ячеек LOD: меш не растёт с отдалением.
        assert_eq!(step >> lod, 16);
    }
}

/// Счётчик предмета скрывается, когда он меньше четырёх экранных пикселей,
/// и всегда скрыт при укрупнённом LOD.
#[test]
fn item_count_labels_obey_screen_size_and_lod() {
    use crate::rendering::item_counts_visible;
    assert!(item_counts_visible(1.0), "ровно 4 px — показываем");
    assert!(item_counts_visible(0.5), "при приближении текст читаем");
    assert!(!item_counts_visible(1.01), "меньше 4 px — скрываем");
    assert!(
        !item_counts_visible(crate::simulation::TILE_SIZE),
        "на LOD выше нулевого текст скрыт"
    );
}

/// Доминирующий тайл игнорирует пустые клетки, при равенстве берёт меньший индекс.
#[test]
fn dominant_tile_aggregation() {
    let mut counts = vec![0_u32; crate::simulation::tile::TileType::non_empty_count()];
    assert_eq!(dominant_atlas_index(&counts), None);
    counts[3] = 2;
    counts[6] = 5;
    assert_eq!(dominant_atlas_index(&counts), Some(6));
    counts[3] = 5;
    assert_eq!(dominant_atlas_index(&counts), Some(3));
}

// Индексы атласа: Empty не рисуется, остальные виды идут подряд.
//#[test]

/// UV-прямоугольники тестовой раскладки лежат внутри атласа и не вырождены.
#[test]
fn tile_uv_stays_inside_texture() {
    for (index, uv) in tile_uv_table().iter().enumerate() {
        let [u0, v0, u1, v1] = *uv;
        assert!(0.0 <= u0 && u0 < u1 && u1 <= 1.0, "битый U-диапазон: {index}");
        assert!(0.0 <= v0 && v0 < v1 && v1 <= 1.0, "битый V-диапазон: {index}");
    }
}

/// Меш блока содержит по кваду на ячейку сетки LOD — и на однородных чанках
/// (быстрый путь), и на смешанных (общий путь с подсчётом).
#[test]
fn block_mesh_quad_count_matches_lod() {
    let world = generate_world(WorldSize::new(256), 42);

    let mesh = build_block_mesh(&world, BlockPos { x: 0, y: 0 }, 0, &tile_uv_table())
        .expect("LOD 0");
    // LOD 0 строится по чанкам 16×16: правка пересобирает маленький меш.
    assert!(mesh.count_vertices() >= 16 * 16 * 4);
    assert!(mesh.indices().is_some_and(|indices| indices.len() >= 16 * 16 * 6));

    let mesh = build_block_mesh(&world, BlockPos { x: 0, y: 0 }, 3, &tile_uv_table())
        .expect("LOD 3");
    assert!(mesh.count_vertices() >= 8 * 8 * 4);
    assert!(
        mesh.indices().is_some_and(|indices| indices.len() >= 8 * 8 * 6)
    );
}

/// UV_1.x хранит тип грани (0 — верх, 1 — стенка −X, 2 — стенка −Y),
/// UV_1.y — контактную тень: низ 0, верх 1; у верхних граней 1.
#[test]
fn terrain_mesh_has_face_type_and_wall_gradient_uv() {
    use bevy::mesh::{Mesh, VertexAttributeValues};
    use crate::simulation::{TilePos, World};

    let mut world = World::new(WorldSize::new(256), 1);
    world.set_terrain(TilePos { x: 0, y: 0 }, TileType::Mountain);
    world.set_height(TilePos { x: 0, y: 0 }, 200);
    let mesh = build_block_mesh(&world, BlockPos { x: 0, y: 0 }, 0, &tile_uv_table())
        .expect("mountain tile");
    let uv_b = match mesh.attribute(Mesh::ATTRIBUTE_UV_1) {
        Some(VertexAttributeValues::Float32x2(values)) => values,
        _ => panic!("terrain mesh must have UV_1 for wall contact shadow"),
    };
    assert_eq!(uv_b.len(), mesh.count_vertices());
    // Верхняя грань: тип 0, wall_t = 1.
    for value in &uv_b[0..4] {
        assert_eq!(*value, [0.0, 1.0]);
    }
    // Две стенки по 4 вершины: низ-низ-верх-верх; тип грани различает −X и −Y.
    for (wall, face) in [1.0_f32, 2.0].into_iter().enumerate() {
        let base = 4 + wall * 4;
        assert_eq!(uv_b[base], [face, 0.0]);
        assert_eq!(uv_b[base + 1], [face, 0.0]);
        assert_eq!(uv_b[base + 2], [face, 1.0]);
        assert_eq!(uv_b[base + 3], [face, 1.0]);
    }
}

#[test]
fn adjacent_equal_height_tiles_do_not_create_internal_walls() {
    use crate::simulation::TilePos;

    let mut world = crate::simulation::World::new(WorldSize::new(256), 1);
    world.set_terrain(TilePos { x: 63, y: 0 }, TileType::Mountain);
    world.set_terrain(TilePos { x: 64, y: 0 }, TileType::Mountain);
    // Одинаковая высота на границе блоков: внутренней стенки быть не должно.
    world.set_height(TilePos { x: 63, y: 0 }, 200);
    world.set_height(TilePos { x: 64, y: 0 }, 200);

    let left = build_block_mesh(&world, BlockPos { x: 3, y: 0 }, 0, &tile_uv_table())
        .expect("left mountain");
    let right = build_block_mesh(&world, BlockPos { x: 4, y: 0 }, 0, &tile_uv_table())
        .expect("right mountain");

    // Two tops and three visible outside walls; the shared edge crosses a block boundary.
    assert_eq!(left.count_vertices() + right.count_vertices(), 20);
    let index_count = |mesh: &bevy::mesh::Mesh| mesh.indices().map(|indices| indices.len()).unwrap_or(0);
    assert_eq!(index_count(&left) + index_count(&right), 30);
}

/// Переход LOD: продолжение стройки, отмена при возврате, перезапуск при смене.
#[test]
fn lod_transition_decisions() {
    use crate::rendering::{LodTransition, lod_transition_for};
    assert_eq!(lod_transition_for(0, 0, None), LodTransition::None);
    assert_eq!(lod_transition_for(0, 0, Some(2)), LodTransition::Cancel);
    assert_eq!(lod_transition_for(2, 0, Some(2)), LodTransition::Continue);
    assert_eq!(lod_transition_for(3, 0, Some(2)), LodTransition::Start);
    assert_eq!(lod_transition_for(1, 0, None), LodTransition::Start);
}

/// Частичный блок у края мира не читает тайлы за его границей.
#[test]
fn block_mesh_handles_partial_edge_block() {
    // 288 тайлов = 18 блоков по 16 на LOD 0: частичных блоков нет, но
    // блок у самого края не читает тайлы за границей мира.
    let world = generate_world(WorldSize::new(288), 7);
    let mesh = build_block_mesh(&world, BlockPos { x: 17, y: 17 }, 0, &tile_uv_table());
    assert!(mesh.is_some(), "блок у края должен строиться");
    // На LOD 2 блок 64×64 у края мира частичный (288 = 4.5·64) — тоже
    // строится без выхода за границу.
    let mesh = build_block_mesh(&world, BlockPos { x: 4, y: 4 }, 2, &tile_uv_table());
    assert!(mesh.is_some(), "частичный блок LOD 2 должен строиться");
}

/// Сброс текста поля правит буфер на месте и не трогает настройки виджета:
/// пересоздание компонента ломало отрисовку текста и курсора.
#[test]
fn editable_reset_keeps_widget_state() {
    use crate::ui::bottom_panel::reset_editable;
    use bevy::text::{EditableText, TextEdit};
    let mut editable = EditableText::new("256");
    editable.max_characters = Some(5);
    reset_editable(&mut editable, "1024");
    assert_eq!(editable.value().to_string(), "1024");
    assert_eq!(editable.max_characters, Some(5));
    assert!(editable
        .pending_edits
        .iter()
        .any(|edit| matches!(edit, TextEdit::TextEnd(_))));
}

// Видимые области по альфе считаются в долях текстуры, правая и нижняя
// границы — исключающие; пустая (полностью прозрачная) текстура — None.
//#[test]

/// Дилатация прямоугольником: непрозрачная точка расширяется на радиус
/// во все стороны, окно у краёв обрезается, прозрачная маска не растёт.
#[test]
fn dilate_mask_expands_by_radius() {
    use crate::rendering::dilate_mask;

    let mut mask = vec![false; 25];
    mask[2 * 5 + 2] = true; // точка (2, 2) в сетке 5×5
    let dilated = dilate_mask(&mask, 5, 5, 1, 1);
    for y in 1..=3 {
        for x in 1..=3 {
            assert!(dilated[y * 5 + x], "точка ({x}, {y}) должна быть закрашена");
        }
    }
    // Углы сетки за пределами радиуса остаются прозрачными.
    assert!(!dilated[0] && !dilated[4] && !dilated[20] && !dilated[24]);
    // Радиус больше текстуры: закрашено всё, выхода за границы нет.
    assert!(dilate_mask(&mask, 5, 5, 7, 7).iter().all(|pixel| *pixel));
    assert!(dilate_mask(&[false; 9], 3, 3, 2, 2)
        .iter()
        .all(|pixel| !pixel));
}

// Канвас контура больше исходника на двойной радиус с каждой стороны,
// непрозрачные пиксели — белые и лежат со сдвигом на радиус.
//#[test]

/// Радиус дилатации компенсирует плотность пикселей текстуры: контур
/// одной мировой толщины у человека (128 текселей на 16 мировых) и волка
/// (128 на 32), минимум — один тексель.
#[test]
fn outline_radius_matches_texel_density() {
    use crate::rendering::{OUTLINE_THICKNESS_PX, outline_radius_texels};
    let human = outline_radius_texels(128, 16.0);
    let wolf = outline_radius_texels(128, 32.0);
    assert_eq!(human, (OUTLINE_THICKNESS_PX * 8.0).round() as u32);
    assert_eq!(wolf, (OUTLINE_THICKNESS_PX * 4.0).round() as u32);
    assert!(human > wolf, "более плотная текстура — больший радиус");
    assert_eq!(outline_radius_texels(1, 1000.0), 1, "минимум один тексель");
}

/// Грубый отсекатель спрайтов обязан быть консервативным: всё, что камера
/// действительно видит (точка на любой высоте рельефа внутри экранного
/// прямоугольника в камерных осях), не должно отсекаться — иначе спрайты
/// исчезали бы у края экрана.
#[test]
fn ground_cull_keeps_every_visible_point() {
    use bevy::camera::OrthographicProjection;
    use bevy::math::{Vec2, Vec3};
    use bevy::prelude::Transform;
    use crate::rendering::GroundCull;

    // Камера как в игре: изометрия, наклон 30°, смотрит на карту с большой
    // высоты; масштаб и viewport — как в окне 1280×720.
    let target = Vec3::new(1000.0, 1000.0, 50.0);
    let distance = 4096.0 * crate::rendering::isometric::WORLD_TILE_SIZE * 2.0;
    let horizontal = (std::f32::consts::PI / 6.0).cos();
    let yaw = 5.0 * std::f32::consts::FRAC_PI_4;
    let offset = Vec3::new(
        yaw.cos() * horizontal,
        yaw.sin() * horizontal,
        (std::f32::consts::PI / 6.0).sin(),
    ) * distance;
    let transform = Transform::from_translation(target + offset).looking_at(target, Vec3::Z);
    let ortho = OrthographicProjection {
        scale: 3.0,
        ..OrthographicProjection::default_3d()
    };
    let viewport = Vec2::new(1280.0, 720.0);
    let cull = GroundCull::new(&transform, &ortho, viewport, 32.0);

    let right = transform.rotation * Vec3::X;
    let up = transform.rotation * Vec3::Y;
    let half = viewport * (ortho.scale * 0.5);
    let mut checked = 0;
    // Диапазон чанков для рендерного индекса обязан накрывать все точки,
    // которые проходит `GroundCull`.
    let chunks_per_side = 64;
    let (min_cx, max_cx, min_cy, max_cy) = cull.chunk_range(chunks_per_side);
    let chunk_span = crate::simulation::CHUNK_SIZE as f32 * crate::rendering::isometric::WORLD_TILE_SIZE;
    for gx in -200_i32..=200 {
        for gy in -200_i32..=200 {
            let ground = Vec2::new(target.x + gx as f32 * 20.0, target.y + gy as f32 * 20.0);
            // Разные высоты рельефа: 0..255 уровней.
            let height = (gx * 7 + gy * 13).rem_euclid(256) as f32;
            let point = Vec3::new(ground.x, ground.y, height);
            let delta = point - transform.translation;
            let on_screen = right.dot(delta).abs() <= half.x && up.dot(delta).abs() <= half.y;
            if on_screen {
                checked += 1;
                assert!(
                    cull.contains(ground),
                    "точка ({gx},{gy}) видна камере, но отсечена"
                );
            }
            if cull.contains(ground) {
                let cx = (ground.x / chunk_span).floor() as i32;
                let cy = (ground.y / chunk_span).floor() as i32;
                // Диапазон индекса обрезан по границам мира; точки за его
                // пределами в индексе и не хранятся.
                if (0..chunks_per_side).contains(&cx) && (0..chunks_per_side).contains(&cy) {
                    assert!(
                        (min_cx..=max_cx).contains(&cx) && (min_cy..=max_cy).contains(&cy),
                        "чанк ({cx},{cy}) видимой точки вне диапазона индекса"
                    );
                }
            }
        }
    }
    assert!(checked > 100, "проверено слишком мало видимых точек: {checked}");
}
