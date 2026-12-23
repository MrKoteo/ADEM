//! Сборка динамических атласов из загруженных исходников.

use super::*;
use super::atlas::{EntityFrames, uv_from_rect};
use super::registry::AtlasSources;

// ---------------------------------------------------------------------------
// Сборка атласов
// ---------------------------------------------------------------------------

/// Собирает атласы, когда все исходные PNG загружены. Работает один раз:
/// после вставки `TextureAtlases` система сразу выходит.
pub(crate) fn build_texture_atlases(
    mut commands: Commands,
    mut textures: ResMut<GameTextures>,
    mut images: ResMut<Assets<Image>>,
    server: Res<AssetServer>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    existing: Option<Res<TextureAtlases>>,
    mut fatal: Local<bool>,
) {
    if existing.is_some() || *fatal {
        return;
    }
    // Списки источников и их позиции собраны один раз при загрузке.
    let Some(sources) = textures.atlas_sources.as_ref() else {
        return;
    };
    // Собираем только когда готовы все категории сразу.
    if !atlas_sources_ready(sources, &images, &server) {
        return;
    }

    // 1. Атлас тайлов (32×32).
    let Some(tiles) = build_atlas(
        &images,
        &server,
        &sources.tiles,
        UVec2::splat(32),
        TILE_ATLAS_MIN_SIDE,
        true,
    ) else {
        return;
    };
    let Ok(tiles) = tiles else {
        error!("не удалось собрать атлас тайлов");
        *fatal = true;
        return;
    };

    // 2. Атлас мелочи: предметы + стадии культур (все 32×32).
    let Some(items) = build_atlas(
        &images,
        &server,
        &sources.items,
        UVec2::splat(32),
        ITEM_ATLAS_MIN_SIDE,
        false,
    ) else {
        return;
    };
    let Ok(items) = items else {
        error!("не удалось собрать атлас предметов");
        *fatal = true;
        return;
    };

    // 3. Общий атлас 128px-спрайтов: объекты, постройки, существа.
    let Some(sprites) = build_atlas(
        &images,
        &server,
        &sources.sprites,
        UVec2::splat(128),
        SPRITE_ATLAS_MIN_SIDE,
        false,
    ) else {
        return;
    };
    let Ok(sprites) = sprites else {
        error!("не удалось собрать атлас спрайтов");
        *fatal = true;
        return;
    };

    // 4. Отдельный атлас частиц (8×8).
    let Some(particles) = build_atlas(
        &images,
        &server,
        &sources.particles,
        UVec2::splat(8),
        PARTICLE_ATLAS_MIN_SIDE,
        false,
    ) else {
        return;
    };
    let Ok(particles) = particles else {
        error!("не удалось собрать атлас частиц");
        *fatal = true;
        return;
    };

    // 5. Фиксируем изображения и раскладки как ассеты.
    let tiles = store_atlas(tiles, &mut images, &mut layouts);
    let items = store_atlas(items, &mut images, &mut layouts);
    let sprites = store_atlas(sprites, &mut images, &mut layouts);
    let particles = store_atlas(particles, &mut images, &mut layouts);

    // 6. Строим отображения «вид → текстура». Индексы в атласе стабильны:
    // они выдаются в порядке добавления и не меняются при росте.
    // UV на каждый вид тайла (а не на уникальную ячейку атласа): разные
    // виды могут делить одну текстуру (река → мелководье), и индекс
    // `discriminant - 1` должен всегда попадать в свой элемент.
    let tile_uv = tiles
        .indices
        .iter()
        .map(|&index| uv_from_rect(tiles.atlas.rects[index as usize], tiles.atlas.size))
        .collect();
    let item = std::array::from_fn(|index| items.indices[sources.item_positions[index]]);
    let crop = std::array::from_fn(|index| items.indices[sources.crop_positions[index]]);
    let object = std::array::from_fn(|index| sprites.indices[sources.object_positions[index]]);
    let apple_tree_empty = sprites.indices[sources.apple_tree_empty_position];
    let cherry_bush_empty = sprites.indices[sources.cherry_bush_empty_position];
    let particle = std::array::from_fn(|index| particles.indices[sources.particle_positions[index]]);
    let entity: [EntityFrames; 3] = std::array::from_fn(|index| {
        let positions = &sources.entity_positions[index];
        EntityFrames {
            standing: sprites.indices[positions.standing],
            lying: sprites.indices[positions.lying],
            walk: positions
                .walk
                .iter()
                .map(|&position| sprites.indices[position])
                .collect(),
        }
    });
    let mut entity_unique = Vec::new();
    for frames in &entity {
        for index in [frames.standing, frames.lying]
            .into_iter()
            .chain(frames.walk.iter().copied())
        {
            let texture = AtlasTexture {
                kind: AtlasKind::Sprites,
                index,
            };
            if !entity_unique.contains(&texture) {
                entity_unique.push(texture);
            }
        }
    }

    commands.insert_resource(TextureAtlases {
        tiles: tiles.atlas,
        items: items.atlas,
        sprites: sprites.atlas,
        particles: particles.atlas,
        tile_uv,
        item,
        crop,
        object,
        particle,
        apple_tree_empty,
        cherry_bush_empty,
        entity,
        entity_unique,
    });
    // Исходники больше не нужны: атласы и UI-хэндлы хранят свои ссылки.
    textures.atlas_sources = None;
}

