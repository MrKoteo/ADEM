//! Общие ассеты спрайтов: меши, материалы и текстуры контуров.

use super::*;

/// Общий quad и материалы для world-space спрайтов с depth test.
#[derive(Resource, Default)]
pub(crate) struct WorldSpriteAssets {
    /// Единичный квад для контуров (у контура своя текстура-канвас).
    quad: Option<Handle<Mesh>>,
    /// Меши спрайтов с запечёнными UV ячейки атласа. Разные меши с одним
    /// материалом Bevy может рисовать одним batch set (multi-draw).
    meshes: HashMap<AtlasTexture, Handle<Mesh>>,
    /// Общие материалы на атлас: UV уже в мешах, поэтому материал не
    /// зависит от конкретной текстуры. Второй индекс — красная подсветка урона.
    materials: [[Option<Handle<StandardMaterial>>; 2]; AtlasKind::COUNT],
    /// Кэш контуров выделения: материал + пад-факторы квада по исходной
    /// текстуре (одна запись вместо двух согласованных кэшей).
    pub(crate) outlines: HashMap<AtlasTexture, OutlineAsset>,
    /// Кэш материалов голограммы: (атлас, зелёная/красная сторона).
    pub(crate) hologram_materials: [[Option<Handle<StandardMaterial>>; 2]; AtlasKind::COUNT],
    /// Материал пиксельных цифр для счётчиков предметов на земле.
    item_count_material: Option<Handle<StandardMaterial>>,
    /// Смещения декора в плоскости земли для последнего поворота камеры.
    /// Поворот обычно фиксирован, поэтому кэш хранит ровно одну запись.
    ground_offsets: Option<(Quat, DecorOffsets)>,
    /// Заполняется из `World::tree_chops` на кадре, поэтому пересборка
    /// декора не трогает симуляцию.
    tree_shake: HashMap<TilePos, Vec3>,
    /// Смещения прошлого вызова: сравнение с новыми даёт только реально
    /// изменившиеся тайлы. Карта переиспользуется через `swap`.
    tree_shake_prev: HashMap<TilePos, Vec3>,
    /// Тайлы, где смещение тряски изменилось в текущем кадре, — рендер
    /// пересобирает их декор. Вектор переиспользуется между кадрами.
    tree_shake_dirty: Vec<TilePos>,
}

/// Предвычисленные при данном повороте камеры величины декора.
#[derive(Clone, Copy)]
pub(crate) struct DecorOffsets {
    /// Верх камеры в мире (направление «вверх по экрану»).
    pub(crate) camera_up: Vec3,
    /// Право камеры в мире (ось X билборда).
    pub(crate) camera_right: Vec3,
    /// Сдвиг объекта вниз по экрану в плоскости земли.
    pub(crate) object_drop: Vec3,
    /// Полное смещение предмета на земле: высота + экранный сдвиг.
    pub(crate) item_offset: Vec3,
}

impl WorldSpriteAssets {
    /// Смещения декора для поворота камеры (кэш последнего значения).
    pub(crate) fn decor_offsets(&mut self, camera_rotation: Quat) -> DecorOffsets {
        if let Some((rotation, offsets)) = self.ground_offsets
            && rotation == camera_rotation
        {
            return offsets;
        }
        let camera_up = camera_rotation * Vec3::Y;
        let offsets = DecorOffsets {
            camera_up,
            camera_right: camera_rotation * Vec3::X,
            object_drop: ground_screen_vertical_offset(
                camera_rotation,
                -OBJECT_SPRITE_SCREEN_DROP_PX,
            ),
            item_offset: camera_up * (TILE_SIZE * 0.3) + ground_screen_vertical_offset(camera_rotation, GROUND_ITEM_SCREEN_OFFSET),
        };
        self.ground_offsets = Some((camera_rotation, offsets));
        offsets
    }

    /// Текущее смещение тряски дерева на тайле (ноль — не трясётся).
    pub(crate) fn tree_shake(&self, pos: TilePos) -> Vec3 {
        self.tree_shake.get(&pos).copied().unwrap_or(Vec3::ZERO)
    }

    /// Активна ли сейчас тряска дерева на тайле (даже если синусоида
    /// проходит через ноль). Такое дерево исключается из статического батча.
    pub(crate) fn is_tree_shaking(&self, pos: TilePos) -> bool {
        self.tree_shake.contains_key(&pos)
    }

