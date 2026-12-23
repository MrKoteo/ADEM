//! Готовые атласы `TextureAtlases` и доступ «вид → текстура».

use super::*;

/// Kind of atlas.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum AtlasKind {
    Items,
    Sprites,
    Particles,
}

impl AtlasKind {
    pub(crate) const COUNT: usize = 3;
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Items => 0,
            Self::Sprites => 1,
            Self::Particles => 2,
        }
    }
}

/// Ссылка на текстуру внутри атласа.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct AtlasTexture {
    pub(crate) kind: AtlasKind,
    pub(crate) index: u16,
}

/// Готовый атлас: изображение, раскладка и денормализованные данные для
/// быстрого доступа к UV/размерам без похода в `Assets`.
pub(crate) struct Atlas {
    pub(crate) image: Handle<Image>,
    pub(crate) layout: Handle<TextureAtlasLayout>,
    pub(super) rects: Vec<URect>,
    /// Исходные хэндлы по индексу атласа (для контуров и alpha-bounds).
    pub(super) sources: Vec<Handle<Image>>,
    pub(super) size: UVec2,
}

impl Atlas {
    /// UV-прямоугольник `[u0, v0, u1, v1]`, где v0 — верх.
    fn uv(&self, index: usize) -> [f32; 4] {
        uv_from_rect(self.rects[index], self.size)
    }
}

/// UV-прямоугольник тайла внутри атласа. Чистая функция — проверяется тестом.
pub(crate) fn uv_from_rect(rect: URect, atlas_size: UVec2) -> [f32; 4] {
    [
        rect.min.x as f32 / atlas_size.x as f32,
        rect.min.y as f32 / atlas_size.y as f32,
        rect.max.x as f32 / atlas_size.x as f32,
        rect.max.y as f32 / atlas_size.y as f32,
    ]
}

/// Индексы текстур одного вида существ в атласе спрайтов.
pub(super) struct EntityFrames {
    pub(super) standing: u16,
    pub(super) lying: u16,
    pub(super) walk: Vec<u16>,
}

/// Все готовые атласы и отображение «вид → текстура». Собирается один раз
/// после загрузки исходников; далее только читается.
#[derive(Resource)]
pub(crate) struct TextureAtlases {
    pub(crate) tiles: Atlas,
    pub(crate) items: Atlas,
    pub(crate) sprites: Atlas,
    pub(crate) particles: Atlas,
    /// UV тайлов по индексу атласа (`TileType as usize - 1`).
    pub(super) tile_uv: Vec<[f32; 4]>,
    pub(super) item: [u16; ITEM_KIND_COUNT],
    pub(super) crop: [u16; CROP_TEXTURE_COUNT],
    pub(super) object: [u16; OBJECT_KIND_SLOTS],
    pub(super) particle: [u16; PARTICLE_KIND_COUNT],
    pub(super) apple_tree_empty: u16,
    pub(super) cherry_bush_empty: u16,
    pub(super) entity: [EntityFrames; 3],
    /// Уникальные текстуры существ для alpha-скана.
    pub(super) entity_unique: Vec<AtlasTexture>,
}

impl TextureAtlases {
    /// Атлас по виду.
    pub(crate) fn atlas(&self, kind: AtlasKind) -> &Atlas {
        match kind {
            AtlasKind::Items => &self.items,
            AtlasKind::Sprites => &self.sprites,
            AtlasKind::Particles => &self.particles,
        }
    }

    /// Изображение атласа для материала/спрайта.
    pub(crate) fn image(&self, texture: AtlasTexture) -> &Handle<Image> {
        &self.atlas(texture.kind).image
    }

    /// Раскладка атласа (для 2D `Sprite::texture_atlas`).
    pub(crate) fn layout(&self, texture: AtlasTexture) -> &Handle<TextureAtlasLayout> {
        &self.atlas(texture.kind).layout
    }

