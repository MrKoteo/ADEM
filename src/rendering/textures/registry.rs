//! Реестр исходных текстур `GameTextures` и их загрузка.

use super::*;
use super::paths::{EntitySlot, TextureKey, UiTexture, texture_path};

/// Позиции кадров одного вида существ во входном списке атласа.
pub(super) struct EntityFramePositions {
    pub(super) standing: usize,
    pub(super) lying: usize,
    pub(super) walk: Vec<usize>,
}

/// Готовые списки источников и их позиции: собираются один раз при загрузке,
/// чтобы система атласов не перестраивала `Vec` каждый кадр.
pub(super) struct AtlasSources {
    pub(super) tiles: Vec<Handle<Image>>,
    pub(super) items: Vec<Handle<Image>>,
    pub(super) sprites: Vec<Handle<Image>>,
    pub(super) particles: Vec<Handle<Image>>,
    pub(super) item_positions: [usize; ITEM_KIND_COUNT],
    pub(super) crop_positions: [usize; CROP_TEXTURE_COUNT],
    pub(super) object_positions: [usize; OBJECT_KIND_SLOTS],
    pub(super) apple_tree_empty_position: usize,
    pub(super) cherry_bush_empty_position: usize,
    pub(super) entity_positions: [EntityFramePositions; 3],
    pub(super) particle_positions: [usize; PARTICLE_KIND_COUNT],
}

/// Исходные текстуры всех категорий. Загружается один раз в `PreStartup`;
/// UI использует хэндлы напрямую, рендер мира — собранные из них атласы.
#[derive(Resource)]
pub(crate) struct GameTextures {
    /// Тайлы в порядке `TileType::from_discriminant(1..)`.
    pub(super) tiles: Vec<Handle<Image>>,
    /// Природные объекты в порядке `ObjectKind::ALL`.
    natural_objects: [Handle<Image>; 5],
    /// Постройки в порядке `BuildingKind::ALL`; у каждой — один «фейс».
    buildings: [Handle<Image>; BuildingKind::ALL.len()],
    /// Предметы по дискриминанту `ItemKind`.
    items: [Handle<Image>; ITEM_KIND_COUNT],
    /// Существа по `EntityKind as usize` (Wolf, Human, Rabbit).
    entities: [EntitySources; 3],
    /// Пустые слоты брони в порядке `ARMOR_LAYOUT`.
    empty_armor_slots: [Handle<Image>; 4],
    trash_can: Handle<Image>,
    play: Handle<Image>,
    pause: Handle<Image>,
    world: Handle<Image>,
    manual_clay_touched: Handle<Image>,
    manual_clay_untouched: Handle<Image>,
    /// Единый список источников для сборки атласов. Освобождается сразу
    /// после успешной сборки: дальше нужны только сами атласы и UI-хэндлы.
    pub(super) atlas_sources: Option<AtlasSources>,
}

/// Исходники одного вида существ: покой, лежание и кадры ходьбы.
struct EntitySources {
    standing: Handle<Image>,
    lying: Handle<Image>,
    walk: Vec<Handle<Image>>,
}