/// Все ли исходники либо загружены.
fn atlas_sources_ready(
    sources: &AtlasSources,
    images: &Assets<Image>,
    server: &AssetServer,
) -> bool {
    sources
        .tiles
        .iter()
        .chain(&sources.items)
        .chain(&sources.sprites)
        .chain(&sources.particles)
        .all(|handle| {
            images.get(handle).is_some() || matches!(server.load_state(handle.id()), LoadState::Failed(_))
        })
}

/// Результат сборки одного атласа вместе с отображением входных позиций.
struct BuiltAtlas {
    atlas: Atlas,
    /// Для каждой входной текстуры — её индекс в атласе (с учётом дублей).
    indices: Vec<u16>,
}

/// Временная структура: собранные изображение и раскладка ещё не в ассетах.
struct RawAtlas {
    image: Image,
    layout: TextureAtlasLayout,
    sources: Vec<Handle<Image>>,
    indices: Vec<u16>,
}

/// Кладёт собранный атлас в `Assets` и строит быстрый `Atlas`.
fn store_atlas(
    raw: RawAtlas,
    images: &mut Assets<Image>,
    layouts: &mut Assets<TextureAtlasLayout>,
) -> BuiltAtlas {
    let size = raw.layout.size;
    let rects = raw.layout.textures.clone();
    let image = images.add(raw.image);
    let layout = layouts.add(raw.layout);
    BuiltAtlas {
        atlas: Atlas {
            image,
            layout,
            rects,
            sources: raw.sources,
            size,
        },
        indices: raw.indices,
    }
}

/// Собирает атлас из исходников. `None` — не все PNG загрузились, `Err` —
/// атлас невозможно уложить в технический предел.
fn build_atlas(
    images: &Assets<Image>,
    server: &AssetServer,
    sources: &[Handle<Image>],
    placeholder_size: UVec2,
    min_side: u32,
    extend_tile_edges: bool,
) -> Option<Result<RawAtlas, ()>> {
    // Ждём загрузки: незагруженный ассет — не ошибка, попробуем в следующем
    // кадре. Окончательно упавший PNG заменяем прозрачным плейсхолдером,
    // чтобы опечатка в пути не блокировала весь мир.
    // Дедупликация идёт до расчёта площади: иначе повторяющиеся текстуры
    // завышали бы размер атласа.
    let mut seen: HashMap<AssetId<Image>, u16> = HashMap::with_capacity(sources.len());
    let mut slots = Vec::with_capacity(sources.len());
    let mut unique_sources = Vec::with_capacity(sources.len());
    let mut indices = Vec::with_capacity(sources.len());
    for handle in sources {
        if let Some(&index) = seen.get(&handle.id()) {
            indices.push(index);
            continue;
        }
        let slot = if let Some(image) = images.get(handle) {
            if image.texture_descriptor.format == ATLAS_FORMAT {
                SourceSlot::Loaded(image)
            } else {
                warn!(
                    "текстура {:?} имеет формат {:?}, ожидается RGBA8; используется плейсхолдер",
                    handle.id(),
                    image.texture_descriptor.format
                );
                SourceSlot::Placeholder
            }
        } else if let LoadState::Failed(error) = server.load_state(handle.id()) {
            warn!(
                "не удалось загрузить текстуру {:?} ({:?}): {error}",
                handle.id(),
                server.get_path(handle.id())
            );
            SourceSlot::Placeholder
        } else {
            return None;
        };
        let Ok(index) = u16::try_from(unique_sources.len()) else {
            warn!("в атласе больше 65535 уникальных текстур");
            return Some(Err(()));
        };
        seen.insert(handle.id(), index);
        unique_sources.push(handle.clone());
        slots.push(slot);
        indices.push(index);
    }

    let placeholder = placeholder_image(placeholder_size);
    let mut size = minimal_side(&slots, &placeholder, ATLAS_PADDING, min_side);
    loop {
        if size.x > MAX_ATLAS_SIDE || size.y > MAX_ATLAS_SIDE {
            return Some(Err(()));
        }
        let mut image = Image::new_fill(
            Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0, 0, 0, 0],
            ATLAS_FORMAT,
            RenderAssetUsages::default(),
        );
        image.sampler = ImageSampler::nearest();
        let mut layout = TextureAtlasLayout::new_empty(size);
        let mut builder = DynamicTextureAtlasBuilder::new(size, ATLAS_PADDING);
        let mut grew = false;

        for (expected_index, slot) in slots.iter().enumerate() {
            let source = slot.image(&placeholder);
            match builder.add_texture(&mut layout, source, &mut image) {
                Ok(index) => {
                    debug_assert_eq!(index, expected_index);
                }
                Err(DynamicTextureAtlasBuilderError::FailedToAllocateSpace) => {
                    grew = true;
                    break;
                }
                Err(error) => {
                    warn!("ошибка упаковки атласа: {error}");
                    return Some(Err(()));
                }
            }
        }
        if grew {
            size *= 2;
            continue;
        }

        // У тайлов расширяем края на 1 px в отступы: nearest-фильтрация
        // на границе ячейки иначе может взять прозрачный пиксель и дать шов.
        if extend_tile_edges {
            extend_edges(&mut image, &layout.textures, ATLAS_PADDING);
        }
        image.asset_usage = RenderAssetUsages::RENDER_WORLD;

        return Some(Ok(RawAtlas {
            image,
            layout,
            sources: unique_sources,
            indices,
        }));
    }
}