    /// UV-прямоугольник ячейки `[u0, v0, u1, v1]`, где v0 — верх. Нужен
    /// для запекания UV в меш спрайта.
    pub(crate) fn uv(&self, texture: AtlasTexture) -> [f32; 4] {
        self.atlas(texture.kind).uv(texture.index as usize)
    }

    /// Исходная (полная) текстура кадра — для контуров и alpha-bounds.
    pub(crate) fn source(&self, texture: AtlasTexture) -> &Handle<Image> {
        &self.atlas(texture.kind).sources[texture.index as usize]
    }

    /// Размер исходной текстуры в пикселях (равен размеру ячейки атласа).
    pub(crate) fn source_size(&self, texture: AtlasTexture) -> UVec2 {
        let rect = self.atlas(texture.kind).rects[texture.index as usize];
        rect.max - rect.min
    }

    /// UV тайлов по индексу атласа для сборки terrain-мешей.
    pub(crate) fn tile_uv(&self) -> &[[f32; 4]] {
        &self.tile_uv
    }

    /// Текстура объекта; пустые яблоня и вишнёвый куст имеют отдельные кадры.
    pub(crate) fn object(&self, object: &WorldObject) -> AtlasTexture {
        match object.kind {
            ObjectKind::AppleTree if object.charge == 0 => AtlasTexture {
                kind: AtlasKind::Sprites,
                index: self.apple_tree_empty,
            },
            ObjectKind::CherryBush if object.charge == 0 => AtlasTexture {
                kind: AtlasKind::Sprites,
                index: self.cherry_bush_empty,
            },
            kind => self.object_kind(kind),
        }
    }

    /// Текстура вида объекта (яблоня и вишнёвый куст — плодоносящие).
    pub(crate) fn object_kind(&self, kind: ObjectKind) -> AtlasTexture {
        AtlasTexture {
            kind: AtlasKind::Sprites,
            index: self.object[kind.discriminant() as usize],
        }
    }

    /// Крест костра.
    pub(crate) fn campfire_cross(&self) -> AtlasTexture {
        self.object_kind(ObjectKind::Building(BuildingKind::Campfire))
    }

    /// Плоская декаль склада.
    pub(crate) fn storage_flat(&self) -> AtlasTexture {
        self.object_kind(ObjectKind::Building(BuildingKind::Storage))
    }

    /// Стадия культуры по плотной раскладке `crop_stage_slot`.
    pub(crate) fn crop(&self, kind: CropKind, stage: u8) -> AtlasTexture {
        let index = self.crop[crop_stage_slot(kind, stage)];
        AtlasTexture {
            kind: AtlasKind::Items,
            index,
        }
    }

    /// Текстура предмета.
    pub(crate) fn item(&self, kind: ItemKind) -> AtlasTexture {
        AtlasTexture {
            kind: AtlasKind::Items,
            index: self.item[kind as usize],
        }
    }

    /// Текстура частицы из отдельного 8×8 атласа.
    pub(crate) fn particle(&self, kind: ParticleKind) -> AtlasTexture {
        AtlasTexture {
            kind: AtlasKind::Particles,
            index: self.particle[kind as usize],
        }
    }

    /// Текстура существа по виду, состоянию и кадру анимации.
    pub(crate) fn entity(&self, entity: &SimEntity) -> AtlasTexture {
        let frames = &self.entity[entity.kind as usize];
        let index = match entity.state {
            EntityState::Standing => frames.standing,
            EntityState::Lying => frames.lying,
            EntityState::Walking => {
                let frame = entity.walk_frame() as usize;
                frames.walk[frame.min(frames.walk.len() - 1)]
            }
        };
        AtlasTexture {
            kind: AtlasKind::Sprites,
            index,
        }
    }

    /// Уникальные текстуры существ: alpha-скан и контуры должны покрыть
    /// каждый кадр ровно один раз.
    pub(crate) fn entity_textures(&self) -> &[AtlasTexture] {
        &self.entity_unique
    }
}
