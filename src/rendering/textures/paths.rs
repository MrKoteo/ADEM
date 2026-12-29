//! Пути текстур: ключи видов и единая таблица «вид → файл».

use super::*;

/// Вид частицы — своя текстура в отдельном атласе частиц.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ParticleKind {
    FishingHook,
    WaterSplash,
}

impl ParticleKind {
    pub(crate) const ALL: [ParticleKind; 2] =
    [
        ParticleKind::FishingHook, 
        ParticleKind::WaterSplash,
    ];
    /// Путь исходного PNG.
    fn path(self) -> &'static str {
        match self {
            ParticleKind::FishingHook => "textures/particles/fishing_hook.png",
            ParticleKind::WaterSplash => "textures/particles/water_splashes.png",
        }
    }
}

pub(super) const PARTICLE_KIND_COUNT: usize = ParticleKind::ALL.len();

/// Ключ текстуры в едином реестре путей. Добавление нового элемента
/// сводится к одному match-плечу в `texture_path`, а не к правке нескольких
/// параллельных списков.
#[derive(Clone, Copy, Debug)]
pub(super) enum TextureKey {
    Tile(TileType),
    /// Природный объект или постройка (`ObjectKind::Building`).
    Object(ObjectKind),
    AppleTreeEmpty,
    CherryBushEmpty,
    Crop(CropKind, u8),
    Item(ItemKind),
    Entity(EntityKind, EntitySlot),
    Particle(ParticleKind),
    Ui(UiTexture),
}

/// Кадр существа в реестре путей.
#[derive(Clone, Copy, Debug)]
pub(super) enum EntitySlot {
    Standing,
    Lying,
    Walk(u8),
}

/// Текстуры интерфейса, не входящие в мировые атласы.
#[derive(Clone, Copy, Debug)]
pub(super) enum UiTexture {
    ArmorHelmet,
    ArmorChestplate,
    ArmorLeggings,
    ArmorBoots,
    TrashCan,
    Play,
    Pause,
    World,
    ManualProcessingClayTouched,
    ManualProcessingClayUntouched,
}

