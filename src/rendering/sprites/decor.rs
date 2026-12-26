//! Батч декора блока: объекты, культуры, предметы и счётчики.

use super::*;

/// Пиксельный шрифт счётчиков: 5×7 глифы цифр в одной маленькой текстуре.
/// Текст счётчика собирается из квадов цифр в общий меш блока, поэтому не
/// зависит от 2D-слоя и участвует в обычном Z-тесте мира.
const ITEM_COUNT_DISPLAY_SCALE: f32 = 0.6;
const ITEM_COUNT_GLYPH_W: usize = 5;
const ITEM_COUNT_GLYPH_H: usize = 7;
/// Ширина ячейки атласа: глиф и один прозрачный столбец зазора.
const ITEM_COUNT_CELL_W: u32 = 6;
const ITEM_COUNT_ATLAS_W: u32 = ITEM_COUNT_CELL_W * 10;
const ITEM_COUNT_ATLAS_H: u32 = 8;
/// Битовая строка сверху вниз; старший бит — левый пиксель глифа.
const ITEM_COUNT_GLYPHS: [[u8; ITEM_COUNT_GLYPH_H]; 10] = [
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110],
    [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
];

/// Текстура пиксельных цифр для счётчиков предметов (создаётся один раз).
pub(super) fn item_count_atlas_image() -> Image {
    let width = ITEM_COUNT_ATLAS_W;
    let height = ITEM_COUNT_ATLAS_H;
    let mut data = vec![0_u8; (width * height * 4) as usize];
    for (digit, rows) in ITEM_COUNT_GLYPHS.iter().enumerate() {
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..ITEM_COUNT_GLYPH_W {
                if bits & (1 << (ITEM_COUNT_GLYPH_W - 1 - col)) == 0 {
                    continue;
                }
                let x = digit as u32 * ITEM_COUNT_CELL_W + col as u32;
                let y = row as u32;
                let index = ((y * width + x) * 4) as usize;
                data[index..index + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// UV-прямоугольник цифры в атласе счётчиков.
fn item_count_digit_uv(digit: usize) -> [f32; 4] {
    let x0 = digit as f32 * ITEM_COUNT_CELL_W as f32;
    let x1 = x0 + ITEM_COUNT_GLYPH_W as f32;
    [
        x0 / ITEM_COUNT_ATLAS_W as f32,
        0.0,
        x1 / ITEM_COUNT_ATLAS_W as f32,
        ITEM_COUNT_GLYPH_H as f32 / ITEM_COUNT_ATLAS_H as f32,
    ]
}

/// Добавляет квады цифр числа в батч подписей блока. Число центрируется в
/// `anchor` и ориентируется осями камеры, как остальные billboard-спрайты.
fn push_item_count_label(batch: &mut QuadBatch, anchor: Vec3, count: u32, offsets: DecorOffsets) {
    if count < 2 {
        return;
    }
    let mut digits = [0_u8; 10];
    let mut len = 0;
    let mut value = count;
    while value > 0 && len < digits.len() {
        digits[len] = (value % 10) as u8;
        len += 1;
        value /= 10;
    }
    let world_height = ITEM_COUNT_FONT_SIZE * ITEM_COUNT_SCALE * ITEM_COUNT_DISPLAY_SCALE;
    let pixel = world_height / ITEM_COUNT_GLYPH_H as f32;
    let glyph_width = ITEM_COUNT_GLYPH_W as f32 * pixel;
    let spacing = pixel;
    let total_width = len as f32 * glyph_width + len.saturating_sub(1) as f32 * spacing;
    let mut x = -total_width * 0.5 + glyph_width * 0.5;
    for index in (0..len).rev() {
        let uv = item_count_digit_uv(digits[index] as usize);
        let center = anchor + offsets.camera_right * x;
        batch.push_axes(
            uv,
            center,
            offsets.camera_right * (glyph_width * 0.5),
            offsets.camera_up * (world_height * 0.5),
        );
        x += glyph_width + spacing;
    }
}

/// Геометрия декора одного блока, сгруппированная по атласу. Все квады
/// сливаются в один меш на атлас: в мире остаются единицы дочерних
/// Bevy-сущностей на блок вместо тысячи спрайтов-объектов. Визуал не
/// меняется — вершины считаются той же формулой, что у отдельных спрайтов.
#[derive(Default)]
pub(crate) struct BlockDecor {
    items: QuadBatch,
    sprites: QuadBatch,
    /// Кресты культур временно копятся отдельно: при обходе чанков они
    /// добавляются после всех объектов, как и раньше, — порядок квадов и
    /// глубинная сортировка не меняются.
    crops: QuadBatch,
    /// Квады количества у лежащих предметов (один меш на блок).
    labels: QuadBatch,
}

/// Буфер квадов одного атласа: позиции, UV и индексы для одного меша.
#[derive(Default)]
pub(super) struct QuadBatch {
    pub(super) positions: Vec<[f32; 3]>,
    pub(super) uvs: Vec<[f32; 2]>,
    pub(super) indices: Vec<u32>,
}

impl QuadBatch {
    /// Добавляет квад по готовым центру и полуосям. Порядок вершин и UV
    /// совпадает с `Rectangle` + `sprite_mesh`, поэтому картинка не сдвигается.
    #[inline]
    pub(super) fn push_axes(&mut self, uv: [f32; 4], center: Vec3, half_x: Vec3, half_y: Vec3) {
        let base = self.positions.len() as u32;
        let left = center - half_x;
        let right = center + half_x;
        let point = |v: Vec3| [v.x, v.y, v.z];
        // Порядок вершин как у Bevy `Rectangle`: (+h,+h), (−h,+h),
        // (−h,−h), (+h,−h). Это важно: UV назначаются именно в этом
        // порядке, иначе рисунок развернулся бы.
        self.positions.extend([
            point(right + half_y),
            point(left + half_y),
            point(left - half_y),
            point(right - half_y),
        ]);
        let [u0, v0, u1, v1] = uv;
        self.uvs
            .extend([[u1, v0], [u0, v0], [u0, v1], [u1, v1]]);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    /// Добавляет квад с трансформом (для одиночных спрайтов и тестов).
    pub(super) fn push(&mut self, uv: [f32; 4], transform: &Transform) {
        let half_x = transform.rotation * Vec3::new(transform.scale.x * 0.5, 0.0, 0.0);
        let half_y = transform.rotation * Vec3::new(0.0, transform.scale.y * 0.5, 0.0);
        self.push_axes(uv, transform.translation, half_x, half_y);
    }
    /// Дописывает геометрию другого батча в конец, сохраняя порядок вершин и перенумеровывая индексы.
    pub(super) fn append(&mut self, other: QuadBatch) {
        let base = self.positions.len() as u32;
        self.positions.extend(other.positions);
        self.uvs.extend(other.uvs);
        self.indices
            .extend(other.indices.into_iter().map(|index| index + base));
    }

    /// Собирает меш; пустой буфер не создаёт ассет.
    pub(super) fn into_mesh(self) -> Option<Mesh> {
        if self.positions.is_empty() {
            return None;
        }
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        mesh.insert_indices(Indices::U32(self.indices));
        Some(mesh)
    }
}

impl BlockDecor {
    fn batch_mut(&mut self, kind: AtlasKind) -> Option<&mut QuadBatch> {
        match kind {
            AtlasKind::Items => Some(&mut self.items),
            AtlasKind::Sprites => Some(&mut self.sprites),
            // Частицы не запекаются в меши блоков: у них свой атлас и отдельный рендер.
            AtlasKind::Particles => None,
        }
    }

    /// Крест из двух вертикальных квадов (костёр, культуры): плоскости XZ и
    /// YZ, без промежуточных кватернионов и трансформов.
    fn push_cross(
        &mut self,
        texture: AtlasTexture,
        uv: [f32; 4],
        anchor: Vec3,
        edge: f32,
        height: f32,
    ) {
        let Some(batch) = self.batch_mut(texture.kind) else {
            return;
        };
        let half_height = Vec3::Z * (height * 0.5);
        let half_edge = edge * 0.5;
        let center = anchor + half_height;
        batch.push_axes(uv, center, Vec3::X * half_edge, half_height);
        batch.push_axes(uv, center, Vec3::Y * half_edge, half_height);
    }

    /// Крест культуры: та же геометрия, что у костра, но в отдельный
    /// буфер, который дописывается после объектов блока.
    fn push_crop_cross(
        &mut self,
        texture: AtlasTexture,
        uv: [f32; 4],
        anchor: Vec3,
        edge: f32,
        height: f32,
    ) {
        let batch = match texture.kind {
            AtlasKind::Items => &mut self.items,
            AtlasKind::Sprites => &mut self.crops,
            AtlasKind::Particles => return,
        };
        let half_height = Vec3::Z * (height * 0.5);
        let half_edge = edge * 0.5;
        let center = anchor + half_height;
        batch.push_axes(uv, center, Vec3::X * half_edge, half_height);
        batch.push_axes(uv, center, Vec3::Y * half_edge, half_height);
    }

    /// Плоский декаль на поверхность тайла (склад).
    fn push_decal(
        &mut self,
        texture: AtlasTexture,
        uv: [f32; 4],
        anchor: Vec3,
        scale: f32,
    ) {
        let Some(batch) = self.batch_mut(texture.kind) else {
            return;
        };
        let half = WORLD_TILE_SIZE * scale * 0.5;
        batch.push_axes(
            uv,
            anchor + Vec3::Z * DECAL_Z_OFFSET,
            Vec3::X * half,
            Vec3::Y * half,
        );
    }

    /// Создаёт дочерние меши блока: атласы предметов и спрайтов, а также
    /// общий меш счётчиков количества с отдельным материалом цифр.
    pub(crate) fn spawn(
        self,
        parent: &mut EntityCommands,
        atlases: &TextureAtlases,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        sprite_assets: &mut WorldSpriteAssets,
        show_item_counts: bool,
    ) -> Vec<Handle<Mesh>> {
        let items = self.items.into_mesh();
        let mut sprites_batch = self.sprites;
        sprites_batch.append(self.crops);
        let sprites = sprites_batch.into_mesh();
        let labels = self.labels.into_mesh();
        let mut handles = Vec::with_capacity(3);
        parent.with_children(|parent| {
            for (kind, mesh) in [(AtlasKind::Items, items), (AtlasKind::Sprites, sprites)] {
                let Some(mesh) = mesh else {
                    continue;
                };
                let material = atlas_material(atlases, kind, false, sprite_assets, materials);
                let handle = meshes.add(mesh);
                handles.push(handle.clone());
                parent.spawn((
                    Mesh3d(handle),
                    MeshMaterial3d(material),
                    Transform::default(),
                ));
            }
            if let Some(mesh) = labels
                && let Some(material) = sprite_assets.item_count_material()
            {
                let handle = meshes.add(mesh);
                handles.push(handle.clone());
                // Один меш счётчиков на блок; видимость по зуму переключает общий компонент `ItemCountLabel`.
                parent.spawn((
                    Mesh3d(handle),
                    MeshMaterial3d(material),
                    Transform::default(),
                    if show_item_counts {
                        Visibility::Visible
                    } else {
                        Visibility::Hidden
                    },
                    ItemCountLabel,
                ));
            }
        });
        handles
    }
}

/// Спавнит весь декор блока: объекты/постройки, культуры и предметы.
/// `step` — сторона блока в тайлах (своя для LOD: 16/32/64). Вызывается
/// при сборке и обновлении блока; внутри — батчинг по атласам.
pub(crate) fn spawn_block_decor(
    parent: &mut EntityCommands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    sprite_assets: &mut WorldSpriteAssets,
    world: &World,
    block: BlockPos,
    step: i32,
    origin: Vec3,
    camera_rotation: Quat,
    atlases: &TextureAtlases,
    show_item_counts: bool,
) -> Vec<Handle<Mesh>> {
    let offsets = sprite_assets.decor_offsets(camera_rotation);
    let mut decor = BlockDecor::default();
    // Счётчики предметов имеют смысл только на LOD 0: на крупных LOD текст скрыт.
    let allow_labels = step == crate::rendering::terrain::LOD0_BLOCK_TILES;
    // Один проход по чанкам блока: объекты, культуры и предметы каждого чанка собираются вместе.
    let chunk_size = CHUNK_SIZE as i32;
    let chunks_per_block = (step / chunk_size).max(1);
    let start_x = (block.x * step).div_euclid(chunk_size);
    let start_y = (block.y * step).div_euclid(chunk_size);
    let cps = world.chunks_per_side as i32;
    let end_x = (start_x + chunks_per_block).min(cps);
    let end_y = (start_y + chunks_per_block).min(cps);
    for cy in start_y.max(0)..end_y {
        for cx in start_x.max(0)..end_x {
            let chunk = world.chunk(ChunkPos {
                x: cx as u32,
                y: cy as u32,
            });
            let tile_x0 = cx * chunk_size;
            let tile_y0 = cy * chunk_size;
            collect_chunk_objects(
                &mut decor,
                atlases,
                chunk,
                tile_x0,
                tile_y0,
                origin,
                offsets,
                sprite_assets,
            );
            collect_chunk_crops(
                &mut decor,
                atlases,
                chunk,
                tile_x0,
                tile_y0,
                origin,
            );
            collect_chunk_items(
                &mut decor,
                atlases,
                chunk,
                tile_x0,
                tile_y0,
                origin,
                offsets,
                allow_labels,
            );
        }
    }
    decor.spawn(
        parent,
        atlases,
        meshes,
        materials,
        sprite_assets,
        show_item_counts,
    )
}

/// Локальная (относительно origin блока) позиция тайла чанка: центр по X/Y
/// и высота рельефа из уже полученного чанка.
#[inline]
fn decor_tile_anchor(
    chunk: &crate::simulation::Chunk,
    tile_x0: i32,
    tile_y0: i32,
    idx: u8,
    origin: Vec3,
) -> Vec3 {
    let size = CHUNK_SIZE as i32;
    let local = idx as i32;
    let x = tile_x0 + local % size;
    let y = tile_y0 + local / size;
    Vec3::new(
        (x as f32 + 0.5) * WORLD_TILE_SIZE,
        (y as f32 + 0.5) * WORLD_TILE_SIZE,
        height_to_world(chunk.heights.get(idx as usize)),
    ) - origin
}

/// Собирает объекты одного чанка. Объекты и постройки — camera-facing
/// спрайты с UV, запечёнными в общий меш; костёр — крест; склад — декаль.
fn collect_chunk_objects(
    decor: &mut BlockDecor,
    atlases: &TextureAtlases,
    chunk: &crate::simulation::Chunk,
    tile_x0: i32,
    tile_y0: i32,
    origin: Vec3,
    offsets: DecorOffsets,
    sprite_assets: &WorldSpriteAssets,
) {
    for (&idx, obj) in &chunk.objects {
        let anchor = decor_tile_anchor(chunk, tile_x0, tile_y0, idx, origin);
        match obj.kind {
            ObjectKind::Building(BuildingKind::Campfire) => {
                let texture = atlases.campfire_cross();
                let uv = atlases.uv(texture);
                decor.push_cross(texture, uv, anchor, WORLD_TILE_SIZE, TILE_SIZE * 0.6);
            }
            ObjectKind::Building(BuildingKind::Storage) => {
                let texture = atlases.storage_flat();
                let uv = atlases.uv(texture);
                decor.push_decal(texture, uv, anchor, 1.0);
            }
            _ => {
                // Трясущееся дерево выведено из статического батча и рисуется отдельным динамическим спрайтом.
                let local = idx as i32;
                let size = CHUNK_SIZE as i32;
                let tile = TilePos {
                    x: tile_x0 + local % size,
                    y: tile_y0 + local / size,
                };
                if matches!(obj.kind, ObjectKind::Tree | ObjectKind::AppleTree)
                    && sprite_assets.is_tree_shaking(tile)
                {
                    continue;
                }
                let texture = atlases.object(obj);
                let uv = atlases.uv(texture);
                // Билборд сразу по осям камеры: без промежуточного Transform
                // и без вращения вершин. Глубина и порядок вершин те же.
                let size = object_sprite_size(atlases.source_size(texture));
                let center = anchor + offsets.camera_up * (size.y * 0.5) + offsets.object_drop;
                decor.sprites.push_axes(
                    uv,
                    center,
                    offsets.camera_right * (size.x * 0.5),
                    offsets.camera_up * (size.y * 0.5),
                );
            }
        }
    }
}

/// Небольшой z-сдвиг декаля над рельефом против z-fighting.
pub(crate) const DECAL_Z_OFFSET: f32 = 0.02;

/// Размер спрайта по размерам исходной текстуры: 64 px → 1.6 тайла,
/// 128 px → 3.2 тайла. Постройки используют то же правило, что и природные
/// объекты, — крупнее, чтобы детализация 128 px читалась на экране.
pub(crate) fn object_sprite_size(texture_size: UVec2) -> Vec2 {
    const SCALE: f32 = 1.6 * TILE_SIZE / 64.0;
    texture_size.as_vec2() * SCALE
}

/// Высота креста культуры, мировых единиц (как у костра — часть тайла).
const CROP_HEIGHT: f32 = TILE_SIZE * 0.55;

/// Собирает культуры одного чанка в общий батч cross.
fn collect_chunk_crops(
    decor: &mut BlockDecor,
    atlases: &TextureAtlases,
    chunk: &crate::simulation::Chunk,
    tile_x0: i32,
    tile_y0: i32,
    origin: Vec3,
) {
    let Some(extras) = chunk.extras() else {
        return;
    };
    for (&idx, crop) in &extras.crops {
        let anchor = decor_tile_anchor(chunk, tile_x0, tile_y0, idx, origin);
        let texture = atlases.crop(crop.kind, crop.stage);
        let uv = atlases.uv(texture);
        decor.push_crop_cross(texture, uv, anchor, WORLD_TILE_SIZE, CROP_HEIGHT);
    }
}

/// Собирает предметы на тайлах одного чанка (слой `Chunk.items`) в общий
/// батч; счётчики количеств добавляются квадами цифр в `labels`.
fn collect_chunk_items(
    decor: &mut BlockDecor,
    atlases: &TextureAtlases,
    chunk: &crate::simulation::Chunk,
    tile_x0: i32,
    tile_y0: i32,
    origin: Vec3,
    offsets: DecorOffsets,
    allow_labels: bool,
) {
    let Some(extras) = chunk.extras() else {
        return;
    };
    let item_half = TILE_SIZE * 0.6 * GROUND_ITEM_SCALE * 0.5;
    let item_half_x = offsets.camera_right * item_half;
    let item_half_y = offsets.camera_up * item_half;
    for (&idx, stack) in &extras.items {
        let anchor = decor_tile_anchor(chunk, tile_x0, tile_y0, idx, origin);
        let item_anchor = anchor + Vec3::Z;
        let texture = atlases.item(stack.kind);
        let uv = atlases.uv(texture);
        decor.items.push_axes(
            uv,
            item_anchor + offsets.item_offset,
            item_half_x,
            item_half_y,
        );
        if allow_labels && stack.count > 1 {
            let label_anchor = item_anchor + offsets.item_offset  +  Vec3::new(TILE_SIZE * 0.25, -TILE_SIZE * 0.25, 2.0);
            push_item_count_label(&mut decor.labels, label_anchor, stack.count, offsets);
        }
    }
}