    /// Активные в данный момент тайлы тряски (для динамических спрайтов).
    pub(crate) fn shaking_tiles(&self) -> impl Iterator<Item = TilePos> + '_ {
        self.tree_shake.keys().copied()
    }

    /// Пересчитывает тряску деревьев по прогрессу рубки (`World::tree_chops`).
    /// В `tree_shake_dirty` попадают только тайлы, у которых тряска
    /// началась или закончилась: статический батч блока пересобирается
    /// один раз на старте и один раз на финише, промежуточные смещения
    /// применяет отдельный динамический спрайт.
    /// `false` — состав трясущихся деревьев не изменился.
    /// Смещение — затухающая синусоида по экранной горизонтали, два
    /// колебания за `TREE_SHAKE_TICKS`.
    pub(crate) fn update_tree_shakes(
        &mut self,
        world: &World,
        tick: u64,
        camera_rotation: Quat,
    ) -> bool {
        self.tree_shake_dirty.clear();
        if self.tree_shake.is_empty() && world.tree_chops.is_empty() {
            return false;
        }
        // `tree_shake` становится картой прошлого кадра, а аллокация
        // прошлого кадра — новой картой: обе переиспользуются.
        std::mem::swap(&mut self.tree_shake, &mut self.tree_shake_prev);
        self.tree_shake.clear();
        let right = camera_rotation * Vec3::X;
        for (&packed, chop) in &world.tree_chops {
            let pos = packed.unpack();
            let age = tick.saturating_sub(chop.last_tick);
            if age >= TREE_SHAKE_TICKS {
                continue;
            }
            let t = age as f32 / TREE_SHAKE_TICKS as f32;
            let wobble = (t * std::f32::consts::TAU * 2.0).sin() * (1.0 - t);
            let offset = right * (TREE_SHAKE_PX * wobble);
            // Пересборка статического батча нужна только при появлении
            // или исчезновении тряски; промежуточные тики двигают
            // отдельный динамический спрайт.
            if !self.tree_shake_prev.contains_key(&pos) {
                self.tree_shake_dirty.push(pos);
            }
            self.tree_shake.insert(pos, offset);
        }
        // Тайлы, переставшие трястись, нужно вернуть в статический батч.
        for pos in self.tree_shake_prev.keys() {
            if !self.tree_shake.contains_key(pos) {
                self.tree_shake_dirty.push(*pos);
            }
        }
        !self.tree_shake_dirty.is_empty()
    }

    /// Тайлы, у которых тряска изменилась в этом кадре.
    pub(crate) fn shaken_tiles(&self) -> &[TilePos] {
        &self.tree_shake_dirty
    }

    /// Создаёт (один раз) атлас и материал пиксельных цифр счётчиков.
    pub(crate) fn ensure_item_count_material(
        &mut self,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        if self.item_count_material.is_some() {
            return;
        }
        let atlas = images.add(super::decor::item_count_atlas_image());
        self.item_count_material = Some(materials.add(StandardMaterial {
            base_color_texture: Some(atlas),
            alpha_mode: AlphaMode::Mask(0.5),
            unlit: true,
            cull_mode: None,
            ..default()
        }));
    }
    /// Материал счётчиков предметов, если он уже создан.
    pub(crate) fn item_count_material(&self) -> Option<Handle<StandardMaterial>> {
        self.item_count_material.clone()
    }
}

/// Контур выделения для одной текстуры: материал белого дилатированного
/// силуэта и пад-факторы квада — во сколько раз канвас контура шире/выше
/// исходной текстуры. Внутренняя область канваса при таком масштабе ложится
/// на спрайт один в один, кольцо выходит ровно на радиус дилатации.
#[derive(Clone)]
pub(crate) struct OutlineAsset {
    pub(crate) material: Handle<StandardMaterial>,
    pub(crate) pad: Vec2,
}

/// Длительность и амплитуда тряски дерева после удара топором, в тиках
/// и мировых единицах. Смещение — по экранной горизонтали (камера
/// зафиксирована, поворот — фиксированный изометрический ракурс).
pub(super) const TREE_SHAKE_TICKS: u64 = 8;
pub(super) const TREE_SHAKE_PX: f32 = 2.5;