/// Единая таблица «вид → путь текстуры». Новый элемент (тайл, объект,
/// постройка, предмет, стадия культуры, кадр существа, UI-иконка) требует
/// ровно одного плеча здесь.
pub(super) fn texture_path(key: TextureKey) -> String {
    // Кадры анимации ходьбы: порядок соответствует `walk_frame_count` и
    // `SimEntity::walk_frame()`. Человек временно использует один кадр.
    const WOLF_WALK: [&str; 2] = [
        "textures/entities/wolf/wolf_walk1.png",
        "textures/entities/wolf/wolf_walk2.png",
    ];
    const RABBIT_WALK: [&str; 3] = [
        "textures/entities/rabbit/rabbit_jump_2.png",
        "textures/entities/rabbit/rabbit_standing.png",
        "textures/entities/rabbit/rabbit_jump.png",
    ];

    if let TextureKey::Crop(kind, stage) = key {
        return format!("textures/crops/{}_stage{stage}.png", crop_base(kind));
    }

    let path = match key {
        TextureKey::Tile(kind) => match kind {
            TileType::Empty | TileType::Water => "textures/tiles/water.png",
            TileType::Sand => "textures/tiles/sand.png",
            TileType::Dirt => "textures/tiles/dirt.png",
            TileType::Grass => "textures/tiles/grass.png",
            TileType::ForestGrass => "textures/tiles/forest_grass.png",
            TileType::Stone => "textures/tiles/stone.png",
            TileType::Clay => "textures/tiles/clay.png",
            TileType::Farmland => "textures/tiles/farmland.png",
            TileType::DeepWater => "textures/tiles/deep_water.png",
            TileType::Ocean => "textures/tiles/ocean.png",
            TileType::Mountain => "textures/tiles/mountain.png",
            TileType::Moss => "textures/tiles/moss.png",
            TileType::Mud => "textures/tiles/mud.png",
            TileType::Podzol => "textures/tiles/podzol.png",
            TileType::Gravel => "textures/tiles/gravel.png",
            TileType::Ice => "textures/tiles/ice.png",
            TileType::River => "textures/tiles/river.png",
            TileType::Lava => "textures/tiles/lava.png",
            TileType::Cobblestone => "textures/tiles/cobblestone.png",
        },
        TextureKey::Object(kind) => match kind {
            ObjectKind::Tree => "textures/objects/tree.png",
            ObjectKind::Bush => "textures/objects/bush.png",
            ObjectKind::Rock => "textures/objects/rock.png",
            ObjectKind::AppleTree => "textures/objects/apple_tree.png",
            ObjectKind::CherryBush => "textures/objects/cherry_bush.png",
            ObjectKind::Building(kind) => match kind {
                BuildingKind::Campfire => "textures/buildings/campfire_cross.png",
                BuildingKind::Workshop => "textures/buildings/workshop.png",
                BuildingKind::Furnace => "textures/buildings/furnace_front.png",
                BuildingKind::Barrel => "textures/buildings/barrel_side.png",
                BuildingKind::Foundry => "textures/buildings/foundry.png",
                BuildingKind::Storage => "textures/buildings/storage.png",
                BuildingKind::SmithingTable => "textures/buildings/smithing_table_front.png",
                BuildingKind::Hut => "textures/buildings/hut.png",
                BuildingKind::Mine => "textures/buildings/mine.png",
            },
        },
        TextureKey::AppleTreeEmpty => "textures/objects/apple_tree_empty.png",
        TextureKey::CherryBushEmpty => "textures/objects/cherry_bush_empty.png",
        TextureKey::Crop(..) => unreachable!("культуры обработаны выше"),
        TextureKey::Item(kind) => ITEM_FILES[kind as usize],
        TextureKey::Entity(kind, slot) => match (kind, slot) {
            (EntityKind::Wolf, EntitySlot::Standing) => {
                "textures/entities/wolf/wolf_standing.png"
            }
            (EntityKind::Wolf, EntitySlot::Lying) => "textures/entities/wolf/wolf_lying.png",
            (EntityKind::Wolf, EntitySlot::Walk(frame)) => {
                WOLF_WALK[(frame as usize).min(WOLF_WALK.len() - 1)]
            }
            // Человек временно рисуется одним кадром (`human.png`) во всех состояниях.
            (EntityKind::Human, _) => "textures/entities/human/human.png",
            (EntityKind::Rabbit, EntitySlot::Standing) => {
                "textures/entities/rabbit/rabbit_sit.png"
            }
            (EntityKind::Rabbit, EntitySlot::Lying) => {
                "textures/entities/rabbit/rabbit_lying.png"
            }
            (EntityKind::Rabbit, EntitySlot::Walk(frame)) => {
                RABBIT_WALK[(frame as usize).min(RABBIT_WALK.len() - 1)]
            }
        },
        TextureKey::Particle(particle) => particle.path(),
        TextureKey::Ui(ui) => match ui {
            UiTexture::ArmorHelmet => "textures/ui/inventory/empty_armor_slot_helmet.png",
            UiTexture::ArmorChestplate => {
                "textures/ui/inventory/empty_armor_slot_chestplate.png"
            }
            UiTexture::ArmorLeggings => {
                "textures/ui/inventory/empty_armor_slot_leggings.png"
            }
            UiTexture::ArmorBoots => "textures/ui/inventory/empty_armor_slot_boots.png",
            UiTexture::TrashCan => "textures/ui/inventory/trash_can.png",
            UiTexture::Play => "textures/ui/play.png",
            UiTexture::Pause => "textures/ui/pause.png",
            UiTexture::World => "textures/ui/world.png",
            UiTexture::ManualProcessingClayTouched => "textures/ui/manual_processing/clay_touched.png",
            UiTexture::ManualProcessingClayUntouched => "textures/ui/manual_processing/clay_untouched.png"
        },
    };
    path.to_string()
}

/// Базовое имя файла стадий культуры.
fn crop_base(kind: CropKind) -> &'static str {
    match kind {
        CropKind::Wheat => "wheat",
        CropKind::Beetroot => "beetroots",
        CropKind::Carrot => "carrots",
        CropKind::Potato => "potatoes",
        CropKind::Cherry => "cherry",
    }
}

/// Смещение стадии культуры в плотной раскладке текстур. Чистая функция —
/// без графики проверяется тестом.
pub(crate) fn crop_stage_slot(kind: CropKind, stage: u8) -> usize {
    let stage = (stage as usize).min(kind.stage_count() - 1);
    kind as usize * MAX_CROP_STAGES + stage
}

