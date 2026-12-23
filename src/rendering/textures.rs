//! Игровые текстуры и атласы: единая загрузка исходников и динамическая
//! упаковка в атласы при старте.
//!
//! Все текстуры (тайлы, объекты, постройки, культуры, предметы, существа и
//! UI-иконки) грузятся здесь одним реестром `GameTextures`. Рендер мира
//! работает через `TextureAtlases`, который собирается из этого реестра,
//! когда Bevy догрузит PNG. Атласы собираются `DynamicTextureAtlasBuilder`
//! и при нехватке места пересобираются в размере ×2 — добавлять текстуры
//! можно без ручной правки координат.
//!
//! UI берёт исходные хэндлы из `GameTextures`: иконки доступны сразу, а не
//! после асинхронной сборки атласа. Исходники всё равно нужны для контуров
//! выделения и alpha-bounds существ, так что отдельной копии памяти нет.

// Состав модуля: `paths` (пути и ключи), `registry` (загрузка исходников),
// `atlas` (готовые атласы), `build` (сборка атласов).

use bevy::platform::collections::HashMap;

use bevy::asset::{AssetId, LoadState, RenderAssetUsages};
use bevy::image::{
    DynamicTextureAtlasBuilder, DynamicTextureAtlasBuilderError, ImageLoaderSettings,
    ImageSampler, TextureAtlasLayout,
};
use bevy::math::{URect, UVec2};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::simulation::items::BodySlot;
use crate::simulation::{
    BuildingKind, CropKind, EntityKind, EntityState, ItemKind, ObjectKind, SimEntity, TileType,
    WorldObject, CROP_KIND_COUNT, ITEM_KIND_COUNT, MAX_CROP_STAGES,
};

/// Число слотов `ObjectKind` (природные 0–4 и постройки 5–11).
const OBJECT_KIND_SLOTS: usize = 13;

/// Число текстур стадий культур (плотная раскладка `[культура][стадия]`).
const CROP_TEXTURE_COUNT: usize = CROP_KIND_COUNT * MAX_CROP_STAGES;

/// Отступ между текстурами в атласе. Он же даёт место для расширения краёв
/// тайлов (защита от швов при nearest-фильтрации).
const ATLAS_PADDING: u32 = 2;

/// Минимальный начальный размер атласов. Дальше размер подбирается по
/// фактическому набору текстур (ближайшая степень двойки) и растёт при
/// переполнении.
const TILE_ATLAS_MIN_SIDE: u32 = 128;
const ITEM_ATLAS_MIN_SIDE: u32 = 256;
const SPRITE_ATLAS_MIN_SIDE: u32 = 256;
const PARTICLE_ATLAS_MIN_SIDE: u32 = 32;

/// Технический предел одной стороны атласа (защита от бесконечного роста).
const MAX_ATLAS_SIDE: u32 = 8192;

/// Формат всех игровых PNG — RGBA8 sRGB. Другие форматы заменяются
/// прозрачным плейсхолдером с предупреждением в лог.
const ATLAS_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

mod atlas;
mod build;
mod paths;
mod registry;

pub(crate) use atlas::{Atlas, AtlasKind, AtlasTexture, TextureAtlases, uv_from_rect};
pub(crate) use build::build_texture_atlases;
pub(crate) use paths::{ParticleKind, crop_stage_slot};
pub(crate) use registry::{GameTextures, load_game_textures};
use paths::PARTICLE_KIND_COUNT;
use build::extend_edges;

#[cfg(test)]
mod tests {
    use super::*;

    /// UV считается в долях атласа, не выходит за [0, 1] и не вырожден.
    #[test]
    fn uv_from_rect_stays_inside_atlas() {
        let size = UVec2::new(256, 256);
        let rect = URect::new(34, 68, 66, 100);
        let [u0, v0, u1, v1] = uv_from_rect(rect, size);
        assert!(0.0 <= u0 && u0 < u1 && u1 <= 1.0);
        assert!(0.0 <= v0 && v0 < v1 && v1 <= 1.0);
        assert!((u0 - 34.0 / 256.0).abs() < 1e-6);
        assert!((v1 - 100.0 / 256.0).abs() < 1e-6);
    }

    /// Расширение краёв заполняет периметр и углы, не трогая фон.
    #[test]
    fn extend_edges_fills_perimeter_and_corners() {
        let mut image = Image::new_fill(
            Extent3d { width: 8, height: 8, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0; 4],
            ATLAS_FORMAT,
            RenderAssetUsages::default(),
        );
        let data = image.data.as_mut().unwrap();
        for y in 2..4 {
            for x in 2..4 {
                let offset = (y * 8 + x) * 4;
                data[offset..offset + 4].copy_from_slice(&[10, 20, 30, 255]);
            }
        }
        extend_edges(&mut image, &[URect::new(2, 2, 4, 4)], 2);
        let data = image.data.as_deref().unwrap();
        let pixel = |x: usize, y: usize| {
            let offset = (y * 8 + x) * 4;
            [data[offset], data[offset + 1], data[offset + 2], data[offset + 3]]
        };
        for y in 1..5 {
            for x in 1..5 {
                assert_eq!(pixel(x, y), [10, 20, 30, 255], "пиксель ({x},{y})");
            }
        }
        assert_eq!(pixel(0, 0), [0; 4]);
        assert_eq!(pixel(5, 5), [0; 4]);
    }

    /// Смещение стадии зажимается по числу существующих стадий культуры.
    #[test]
    fn crop_stage_slot_clamps_to_last_stage() {
        assert_eq!(crop_stage_slot(CropKind::Wheat, 7), 7);
        assert_eq!(crop_stage_slot(CropKind::Wheat, 99), 7);
        assert_eq!(
            crop_stage_slot(CropKind::Carrot, 99),
            2 * MAX_CROP_STAGES + 3
        );
    }
}