/// Наземные предметы рисуются заметно меньше существ и ниже относительно
/// проекции тайла, ближе к его экранному центру.
pub(super) const GROUND_ITEM_SCALE: f32 = 0.75;
pub(super) const GROUND_ITEM_SCREEN_OFFSET: f32 = -TILE_SIZE * 0.25;

/// На сколько мировых пикселей сдвигать плоские спрайты объектов и
/// построек вниз **по экрану**. Сдвиг выполняется в плоскости земли
/// (см. `ground_screen_vertical_offset`), поэтому высота спрайта не
/// меняется и он не врастает в рельеф.
pub(crate) const OBJECT_SPRITE_SCREEN_DROP_PX: f32 = 8.0;

pub(crate) fn ground_screen_vertical_offset(camera_rotation: Quat, pixels: f32) -> Vec3 {
    let camera_up = camera_rotation * Vec3::Y;
    let ground_up = camera_up.truncate();
    let projected_length = ground_up.length_squared();
    if projected_length <= f32::EPSILON {
        return Vec3::ZERO;
    }
    Vec3::new(ground_up.x, ground_up.y, 0.0) * (pixels / projected_length)
}

pub(crate) fn world_sprite_quad(
    meshes: &mut Assets<Mesh>,
    sprite_assets: &mut WorldSpriteAssets,
) -> Handle<Mesh> {
    sprite_assets
        .quad
        .get_or_insert_with(|| meshes.add(unit_quad_mesh()))
        .clone()
}

/// Единичный квад в том же формате вершин, что и батчи декора: только
/// POSITION + UV_0. `Rectangle` добавляет ещё и нормали, из-за чего меши
/// попадают в другой вариант пайплайна и слэб аллокатора.
pub(super) fn unit_quad_mesh() -> Mesh {
    let mut batch = QuadBatch::default();
    batch.push([0.0, 0.0, 1.0, 1.0], &Transform::IDENTITY);
    batch.into_mesh().expect("квад всегда непустой")
}

/// Меш спрайта с UV, запечёнными в ячейку атласа. Один материал на атлас
/// (см. `world_sprite_material`) тогда подходит всем его текстурам, а
/// разные меши Bevy может собрать в один multi-draw batch set.
pub(crate) fn sprite_mesh(
    atlases: &TextureAtlases,
    texture: AtlasTexture,
    meshes: &mut Assets<Mesh>,
    sprite_assets: &mut WorldSpriteAssets,
) -> Handle<Mesh> {
    sprite_assets
        .meshes
        .entry(texture)
        .or_insert_with(|| {
            let [u0, v0, u1, v1] = atlases.uv(texture);
            let mut batch = QuadBatch::default();
            batch.push([u0, v0, u1, v1], &Transform::IDENTITY);
            meshes.add(batch.into_mesh().expect("квад всегда непустой"))
        })
        .clone()
}

/// Материал контура выделения для текстуры: белый силуэт, дилатированный
/// на радиус, соответствующий `OUTLINE_THICKNESS_PX` при данном размере
/// спрайта. `None` — текстура ещё не загружена (контур появится на кадре
/// после загрузки; система вызывается на каждый кадр выделения).
pub(super) fn world_outline_asset(
    images: &mut Assets<Image>,
    atlases: &TextureAtlases,
    texture: AtlasTexture,
    sprite_size: Vec2,
    sprite_assets: &mut WorldSpriteAssets,
    materials: &mut Assets<StandardMaterial>,
) -> Option<OutlineAsset> {
    if let Some(asset) = sprite_assets.outlines.get(&texture) {
        return Some(asset.clone());
    }
    // Размеры и канвас извлекаются до вставки новой текстуры: мутация
    // `Assets<Image>` несовместима с живым заёмом источника.
    let (width, height, radius_x, radius_y, image) = {
        let source = images.get(atlases.source(texture))?;
        let radius_x = outline_radius_texels(source.width(), sprite_size.x);
        let radius_y = outline_radius_texels(source.height(), sprite_size.y);
        let image = build_outline_image(source, radius_x, radius_y)?;
        (source.width(), source.height(), radius_x, radius_y, image)
    };
    let asset = OutlineAsset {
        material: materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(images.add(image)),
            alpha_mode: AlphaMode::Mask(0.5),
            cull_mode: None,
            unlit: true,
            ..default()
        }),
        pad: Vec2::new(
            (width + 2 * radius_x) as f32 / width as f32,
            (height + 2 * radius_y) as f32 / height as f32,
        ),
    };
    sprite_assets.outlines.insert(texture, asset.clone());
    Some(asset)
}