/// Пути предметов в порядке `ItemKind::ALL`.
const ITEM_FILES: [&str; ITEM_KIND_COUNT] = [
    "textures/items/stick.png",
    "textures/items/rock.png",
    "textures/items/food/apple.png",
    "textures/items/grass_bunch_raw.png",
    "textures/items/plant_fiber.png",
    "textures/items/cordage_fiber.png",
    "textures/items/tools/axe_primal.png",
    "textures/items/tools/pickaxe_primal.png",
    "textures/items/tools/hoe_primal.png",
    "textures/items/tools/shovel_primal.png",
    "textures/items/weapon/spear_primal.png",
    "textures/items/tools/knife_stone.png",
    "textures/items/tools/fishing_rod_primal.png",
    "textures/items/weapon/arrow.png",
    "textures/items/weapon/bow_wood.png",
    "textures/items/armor/helmet_chainmail.png",
    "textures/items/armor/chestplate_chainmail.png",
    "textures/items/armor/leggings_chainmail.png",
    "textures/items/armor/boots_chainmail.png",
    "textures/items/bone.png",
    "textures/items/shard/shard_bone.png",
    "textures/items/arrow_fletching.png",
    "textures/items/feather.png",
    "textures/items/string.png",
    "textures/items/stick_bundle.png",
    "textures/items/book.png",
    "textures/items/paper.png",
    "textures/items/paper_pulp.png",
    "textures/items/clods/clod_clay.png",
    "textures/items/ceramics/brick_clay_unfired.png",
    "textures/items/ceramics/brick_clay_baked.png",
    "textures/items/wheat.png",
    "textures/items/tools/hammer_stone.png",
    "textures/items/nugget/nugget_copper.png",
    "textures/items/nugget/nugget_gold.png",
    "textures/items/nugget/nugget_silver.png",
    "textures/items/ingot/ingot_copper.png",
    "textures/items/ingot/ingot_bronze.png",
    "textures/items/ingot/ingot_tin.png",
    "textures/items/ingot/ingot_gold.png",
    "textures/items/ingot/ingot_silver.png",
    "textures/items/gem/gem_quartz.png",
    "textures/items/gem/gem_flint.png",
    "textures/items/gem/gem_emerald.png",
    "textures/items/gem/gem_ruby.png",
    "textures/items/dust/dust_bronze.png",
    "textures/items/dust/dust_charcoal.png",
    "textures/items/dust/dust_copper.png",
    "textures/items/dust/dust_flour.png",
    "textures/items/dust/dust_gold.png",
    "textures/items/dust/dust_ash.png",
    "textures/items/dust/dust_silver.png",
    "textures/items/dust/dust_sugar.png",
    "textures/items/dust/dust_sulfur.png",
    "textures/items/dust/dust_tin.png",
    "textures/items/dust/dust_wood.png",
    "textures/items/food/apple_baked.png",
    "textures/items/food/carrot.png",
    "textures/items/food/carrot_baked.png",
    "textures/items/food/egg.png",
    "textures/items/food/egg_roasted.png",
    "textures/items/food/lard.png",
    "textures/items/food/meat_bird_raw.png",
    "textures/items/food/meat_bird_cooked.png",
    "textures/items/food/meat_herbivore_raw.png",
    "textures/items/food/meat_herbivore_cooked.png",
    "textures/items/food/meat_predator_raw.png",
    "textures/items/food/meat_predator_cooked.png",
    "textures/items/food/fish_raw.png",
    "textures/items/food/fish_cooked.png",
    "textures/items/food/potato.png",
    "textures/items/food/potato_baked.png",
    "textures/items/food/strange_tuber.png",
    "textures/items/raw_ore/raw_copper.png",
    "textures/items/raw_ore/raw_gold.png",
    "textures/items/raw_ore/raw_silver.png",
    "textures/items/raw_ore/raw_tin.png",
    "textures/items/tools/axe_copper.png",
    "textures/items/tools/hammer_copper.png",
    "textures/items/tools/hoe_copper.png",
    "textures/items/tools/pickaxe_copper.png",
    "textures/items/tools/saw_copper.png",
    "textures/items/tools/shears_copper.png",
    "textures/items/tools/shovel_copper.png",
    "textures/items/tools/sickle_copper.png",
    "textures/items/food/beetroot.png",
    "textures/items/food/beetroot_roasted.png",
    "textures/items/food/cherry.png",
    "textures/items/gem/gem_coal.png",
    "textures/items/gem/gem_charcoal.png",
    "textures/items/torch.png",
    "textures/items/tree_log.png",
    "textures/items/seeds/seeds_universal.png",
    "textures/items/tools/prospecting_hammer_copper.png",
    "textures/items/refractory_clay_ball.png",
    "textures/items/refractory_brick.png",
    "textures/items/dust/dust_sand.png",
    "textures/items/crucible_unfired.png",
    "textures/items/crucible_fired.png",
    "textures/items/ceramics/molds/mold_blank.png",
    "textures/items/ceramics/molds/axe_head_mold_unfired.png",
    "textures/items/ceramics/molds/axe_head_mold_fired.png",
    "textures/items/ceramics/molds/chisel_head_mold_unfired.png",
    "textures/items/ceramics/molds/chisel_head_mold_fired.png",
    "textures/items/ceramics/molds/hammer_head_mold_unfired.png",
    "textures/items/ceramics/molds/hammer_head_mold_fired.png",
    "textures/items/ceramics/molds/hoe_head_mold_unfired.png",
    "textures/items/ceramics/molds/hoe_head_mold_fired.png",
    "textures/items/ceramics/molds/ingot_mold_unfired.png",
    "textures/items/ceramics/molds/ingot_mold_fired.png",
    "textures/items/ceramics/molds/knife_blade_mold_unfired.png",
    "textures/items/ceramics/molds/knife_blade_mold_fired.png",
    "textures/items/ceramics/molds/mace_head_mold_unfired.png",
    "textures/items/ceramics/molds/mace_head_mold_fired.png",
    "textures/items/ceramics/molds/pickaxe_head_mold_unfired.png",
    "textures/items/ceramics/molds/pickaxe_head_mold_fired.png",
    "textures/items/ceramics/molds/prospecting_hammer_head_mold_unfired.png",
    "textures/items/ceramics/molds/prospecting_hammer_head_mold_fired.png",
    "textures/items/ceramics/molds/saw_blade_mold_unfired.png",
    "textures/items/ceramics/molds/saw_blade_mold_fired.png",
    "textures/items/ceramics/molds/scythe_blade_mold_unfired.png",
    "textures/items/ceramics/molds/scythe_blade_mold_fired.png",
    "textures/items/ceramics/molds/shovel_head_mold_unfired.png",
    "textures/items/ceramics/molds/shovel_head_mold_fired.png",
    "textures/items/ceramics/molds/spear_head_mold_unfired.png",
    "textures/items/ceramics/molds/spear_head_mold_fired.png",
    "textures/items/ceramics/molds/sword_blade_mold_unfired.png",
    "textures/items/ceramics/molds/sword_blade_mold_fired.png",
    "textures/items/metal_casts/axe_head_copper.png",
    "textures/items/metal_casts/chisel_head_copper.png",
    "textures/items/metal_casts/fish_hook_copper.png",
    "textures/items/metal_casts/hammer_head_copper.png",
    "textures/items/metal_casts/hoe_head_copper.png",
    "textures/items/metal_casts/knife_blade_copper.png",
    "textures/items/metal_casts/mace_head_copper.png",
    "textures/items/metal_casts/pickaxe_head_copper.png",
    "textures/items/metal_casts/prospecting_hammer_head_copper.png",
    "textures/items/metal_casts/rod_copper.png",
    "textures/items/metal_casts/saw_blade_copper.png",
    "textures/items/metal_casts/scythe_blade_copper.png",
    "textures/items/metal_casts/sheet_copper.png",
    "textures/items/metal_casts/shovel_head_copper.png",
    "textures/items/metal_casts/spear_head_copper.png",
    "textures/items/metal_casts/unfinished_lamp_copper.png",
    "textures/items/metal_casts/sword_blade_copper.png",
    "textures/items/tools/knife_copper.png",
    "textures/items/tools/scythe_copper.png",
    "textures/items/weapon/spear_copper.png",
    "textures/items/weapon/sword_copper.png",
    "textures/items/apparel/snow_helmet.png",
    "textures/items/apparel/hut_weaver_helmet.png",
    "textures/items/apparel/optimal_helmet.png",
    "textures/items/apparel/snow_chestplate.png",
    "textures/items/apparel/hut_weaver_chestplate.png",
    "textures/items/apparel/optimal_chestplate.png",
    "textures/items/apparel/snow_leggings.png",
    "textures/items/apparel/hut_weaver_leggings.png",
    "textures/items/apparel/optimal_leggings.png",
    "textures/items/apparel/snow_boots.png",
    "textures/items/apparel/hut_weaver_boots.png",
    "textures/items/apparel/optimal_boots.png",
];