impl GameTextures {
    /// Загружает все текстуры из `assets/textures/...`.
    fn load(assets: &AssetServer) -> Self {
        let load = |key: TextureKey| load_nearest(assets, texture_path(key));

        // Тайлы — итерацией по стабильным дискриминантам: новый вид тайла
        // требует только правки плеча в `texture_path`.
        let mut tiles = Vec::new();
        let mut discriminant = 1_u8;
        while let Some(kind) = TileType::from_discriminant(discriminant) {
            tiles.push(load(TextureKey::Tile(kind)));
            discriminant += 1;
        }

        let natural_objects = std::array::from_fn(|index| {
            let kind = ObjectKind::ALL[index];
            debug_assert_eq!(kind.discriminant() as usize, index);
            load(TextureKey::Object(kind))
        });
        let apple_tree_empty = load(TextureKey::AppleTreeEmpty);
        let cherry_bush_empty = load(TextureKey::CherryBushEmpty);
        let buildings = std::array::from_fn(|index| {
            let kind = BuildingKind::ALL[index];
            debug_assert_eq!(kind as usize, index);
            load(TextureKey::Object(ObjectKind::Building(kind)))
        });
        // Стадии культур: недостающие стадии дублируют зрелую (см.
        // `crop_stage_slot`), поэтому атлас получает плотную раскладку.
        let crops: [Handle<Image>; CROP_TEXTURE_COUNT] = std::array::from_fn(|slot| {
            let kind = CropKind::ALL[slot / MAX_CROP_STAGES];
            let stage = slot % MAX_CROP_STAGES;
            let file_stage = stage.min(kind.stage_count() - 1);
            load(TextureKey::Crop(kind, file_stage as u8))
        });

        let items: [Handle<Image>; ITEM_KIND_COUNT] = std::array::from_fn(|index| {
            debug_assert_eq!(ItemKind::ALL[index] as usize, index);
            load(TextureKey::Item(ItemKind::ALL[index]))
        });
        let entities: [EntitySources; 3] = std::array::from_fn(|index| {
            let kind = EntityKind::ALL[index];
            debug_assert_eq!(kind as usize, index);
            EntitySources {
                standing: load(TextureKey::Entity(kind, EntitySlot::Standing)),
                lying: load(TextureKey::Entity(kind, EntitySlot::Lying)),
                walk: (0..kind.walk_frame_count())
                    .map(|frame| load(TextureKey::Entity(kind, EntitySlot::Walk(frame))))
                    .collect(),
            }
        });
        // Частицы — отдельные 8×8 текстуры, свой атлас.
        let particles: [Handle<Image>; PARTICLE_KIND_COUNT] = std::array::from_fn(|index| load(TextureKey::Particle(ParticleKind::ALL[index])));

        let empty_armor_slots = [
            load(TextureKey::Ui(UiTexture::ArmorHelmet)),
            load(TextureKey::Ui(UiTexture::ArmorChestplate)),
            load(TextureKey::Ui(UiTexture::ArmorLeggings)),
            load(TextureKey::Ui(UiTexture::ArmorBoots)),
        ];
        let trash_can = load(TextureKey::Ui(UiTexture::TrashCan));
        let play = load(TextureKey::Ui(UiTexture::Play));
        let pause = load(TextureKey::Ui(UiTexture::Pause));
        let world = load(TextureKey::Ui(UiTexture::World));
        let manual_clay_touched = load(TextureKey::Ui(UiTexture::ManualProcessingClayTouched));
        let manual_clay_untouched = load(TextureKey::Ui(UiTexture::ManualProcessingClayUntouched));

        // Готовые списки источников и их позиции. Собираются один раз —
        // система атласов потом не перестраивает Vec каждый кадр.
        let mut item_sources = Vec::with_capacity(ITEM_KIND_COUNT + CROP_TEXTURE_COUNT);
        let mut item_positions = [0_usize; ITEM_KIND_COUNT];
        for kind in ItemKind::ALL {
            item_positions[kind as usize] = item_sources.len();
            item_sources.push(items[kind as usize].clone());
        }
        let mut crop_positions = [0_usize; CROP_TEXTURE_COUNT];
        for (slot, position) in crop_positions.iter_mut().enumerate() {
            *position = item_sources.len();
            item_sources.push(crops[slot].clone());
        }

        let mut sprite_sources = Vec::new();
        let mut object_positions = [0_usize; OBJECT_KIND_SLOTS];
        for kind in ObjectKind::ALL {
            object_positions[kind.discriminant() as usize] = sprite_sources.len();
            sprite_sources.push(natural_objects[kind.discriminant() as usize].clone());
        }
        let apple_tree_empty_position = sprite_sources.len();
        sprite_sources.push(apple_tree_empty.clone());
        let cherry_bush_empty_position = sprite_sources.len();
        sprite_sources.push(cherry_bush_empty.clone());
        for kind in BuildingKind::ALL {
            object_positions[ObjectKind::Building(kind).discriminant() as usize] = sprite_sources.len();
            sprite_sources.push(buildings[kind as usize].clone());
        }
        let mut entity_positions: [EntityFramePositions; 3] = std::array::from_fn(|_| {
            EntityFramePositions {
                standing: 0,
                lying: 0,
                walk: Vec::new(),
            }
        });
        for kind in EntityKind::ALL {
            let sources = &entities[kind as usize];
            let standing = sprite_sources.len();
            sprite_sources.push(sources.standing.clone());
            let lying = sprite_sources.len();
            sprite_sources.push(sources.lying.clone());
            let walk = sources
                .walk
                .iter()
                .map(|source| {
                    let position = sprite_sources.len();
                    sprite_sources.push(source.clone());
                    position
                })
                .collect();
            entity_positions[kind as usize] = EntityFramePositions {
                standing,
                lying,
                walk,
            };
        }

        let mut particle_sources = Vec::with_capacity(PARTICLE_KIND_COUNT);
        let mut particle_positions = [0_usize; PARTICLE_KIND_COUNT];
        for (index, _) in ParticleKind::ALL.iter().enumerate() {
            particle_positions[index] = particle_sources.len();
            particle_sources.push(particles[index].clone());
        }

        Self {
            atlas_sources: Some(AtlasSources {
                tiles: tiles.clone(),
                items: item_sources,
                sprites: sprite_sources,
                particles: particle_sources,
                item_positions,
                crop_positions,
                object_positions,
                apple_tree_empty_position,
                cherry_bush_empty_position,
                entity_positions,
                particle_positions,
            }),
            tiles,
            natural_objects,
            buildings,
            items,
            entities,
            empty_armor_slots,
            trash_can,
            play,
            pause,
            world,
            manual_clay_touched,
            manual_clay_untouched,
        }
    }