/// Начальный размер атласа: ближайшая степень двойки, вмещающая все
/// источники с отступами; не меньше `min_side`.
fn minimal_side(
    slots: &[SourceSlot<'_>],
    placeholder: &Image,
    padding: u32,
    min_side: u32,
) -> UVec2 {
    let mut area = 0_u64;
    let mut max_side = 1_u32;
    for slot in slots {
        let image = slot.image(placeholder);
        let width = image.width() + padding;
        let height = image.height() + padding;
        area += width as u64 * height as u64;
        max_side = max_side.max(width).max(height);
    }
    let square = (area as f64).sqrt().ceil() as u32;
    let side = max_side.max(square).next_power_of_two().max(min_side);
    UVec2::splat(side.min(MAX_ATLAS_SIDE))
}

/// Источник для оценки размера и упаковки.
enum SourceSlot<'a> {
    Loaded(&'a Image),
    Placeholder,
}

impl<'a> SourceSlot<'a> {
    fn image<'b>(&'b self, placeholder: &'b Image) -> &'b Image {
        match self {
            SourceSlot::Loaded(image) => image,
            SourceSlot::Placeholder => placeholder,
        }
    }
}

/// Прозрачная текстура-заглушка нужного размера.
fn placeholder_image(size: UVec2) -> Image {
    Image::new_fill(
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, 0],
        ATLAS_FORMAT,
        RenderAssetUsages::default(),
    )
}

/// Расширяет края каждой ячейки на 1 пиксель в отступы атласа. Без этого
/// nearest-фильтрация на границе тайла может взять прозрачный пиксель
/// (шов между тайлами). Безопасно при `padding >= 2`.
pub(super) fn extend_edges(image: &mut Image, rects: &[URect], padding: u32) {
    let radius = (padding / 2) as usize;
    if radius == 0 {
        return;
    }
    let width = image.width() as usize;
    let height = image.height() as usize;
    let stride = width * 4;
    let Some(data) = image.data.as_deref_mut() else {
        return;
    };
    if data.len() < stride * height {
        return;
    }
    // Работаем по границам ячеек: копия всего атласа не нужна, а пиксели
    // соседних ячеек не затрагиваются, пока ячейка не начнёт расширяться.
    for rect in rects {
        let x0 = rect.min.x as usize;
        let y0 = rect.min.y as usize;
        let x1 = (rect.max.x as usize).min(width);
        let y1 = (rect.max.y as usize).min(height);
        if x0 >= x1 || y0 >= y1 || x0 >= width {
            continue;
        }
        let left = x0.saturating_sub(radius);
        let right = (x1 + radius).min(width);
        for y in y0..y1 {
            let row = y * stride;
            let first = row + x0 * 4;
            let last = row + (x1 - 1) * 4;
            for x in left..x0 {
                data.copy_within(first..first + 4, row + x * 4);
            }
            for x in x1..right {
                data.copy_within(last..last + 4, row + x * 4);
            }
        }
        // Углы заполняем уже расширенными строками, чтобы они получили
        // цвет углового пикселя, а не прозрачный фон.
        let row_bytes = (right - left) * 4;
        let top_src = y0 * stride + left * 4;
        let bottom_src = (y1 - 1) * stride + left * 4;
        for y in y0.saturating_sub(radius)..y0 {
            let dst = y * stride + left * 4;
            data.copy_within(top_src..top_src + row_bytes, dst);
        }
        for y in y1..(y1 + radius).min(height) {
            let dst = y * stride + left * 4;
            data.copy_within(bottom_src..bottom_src + row_bytes, dst);
        }
    }
}