/// Радиус дилатации в текселях, дающий `OUTLINE_THICKNESS_PX` мировых
/// пикселей. Плотность пикселей у текстур разная (человек — 256 текселей
/// на 16 мировых, волк — 128 на 32), радиус её компенсирует.
pub(crate) fn outline_radius_texels(texture_px: u32, sprite_world_px: f32) -> u32 {
    (OUTLINE_THICKNESS_PX * texture_px as f32 / sprite_world_px)
        .round()
        .max(1.0) as u32
}

/// Белый силуэт рисунка, дилатированный на заданный радиус: канвас на
/// 2·radius шире и выше исходника, непрозрачные пиксели — белые. Контур
/// рисуется этим канвасом с трансформом спрайта (масштаб — на канвасные
/// доли, см. `OutlineAsset::pad`), поэтому кольцо везде одной толщины
/// и не зависит от того, где в текстуре лежит рисунок. `None` — формат
/// не RGBA8 или рисунка нет (строить контур не из чего).
pub(crate) fn build_outline_image(source: &Image, radius_x: u32, radius_y: u32) -> Option<Image> {
    if source.texture_descriptor.format != TextureFormat::Rgba8UnormSrgb {
        return None;
    }
    let width = source.width() as usize;
    let height = source.height() as usize;
    if width == 0 || height == 0 {
        return None;
    }
    // Канвас строится по основному уровню; хвост мипов в `data` не трогаем.
    let pixels = source.data.as_deref()?;
    let level_len = width.checked_mul(height)?.checked_mul(4)?;
    let pixels = pixels.get(..level_len)?;
    let rx = radius_x as usize;
    let ry = radius_y as usize;
    let canvas_width = width.checked_add(rx.checked_mul(2)?)?;
    let canvas_height = height.checked_add(ry.checked_mul(2)?)?;

    // Горизонтальное расширение сразу на ширину канваса (с полями под
    // радиус): одна временная маска вместо трёх, результат не обрезается
    // по границе исходной текстуры.
    let mut horizontal = vec![0_u8; canvas_width.checked_mul(height)?];
    let mut any_opaque = false;
    for (y, source_row) in pixels.chunks_exact(width * 4).enumerate() {
        let row = source_row.as_chunks::<4>().0;
        let dst = &mut horizontal[y * canvas_width..(y + 1) * canvas_width];
        let mut count = 0_usize;
        for (x, output) in dst.iter_mut().enumerate() {
            if x < width && row[x][3] >= 128 {
                count += 1;
                any_opaque = true;
            }
            if x > 2 * rx {
                let removed = x - 2 * rx - 1;
                if removed < width && row[removed][3] >= 128 {
                    count -= 1;
                }
            }
            *output = u8::from(count != 0);
        }
    }
    if !any_opaque {
        return None;
    }

    // Вертикальное расширение сразу в итоговое RGBA-изображение.
    let data_len = canvas_width
        .checked_mul(canvas_height)?
        .checked_mul(4)?;
    let mut data = vec![0_u8; data_len];
    let mut counts = vec![0_u32; canvas_width];
    for y in 0..canvas_height {
        if y < height {
            let added = &horizontal[y * canvas_width..(y + 1) * canvas_width];
            for (count, &value) in counts.iter_mut().zip(added) {
                *count += u32::from(value);
            }
        }
        if y > 2 * ry {
            let removed_y = y - 2 * ry - 1;
            if removed_y < height {
                let removed = &horizontal
                    [removed_y * canvas_width..(removed_y + 1) * canvas_width];
                for (count, &value) in counts.iter_mut().zip(removed) {
                    *count -= u32::from(value);
                }
            }
        }
        let row_start = y * canvas_width * 4;
        let dst = &mut data[row_start..row_start + canvas_width * 4];
        for (pixel, &count) in dst.as_chunks_mut::<4>().0.iter_mut().zip(&counts) {
            if count != 0 {
                *pixel = [255; 4];
            }
        }
    }
    let mut outline = Image::new(
        Extent3d {
            width: canvas_width.try_into().ok()?,
            height: canvas_height.try_into().ok()?,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        // Канвас нужен только GPU: `default()` держал бы копию пикселей
        // в основной мир-памяти до конца жизни ассета.
        RenderAssetUsages::RENDER_WORLD,
    );
    // Рисунок пиксель-арта: жёсткие края кольца без размытия.
    outline.sampler = ImageSampler::nearest();
    Some(outline)
}

/// Дилатация бинарной маски прямоугольником (2·radius+1)², сепарабельно:
/// горизонтальный и вертикальный проходы со скользящим окном пересчёта
/// счётчика — O(W·H) независимо от радиуса. Углы кольца прямые; для
/// контура в несколько мировых пикселей это неотличимо от круга.
/// Оставлена для тестов и как эталон прямоугольной дилатации.
#[cfg(test)]
pub(crate) fn dilate_mask(mask: &[bool], width: u32, height: u32, radius_x: u32, radius_y: u32) -> Vec<bool> {
    let width = width as usize;
    let height = height as usize;
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let rx = radius_x as usize;
    let ry = radius_y as usize;

    // Горизонтальный проход: окно [x - rx, x + rx] по строке, счётчик
    // непрозрачных пикселей в нём обновляется инкрементально.
    let mut horizontal = vec![false; mask.len()];
    for y in 0..height {
        let row = y * width;
        let mut count = mask[row..row + rx.min(width - 1) + 1]
            .iter()
            .filter(|pixel| **pixel)
            .count();
        for x in 0..width {
            horizontal[row + x] = count > 0;
            if x >= rx && mask[row + x - rx] {
                count -= 1;
            }
            let added = x + rx + 1;
            if added < width && mask[row + added] {
                count += 1;
            }
        }
    }

    // Вертикальный проход: счётчики по столбцам, обход построчный.
    // Идём по памяти последовательно (старый обход по столбцам прыгал
    // через `width` байт и не векторизовался), семантика та же.
    let mut dilated = vec![false; mask.len()];
    let mut counts = vec![0_u32; width];
    for row in 0..=ry.min(height - 1) {
        let row = &horizontal[row * width..][..width];
        for (count, &opaque) in counts.iter_mut().zip(row) {
            *count += opaque as u32;
        }
    }
    for y in 0..height {
        let row = y * width;
        for (pixel, &count) in dilated[row..][..width].iter_mut().zip(&counts) {
            *pixel = count > 0;
        }
        if y >= ry {
            let row = &horizontal[(y - ry) * width..][..width];
            for (count, &opaque) in counts.iter_mut().zip(row) {
                *count -= opaque as u32;
            }
        }
        let added = y + ry + 1;
        if added < height {
            let row = &horizontal[added * width..][..width];
            for (count, &opaque) in counts.iter_mut().zip(row) {
                *count += opaque as u32;
            }
        }
    }
    dilated
}

/// Общий материал атласа: UV запечены в меши, поэтому от конкретной
/// текстуры зависит только вид атласа.
pub(super) fn atlas_material(
    atlases: &TextureAtlases,
    kind: AtlasKind,
    hurt_tint: bool,
    sprite_assets: &mut WorldSpriteAssets,
    materials: &mut Assets<StandardMaterial>,
) -> Handle<StandardMaterial> {
    let slot = &mut sprite_assets.materials[kind.index()][usize::from(hurt_tint)];
    slot.get_or_insert_with(|| {
        materials.add(StandardMaterial {
            base_color: if hurt_tint { HURT_TINT } else { Color::WHITE },
            base_color_texture: Some(atlases.atlas(kind).image.clone()),
            alpha_mode: AlphaMode::Mask(0.5),
            cull_mode: None,
            unlit: true,
            ..default()
        })
    })
    .clone()
}

pub(super) fn world_sprite_material(
    atlases: &TextureAtlases,
    texture: AtlasTexture,
    hurt_tint: bool,
    sprite_assets: &mut WorldSpriteAssets,
    materials: &mut Assets<StandardMaterial>,
) -> Handle<StandardMaterial> {
    // UV запечены в меш, поэтому материал общий на весь атлас: меньше
    // бинд-групп и больше возможностей для batching.
    atlas_material(atlases, texture.kind, hurt_tint, sprite_assets, materials)
}