    /// Иконка тайла рельефа (UI). `Empty` не имеет иконки; на всякий случай
    /// возвращается первый тайл, чтобы интерфейс не паниковал.
    pub(crate) fn tile(&self, kind: TileType) -> &Handle<Image> {
        &self.tiles[(kind as usize).saturating_sub(1).min(self.tiles.len() - 1)]
    }

    /// Иконка объекта (UI). Постройки используют свой «фейс».
    pub(crate) fn object(&self, kind: ObjectKind) -> &Handle<Image> {
        match kind {
            ObjectKind::Building(building) => &self.buildings[building as usize],
            ObjectKind::AppleTree => &self.natural_objects[3],
            kind => &self.natural_objects[kind.discriminant() as usize],
        }
    }

    /// Иконка предмета.
    pub(crate) fn item(&self, kind: ItemKind) -> &Handle<Image> {
        &self.items[kind as usize]
    }

    /// Иконка существа (кадр покоя).
    pub(crate) fn entity(&self, kind: EntityKind) -> &Handle<Image> {
        &self.entities[kind as usize].standing
    }

    /// Текстура пустого слота брони по части тела. `Body` (броня
    /// неразумных существ) своей текстуры не имеет.
    pub(crate) fn empty_armor_slot(&self, slot: BodySlot) -> Option<&Handle<Image>> {
        match slot {
            BodySlot::Head => Some(&self.empty_armor_slots[0]),
            BodySlot::Chest => Some(&self.empty_armor_slots[1]),
            BodySlot::Legs => Some(&self.empty_armor_slots[2]),
            BodySlot::Boots => Some(&self.empty_armor_slots[3]),
            BodySlot::Body => None,
        }
    }

    /// Текстура слота-мусорки (пустое состояние).
    pub(crate) fn trash_can(&self) -> &Handle<Image> {
        &self.trash_can
    }

    /// Иконка «play» (показать, когда мир на паузе).
    pub(crate) fn play(&self) -> &Handle<Image> {
        &self.play
    }

    /// Иконка «pause» (показать, когда мир идёт).
    pub(crate) fn pause(&self) -> &Handle<Image> {
        &self.pause
    }

    /// Иконка плитки меню генерации мира.
    pub(crate) fn world(&self) -> &Handle<Image> {
        &self.world
    }

    /// Текстура клетки ручной формовки для материала.
    pub(crate) fn manual_processing_texture(
        &self,
        material: crate::simulation::crafts::ManualProcessingMaterial,
        touched: bool,
    ) -> &Handle<Image> {
        match (material, touched) {
            (crate::simulation::crafts::ManualProcessingMaterial::Clay, true) => {
                &self.manual_clay_touched
            }
            (crate::simulation::crafts::ManualProcessingMaterial::Clay, false) => {
                &self.manual_clay_untouched
            }
        }
    }
}

/// Загружает все игровые текстуры до старта систем, которые их читают.
pub(crate) fn load_game_textures(mut commands: Commands, assets: Res<AssetServer>) {
    commands.insert_resource(GameTextures::load(&assets));
}

/// Загружает PNG с nearest-семплированием: исходники — пиксель-арт.
fn load_nearest(assets: &AssetServer, path: String) -> Handle<Image> {
    assets
        .load_builder()
        .with_settings::<ImageLoaderSettings>(|settings| {
            settings.sampler = ImageSampler::nearest();
        })
        .load(path)
}
