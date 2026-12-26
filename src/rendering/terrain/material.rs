//! Материал террейна и его создание.

use super::*;

/// Единый материал террейна: атлас из StandardMaterial и расширение с
/// маской линз. Линза не меняет геометрию и не требует пересборки сцены.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(crate) struct TerrainExtension {
    /// Текстура `R8Unorm` с одной битовой маской на чанк. Пока линзы не
    /// включены, привязана общая текстура 1×1 с нулём.
    #[texture(100)]
    pub(crate) lens_texture: Handle<Image>,
    /// x — 1 / размер чанка в мировых единицах;
    /// y — маска включённых линз; z — смещение внутрь стенки; w — сила окраски.
    #[uniform(101)]
    pub(crate) lens_params: Vec4,
    #[uniform(102)]
    pub(crate) sentient_tint: Vec4,
    #[uniform(103)]
    pub(crate) building_tint: Vec4,
}

impl MaterialExtension for TerrainExtension {
    fn fragment_shader() -> ShaderRef {
        TERRAIN_SHADER_PATH.into()
    }
    fn enable_prepass() -> bool {
        false
    }
}

pub(crate) type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// Текстура маски линз: один байт на чанк. `side` — число чанков по стороне.
pub(crate) fn lens_texture_image(side: u32, data: &[u8]) -> Image {
    let extent = Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: 1,
    };
    debug_assert_eq!(data.len(), (side * side) as usize);
    let mut image = Image::new_fill(
        extent,
        TextureDimension::D2,
        data,
        TextureFormat::R8Unorm,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = bevy::image::ImageSampler::nearest();
    image
}

/// Ассеты рендера террейна одним параметром.
#[derive(SystemParam)]
pub(crate) struct TerrainAssets<'w> {
    pub(crate) meshes: ResMut<'w, Assets<Mesh>>,
    pub(crate) materials: ResMut<'w, Assets<StandardMaterial>>,
    pub(crate) terrain_materials: Res<'w, Assets<TerrainMaterial>>,
}

pub(crate) fn ensure_ground_material(
    mut render: ResMut<TerrainRender>,
    atlases: Option<Res<TextureAtlases>>,
    mut materials: ResMut<Assets<TerrainMaterial>>,
    mut standard_materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut sprite_assets: ResMut<crate::rendering::sprites::WorldSpriteAssets>,
) {
    // Атлас и материал счётчиков предметов нужны до первой сборки декора.
    sprite_assets.ensure_item_count_material(&mut images, &mut standard_materials);
    if render.material.is_some() {
        return;
    }
    let Some(atlases) = atlases else {
        return;
    };
    // Пока линзы выключены, шейдер не читает эту текстуру: достаточно 1×1.
    let dummy = images.add(lens_texture_image(1, &[0]));
    render.dummy_lens_texture = Some(dummy.clone());
    render.material = Some(materials.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color_texture: Some(atlases.tiles.image.clone()),
            alpha_mode: AlphaMode::Opaque,
            unlit: true,
            ..default()
        },
        extension: TerrainExtension {
            lens_texture: dummy,
            lens_params: Vec4::new(
                1.0 / (WORLD_TILE_SIZE * CHUNK_SIZE as f32),
                0.0,
                WORLD_TILE_SIZE * 0.25,
                TINT_STRENGTH,
            ),
            sentient_tint: Vec4::from_array([SENTIENT_TINT[0], SENTIENT_TINT[1], SENTIENT_TINT[2], 1.0]),
            building_tint: Vec4::from_array([BUILDING_TINT[0], BUILDING_TINT[1], BUILDING_TINT[2], 1.0]),
        },
    }));
}
