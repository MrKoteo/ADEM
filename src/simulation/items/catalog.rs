//! Каталог видов предметов: `ItemKind` со стабильными
//! строковыми id, классы предметов и частей тела, инструменты/оружие,
//! горючесть и питательность. Данные, а не логика — в перспективе каталог
//! переезжает в `data/`. Слоты и инвентарь — в родительском модуле.

use crate::simulation::tile::ResourceKind;
use super::{BodySlot, ItemClass, MAX_STACK};

/// Число видов предметов (иконки UI, текстуры, массивы отображения).
pub const ITEM_KIND_COUNT: usize = 161;

/// Вид предмета. Значения — стабильные идентификаторы (repr(u8));
/// новые виды добавляются только в конец, чтобы не сдвигать существующие.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ItemKind {
    /// Палка (из кустов, побочно из деревьев).
    Stick = 0,
    /// Камень (откалывается от валунов).
    Rock,
    /// Яблоко (с яблони, ПКМ).
    Apple,
    /// Пучок травы (с травяного тайла).
    GrassBunch,
    /// Растительное волокно (крафт из травы).
    PlantFiber,
    /// Верёвка из волокон (крафт).
    Cordage,
    /// Примитивный топор.
    AxePrimal,
    /// Примитивная кирка.
    PickaxePrimal,
    /// Примитивная мотыга.
    HoePrimal,
    /// Примитивная лопата.
    ShovelPrimal,
    /// Примитивное копьё.
    SpearPrimal,
    /// Каменный нож.
    KnifePrimal,
    /// Примитивная удочка.
    FishingRodPrimal,
    /// Стрела (боеприпас лука).
    Arrow,
    /// Деревянный лук.
    Bow,
    /// Кольчужный шлем.
    HelmetChainmail,
    /// Кольчужная кираса.
    ChestplateChainmail,
    /// Кольчужные поножи.
    LeggingsChainmail,
    /// Кольчужные ботинки.
    BootsChainmail,
    /// Кость (задел под костяные инструменты и оружие).
    Bone,
    /// Осколок кости.
    ShardBone,
    /// Оперение стрелы.
    ArrowFletching,
    /// Перо.
    Feather,
    /// Нить.
    String,
    /// Связка палок (8 палок, крафт и обратное развязывание).
    StickBundle,
    /// Книга (задел под передачу знаний).
    Book,
    /// Бумага.
    Paper,
    /// Бумажная масса (задел под крафт бумаги).
    PaperPulp,
    /// Комок глины.
    ClayClod,
    /// Сырой глиняный кирпич (задел под обжиг).
    ClayBrickUnfired,
    /// Обожжённый глиняный кирпич.
    ClayBrickBaked,
    /// Пшеница.
    Wheat,
    /// Каменный молот.
    HammerStone,
    /// Медный самородок.
    NuggetCopper,
    /// Золотой самородок.
    NuggetGold,
    /// Серебряный самородок.
    NuggetSilver,
    /// Медный слиток.
    IngotCopper,
    /// Бронзовый слиток.
    IngotBronze,
    /// Оловянный слиток.
    IngotTin,
    /// Золотой слиток.
    IngotGold,
    /// Серебряный слиток.
    IngotSilver,
    /// Кварц.
    GemQuartz,
    /// Кремень.
    GemFlint,
    /// Изумруд.
    GemEmerald,
    /// Рубин.
    GemRuby,
    /// Бронзовый порошок.
    DustBronze,
    /// Угольный порошок.
    DustCharcoal,
    /// Медный порошок.
    DustCopper,
    /// Мука.
    DustFlour,
    /// Золотой порошок.
    DustGold,
    /// Пепел.
    DustPitAsh,
    /// Серебряный порошок.
    DustSilver,
    /// Сахар.
    DustSugar,
    /// Сера.
    DustSulfur,
    /// Оловянный порошок.
    DustTin,
    /// Опилки.
    DustWoodChips,
    /// Печёное яблоко (готовка на костре).
    AppleBaked,
    /// Морковь.
    Carrot,
    /// Печёная морковь (готовка на костре).
    CarrotBaked,
    /// Яйцо.
    Egg,
    /// Жареное яйцо (готовка на костре).
    EggRoasted,
    /// Сало.
    Lard,
    /// Сырое мясо птицы.
    MeatBirdRaw,
    /// Жареное мясо птицы (готовка на костре).
    MeatBirdCooked,
    /// Сырое мясо травоядного.
    MeatHerbivoreRaw,
    /// Жареное мясо травоядного (готовка на костре).
    MeatHerbivoreCooked,
    /// Сырое мясо хищника.
    MeatPredatorRaw,
    /// Жареное мясо хищника (готовка на костре).
    MeatPredatorCooked,
    /// Рыба
    FishRaw,
    FishCooked,
    /// Картофель.
    Potato,
    /// Печёный картофель (готовка на костре).
    PotatoBaked,
    /// Странный клубень (задел: добыча лопатой из травы/земли).
    StrangeTuber,
    /// Медная руда.
    RawCopper,
    /// Золотая руда.
    RawGold,
    /// Серебряная руда.
    RawSilver,
    /// Оловянная руда.
    RawTin,
    /// Медный топор.
    AxeCopper,
    /// Медный молот.
    HammerCopper,
    /// Медная мотыга.
    HoeCopper,
    /// Медная кирка.
    PickaxeCopper,
    /// Медная пила.
    SawCopper,
    /// Медные ножницы.
    ShearsCopper,
    /// Медная лопата.
    ShovelCopper,
    /// Медный серп.
    SickleCopper,
    /// Свёкла.
    Beetroot,
    /// Печёная свёкла (готовка в печи).
    BeetrootRoasted,
    /// Вишня (горсть ягод).
    Cherry,
    /// Уголь (топливо станций).
    Coal,
    /// Древесный уголь (топливо печи).
    Charcoal,
    /// Факел (крафтится жаркой палки в костре).
    Torch,
    /// Бревно дерева
    TreeLog,
    /// Универсальные семена: культура для посева задаётся тегом стека.
    Seeds,
    /// Медный геологический молоток (поиск руд по ПКМ).
    ProspectingHammerCopper,
    /// Комок огнеупорной глины.
    RefractoryClayBall,
    /// Огнеупорный кирпич.
    RefractoryBrick,
    /// Песок.
    DustSand,
    /// Необожжённый тигель.
    CrucibleUnfired,
    /// Обожжённый тигель.
    CrucibleFired,
    /// Глиняная заготовка для формовки.
    MoldBlank,
    /// Глиняная форма головки топора (необожжённая).
    MoldAxeHeadUnfired,
    /// Глиняная форма головки топора (обожжённая).
    MoldAxeHeadFired,
    /// Глиняная форма головки долота (необожжённая).
    MoldChiselHeadUnfired,
    /// Глиняная форма головки долота (обожжённая).
    MoldChiselHeadFired,
    /// Глиняная форма головки молота (необожжённая).
    MoldHammerHeadUnfired,
    /// Глиняная форма головки молота (обожжённая).
    MoldHammerHeadFired,
    /// Глиняная форма головки мотыги (необожжённая).
    MoldHoeHeadUnfired,
    /// Глиняная форма головки мотыги (обожжённая).
    MoldHoeHeadFired,
    /// Глиняная форма слитка (необожжённая).
    MoldIngotUnfired,
    /// Глиняная форма слитка (обожжённая).
    MoldIngotFired,
    /// Глиняная форма клинка ножа (необожжённая).
    MoldKnifeBladeUnfired,
    /// Глиняная форма клинка ножа (обожжённая).
    MoldKnifeBladeFired,
    /// Глиняная форма головки булавы (необожжённая).
    MoldMaceHeadUnfired,
    /// Глиняная форма головки булавы (обожжённая).
    MoldMaceHeadFired,
    /// Глиняная форма головки кирки (необожжённая).
    MoldPickaxeHeadUnfired,
    /// Глиняная форма головки кирки (обожжённая).
    MoldPickaxeHeadFired,
    /// Глиняная форма головки геологического молотка (необожжённая).
    MoldProspectingHammerHeadUnfired,
    /// Глиняная форма головки геологического молотка (обожжённая).
    MoldProspectingHammerHeadFired,
    /// Глиняная форма полотна пилы (необожжённая).
    MoldSawBladeUnfired,
    /// Глиняная форма полотна пилы (обожжённая).
    MoldSawBladeFired,
    /// Глиняная форма лезвия косы (необожжённая).
    MoldScytheBladeUnfired,
    /// Глиняная форма лезвия косы (обожжённая).
    MoldScytheBladeFired,
    /// Глиняная форма головки лопаты (необожжённая).
    MoldShovelHeadUnfired,
    /// Глиняная форма головки лопаты (обожжённая).
    MoldShovelHeadFired,
    /// Глиняная форма наконечника копья (необожжённая).
    MoldSpearHeadUnfired,
    /// Глиняная форма наконечника копья (обожжённая).
    MoldSpearHeadFired,
    /// Глиняная форма клинка меча (необожжённая).
    MoldSwordBladeUnfired,
    /// Глиняная форма клинка меча (обожжённая).
    MoldSwordBladeFired,
    /// Медная головка топора.
    AxeHeadCopper,
    /// Медная головка долота.
    ChiselHeadCopper,
    /// Медный рыболовный крючок.
    FishHookCopper,
    /// Медная головка молота.
    HammerHeadCopper,
    /// Медная головка мотыги.
    HoeHeadCopper,
    /// Медный клинок ножа.
    KnifeBladeCopper,
    /// Медная головка булавы.
    MaceHeadCopper,
    /// Медная головка кирки.
    PickaxeHeadCopper,
    /// Медная головка геологического молотка.
    ProspectingHammerHeadCopper,
    /// Медный прут.
    RodCopper,
    /// Медное полотно пилы.
    SawBladeCopper,
    /// Медное лезвие косы.
    ScytheBladeCopper,
    /// Медный лист.
    SheetCopper,
    /// Медная головка лопаты.
    ShovelHeadCopper,
    /// Медный наконечник копья.
    SpearHeadCopper,
    /// Незаконченная медная лампа.
    UnfinishedLampCopper,
    /// Медный клинок меча.
    SwordBladeCopper,
    /// Медный нож.
    KnifeCopper,
    /// Медная коса.
    ScytheCopper,
    /// Медное копьё.
    SpearCopper,
    /// Медный меч.
    SwordCopper,
    /// Снежный головной убор.
    HelmetSnow,
    HelmetHutWeaver,
    HelmetOptimal,
    ChestplateSnow,
    ChestplateHutWeaver,
    ChestplateOptimal,
    LeggingsSnow,
    LeggingsHutWeaver,
    LeggingsOptimal,
    BootsSnow,
    BootsHutWeaver,
    BootsOptimal,
}

impl ItemKind {
    /// Все виды предметов в стабильном порядке (UI, тесты).
    pub const ALL: [ItemKind; ITEM_KIND_COUNT] = [
        ItemKind::Stick,
        ItemKind::Rock,
        ItemKind::Apple,
        ItemKind::GrassBunch,
        ItemKind::PlantFiber,
        ItemKind::Cordage,
        ItemKind::AxePrimal,
        ItemKind::PickaxePrimal,
        ItemKind::HoePrimal,
        ItemKind::ShovelPrimal,
        ItemKind::SpearPrimal,
        ItemKind::KnifePrimal,
        ItemKind::FishingRodPrimal,
        ItemKind::Arrow,
        ItemKind::Bow,
        ItemKind::HelmetChainmail,
        ItemKind::ChestplateChainmail,
        ItemKind::LeggingsChainmail,
        ItemKind::BootsChainmail,
        ItemKind::Bone,
        ItemKind::ShardBone,
        ItemKind::ArrowFletching,
        ItemKind::Feather,
        ItemKind::String,
        ItemKind::StickBundle,
        ItemKind::Book,
        ItemKind::Paper,
        ItemKind::PaperPulp,
        ItemKind::ClayClod,
        ItemKind::ClayBrickUnfired,
        ItemKind::ClayBrickBaked,
        ItemKind::Wheat,
        ItemKind::HammerStone,
        ItemKind::NuggetCopper,
        ItemKind::NuggetGold,
        ItemKind::NuggetSilver,
        ItemKind::IngotCopper,
        ItemKind::IngotBronze,
        ItemKind::IngotTin,
        ItemKind::IngotGold,
        ItemKind::IngotSilver,
        ItemKind::GemQuartz,
        ItemKind::GemFlint,
        ItemKind::GemEmerald,
        ItemKind::GemRuby,
        ItemKind::DustBronze,
        ItemKind::DustCharcoal,
        ItemKind::DustCopper,
        ItemKind::DustFlour,
        ItemKind::DustGold,
        ItemKind::DustPitAsh,
        ItemKind::DustSilver,
        ItemKind::DustSugar,
        ItemKind::DustSulfur,
        ItemKind::DustTin,
        ItemKind::DustWoodChips,
        ItemKind::AppleBaked,
        ItemKind::Carrot,
        ItemKind::CarrotBaked,
        ItemKind::Egg,
        ItemKind::EggRoasted,
        ItemKind::Lard,
        ItemKind::MeatBirdRaw,
        ItemKind::MeatBirdCooked,
        ItemKind::MeatHerbivoreRaw,
        ItemKind::MeatHerbivoreCooked,
        ItemKind::MeatPredatorRaw,
        ItemKind::MeatPredatorCooked,
        ItemKind::FishRaw,
        ItemKind::FishCooked,
        ItemKind::Potato,
        ItemKind::PotatoBaked,
        ItemKind::StrangeTuber,
        ItemKind::RawCopper,
        ItemKind::RawGold,
        ItemKind::RawSilver,
        ItemKind::RawTin,
        ItemKind::AxeCopper,
        ItemKind::HammerCopper,
        ItemKind::HoeCopper,
        ItemKind::PickaxeCopper,
        ItemKind::SawCopper,
        ItemKind::ShearsCopper,
        ItemKind::ShovelCopper,
        ItemKind::SickleCopper,
        ItemKind::Beetroot,
        ItemKind::BeetrootRoasted,
        ItemKind::Cherry,
        ItemKind::Coal,
        ItemKind::Charcoal,
        ItemKind::Torch,
        ItemKind::TreeLog,
        ItemKind::Seeds,
        ItemKind::ProspectingHammerCopper,
        ItemKind::RefractoryClayBall,
        ItemKind::RefractoryBrick,
        ItemKind::DustSand,
        ItemKind::CrucibleUnfired,
        ItemKind::CrucibleFired,
        ItemKind::MoldBlank,
        ItemKind::MoldAxeHeadUnfired,
        ItemKind::MoldAxeHeadFired,
        ItemKind::MoldChiselHeadUnfired,
        ItemKind::MoldChiselHeadFired,
        ItemKind::MoldHammerHeadUnfired,
        ItemKind::MoldHammerHeadFired,
        ItemKind::MoldHoeHeadUnfired,
        ItemKind::MoldHoeHeadFired,
        ItemKind::MoldIngotUnfired,
        ItemKind::MoldIngotFired,
        ItemKind::MoldKnifeBladeUnfired,
        ItemKind::MoldKnifeBladeFired,
        ItemKind::MoldMaceHeadUnfired,
        ItemKind::MoldMaceHeadFired,
        ItemKind::MoldPickaxeHeadUnfired,
        ItemKind::MoldPickaxeHeadFired,
        ItemKind::MoldProspectingHammerHeadUnfired,
        ItemKind::MoldProspectingHammerHeadFired,
        ItemKind::MoldSawBladeUnfired,
        ItemKind::MoldSawBladeFired,
        ItemKind::MoldScytheBladeUnfired,
        ItemKind::MoldScytheBladeFired,
        ItemKind::MoldShovelHeadUnfired,
        ItemKind::MoldShovelHeadFired,
        ItemKind::MoldSpearHeadUnfired,
        ItemKind::MoldSpearHeadFired,
        ItemKind::MoldSwordBladeUnfired,
        ItemKind::MoldSwordBladeFired,
        ItemKind::AxeHeadCopper,
        ItemKind::ChiselHeadCopper,
        ItemKind::FishHookCopper,
        ItemKind::HammerHeadCopper,
        ItemKind::HoeHeadCopper,
        ItemKind::KnifeBladeCopper,
        ItemKind::MaceHeadCopper,
        ItemKind::PickaxeHeadCopper,
        ItemKind::ProspectingHammerHeadCopper,
        ItemKind::RodCopper,
        ItemKind::SawBladeCopper,
        ItemKind::ScytheBladeCopper,
        ItemKind::SheetCopper,
        ItemKind::ShovelHeadCopper,
        ItemKind::SpearHeadCopper,
        ItemKind::UnfinishedLampCopper,
        ItemKind::SwordBladeCopper,
        ItemKind::KnifeCopper,
        ItemKind::ScytheCopper,
        ItemKind::SpearCopper,
        ItemKind::SwordCopper,
        ItemKind::HelmetSnow,
        ItemKind::HelmetHutWeaver,
        ItemKind::HelmetOptimal,
        ItemKind::ChestplateSnow,
        ItemKind::ChestplateHutWeaver,
        ItemKind::ChestplateOptimal,
        ItemKind::LeggingsSnow,
        ItemKind::LeggingsHutWeaver,
        ItemKind::LeggingsOptimal,
        ItemKind::BootsSnow,
        ItemKind::BootsHutWeaver,
        ItemKind::BootsOptimal,
    ];

    /// Вид предмета по стабильному значению u8 (сохранения).
    pub fn from_discriminant(value: u8) -> Option<Self> {
        Self::ALL.get(value as usize).copied()
    }

    /// Стабильный строковый идентификатор для JSON-рецептов.
    pub fn id(self) -> &'static str {
        match self {
            ItemKind::Stick => "stick",
            ItemKind::Rock => "rock",
            ItemKind::Apple => "apple",
            ItemKind::GrassBunch => "grass_bunch",
            ItemKind::PlantFiber => "plant_fiber",
            ItemKind::Cordage => "cordage",
            ItemKind::AxePrimal => "primal_axe",
            ItemKind::PickaxePrimal => "primal_pickaxe",
            ItemKind::HoePrimal => "primal_hoe",
            ItemKind::ShovelPrimal => "primal_shovel",
            ItemKind::SpearPrimal => "primal_spear",
            ItemKind::KnifePrimal => "primal_knife",
            ItemKind::FishingRodPrimal => "primal_fishing_rod",
            ItemKind::Arrow => "arrow",
            ItemKind::Bow => "bow",
            ItemKind::HelmetChainmail => "helmet_chainmail",
            ItemKind::ChestplateChainmail => "chestplate_chainmail",
            ItemKind::LeggingsChainmail => "leggings_chainmail",
            ItemKind::BootsChainmail => "boots_chainmail",
            ItemKind::Bone => "bone",
            ItemKind::ShardBone => "shard_bone",
            ItemKind::ArrowFletching => "arrow_fletching",
            ItemKind::Feather => "feather",
            ItemKind::String => "string",
            ItemKind::StickBundle => "stick_bundle",
            ItemKind::Book => "book",
            ItemKind::Paper => "paper",
            ItemKind::PaperPulp => "paper_pulp",
            ItemKind::ClayClod => "clod_clay",
            ItemKind::ClayBrickUnfired => "brick_clay_unfired",
            ItemKind::ClayBrickBaked => "brick_clay_baked",
            ItemKind::Wheat => "wheat",
            ItemKind::HammerStone => "hammer_stone",
            ItemKind::NuggetCopper => "nugget_copper",
            ItemKind::NuggetGold => "nugget_gold",
            ItemKind::NuggetSilver => "nugget_silver",
            ItemKind::IngotCopper => "ingot_copper",
            ItemKind::IngotBronze => "ingot_bronze",
            ItemKind::IngotTin => "ingot_tin",
            ItemKind::IngotGold => "ingot_gold",
            ItemKind::IngotSilver => "ingot_silver",
            ItemKind::GemQuartz => "gem_quartz",
            ItemKind::GemFlint => "gem_flint",
            ItemKind::GemEmerald => "gem_emerald",
            ItemKind::GemRuby => "gem_ruby",
            ItemKind::DustBronze => "dust_bronze",
            ItemKind::DustCharcoal => "dust_charcoal",
            ItemKind::DustCopper => "dust_copper",
            ItemKind::DustFlour => "dust_flour",
            ItemKind::DustGold => "dust_gold",
            ItemKind::DustPitAsh => "dust_pit_ash",
            ItemKind::DustSilver => "dust_silver",
            ItemKind::DustSugar => "dust_sugar",
            ItemKind::DustSulfur => "dust_sulfur",
            ItemKind::DustTin => "dust_tin",
            ItemKind::DustWoodChips => "dust_wood_chips",
            ItemKind::AppleBaked => "apple_baked",
            ItemKind::Carrot => "carrot",
            ItemKind::CarrotBaked => "carrot_baked",
            ItemKind::Egg => "egg",
            ItemKind::EggRoasted => "egg_roasted",
            ItemKind::Lard => "lard",
            ItemKind::MeatBirdRaw => "meat_bird_raw",
            ItemKind::MeatBirdCooked => "meat_bird_cooked",
            ItemKind::MeatHerbivoreRaw => "meat_herbivore_raw",
            ItemKind::MeatHerbivoreCooked => "meat_herbivore_cooked",
            ItemKind::MeatPredatorRaw => "meat_predator_raw",
            ItemKind::MeatPredatorCooked => "meat_predator_cooked",
            ItemKind::FishRaw => "fish_raw",
            ItemKind::FishCooked => "fish_cooked",
            ItemKind::Potato => "potato",
            ItemKind::PotatoBaked => "potato_baked",
            ItemKind::StrangeTuber => "strange_tuber",
            ItemKind::RawCopper => "raw_copper",
            ItemKind::RawGold => "raw_gold",
            ItemKind::RawSilver => "raw_silver",
            ItemKind::RawTin => "raw_tin",
            ItemKind::AxeCopper => "axe_copper",
            ItemKind::HammerCopper => "hammer_copper",
            ItemKind::HoeCopper => "hoe_copper",
            ItemKind::PickaxeCopper => "pickaxe_copper",
            ItemKind::SawCopper => "saw_copper",
            ItemKind::ShearsCopper => "shears_copper",
            ItemKind::ShovelCopper => "shovel_copper",
            ItemKind::SickleCopper => "sickle_copper",
            ItemKind::Beetroot => "beetroot",
            ItemKind::BeetrootRoasted => "beetroot_roasted",
            ItemKind::Cherry => "cherry",
            ItemKind::Coal => "coal",
            ItemKind::Charcoal => "charcoal",
            ItemKind::Torch => "torch",
            ItemKind::TreeLog => "tree_log",
            ItemKind::Seeds => "seeds",
            ItemKind::ProspectingHammerCopper => "prospecting_hammer_copper",
            ItemKind::RefractoryClayBall => "refractory_clay_ball",
            ItemKind::RefractoryBrick => "refractory_brick",
            ItemKind::DustSand => "dust_sand",
            ItemKind::CrucibleUnfired => "crucible_unfired",
            ItemKind::CrucibleFired => "crucible_fired",
            ItemKind::MoldBlank => "mold_blank",
            ItemKind::MoldAxeHeadUnfired => "axe_head_mold_unfired",
            ItemKind::MoldAxeHeadFired => "axe_head_mold_fired",
            ItemKind::MoldChiselHeadUnfired => "chisel_head_mold_unfired",
            ItemKind::MoldChiselHeadFired => "chisel_head_mold_fired",
            ItemKind::MoldHammerHeadUnfired => "hammer_head_mold_unfired",
            ItemKind::MoldHammerHeadFired => "hammer_head_mold_fired",
            ItemKind::MoldHoeHeadUnfired => "hoe_head_mold_unfired",
            ItemKind::MoldHoeHeadFired => "hoe_head_mold_fired",
            ItemKind::MoldIngotUnfired => "ingot_mold_unfired",
            ItemKind::MoldIngotFired => "ingot_mold_fired",
            ItemKind::MoldKnifeBladeUnfired => "knife_blade_mold_unfired",
            ItemKind::MoldKnifeBladeFired => "knife_blade_mold_fired",
            ItemKind::MoldMaceHeadUnfired => "mace_head_mold_unfired",
            ItemKind::MoldMaceHeadFired => "mace_head_mold_fired",
            ItemKind::MoldPickaxeHeadUnfired => "pickaxe_head_mold_unfired",
            ItemKind::MoldPickaxeHeadFired => "pickaxe_head_mold_fired",
            ItemKind::MoldProspectingHammerHeadUnfired => {
                "prospecting_hammer_head_mold_unfired"
            },
            ItemKind::MoldProspectingHammerHeadFired => {
                "prospecting_hammer_head_mold_fired"
            },
            ItemKind::MoldSawBladeUnfired => "saw_blade_mold_unfired",
            ItemKind::MoldSawBladeFired => "saw_blade_mold_fired",
            ItemKind::MoldScytheBladeUnfired => "scythe_blade_mold_unfired",
            ItemKind::MoldScytheBladeFired => "scythe_blade_mold_fired",
            ItemKind::MoldShovelHeadUnfired => "shovel_head_mold_unfired",
            ItemKind::MoldShovelHeadFired => "shovel_head_mold_fired",
            ItemKind::MoldSpearHeadUnfired => "spear_head_mold_unfired",
            ItemKind::MoldSpearHeadFired => "spear_head_mold_fired",
            ItemKind::MoldSwordBladeUnfired => "sword_blade_mold_unfired",
            ItemKind::MoldSwordBladeFired => "sword_blade_mold_fired",
            ItemKind::AxeHeadCopper => "axe_head_copper",
            ItemKind::ChiselHeadCopper => "chisel_head_copper",
            ItemKind::FishHookCopper => "fish_hook_copper",
            ItemKind::HammerHeadCopper => "hammer_head_copper",
            ItemKind::HoeHeadCopper => "hoe_head_copper",
            ItemKind::KnifeBladeCopper => "knife_blade_copper",
            ItemKind::MaceHeadCopper => "mace_head_copper",
            ItemKind::PickaxeHeadCopper => "pickaxe_head_copper",
            ItemKind::ProspectingHammerHeadCopper => "prospecting_hammer_head_copper",
            ItemKind::RodCopper => "rod_copper",
            ItemKind::SawBladeCopper => "saw_blade_copper",
            ItemKind::ScytheBladeCopper => "scythe_blade_copper",
            ItemKind::SheetCopper => "sheet_copper",
            ItemKind::ShovelHeadCopper => "shovel_head_copper",
            ItemKind::SpearHeadCopper => "spear_head_copper",
            ItemKind::UnfinishedLampCopper => "unfinished_lamp_copper",
            ItemKind::SwordBladeCopper => "sword_blade_copper",
            ItemKind::KnifeCopper => "knife_copper",
            ItemKind::ScytheCopper => "scythe_copper",
            ItemKind::SpearCopper => "spear_copper",
            ItemKind::SwordCopper => "sword_copper",
            ItemKind::HelmetSnow => "helmet_snow",
            ItemKind::HelmetHutWeaver => "helmet_hut_weaver",
            ItemKind::HelmetOptimal => "helmet_optimal",
            ItemKind::ChestplateSnow => "chestplate_snow",
            ItemKind::ChestplateHutWeaver => "chestplate_hut_weaver",
            ItemKind::ChestplateOptimal => "chestplate_optimal",
            ItemKind::LeggingsSnow => "leggings_snow",
            ItemKind::LeggingsHutWeaver => "leggings_hut_weaver",
            ItemKind::LeggingsOptimal => "leggings_optimal",
            ItemKind::BootsSnow => "boots_snow",
            ItemKind::BootsHutWeaver => "boots_hut_weaver",
            ItemKind::BootsOptimal => "boots_optimal",
        }
    }

    /// Вид предмета по строковому идентификатору из JSON.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// Предмет, в который превращается добытый ресурс мира. `None` — у
    /// ресурса нет предмета (дерево).
    pub fn from_resource(kind: ResourceKind) -> Option<Self> {
        match kind {
            ResourceKind::Copper => Some(Self::RawCopper),
            ResourceKind::Tin => Some(Self::RawTin),
            ResourceKind::Clay => Some(Self::ClayClod),
            ResourceKind::Sand => Some(Self::DustSand),
            ResourceKind::Stone => Some(Self::Rock),
            ResourceKind::Stick => Some(Self::Stick),
            _ => None,
        }
    }

    /// Сырая руда ли предмет: её можно класть в тигель.
    pub fn is_raw_ore(self) -> bool {
        matches!(
            self,
            Self::RawCopper | Self::RawGold | Self::RawSilver | Self::RawTin
        )
    }

    /// Обожжённая глиняная форма ли предмет (принимается литейной мастерской).
    pub fn is_fired_mold(self) -> bool {
        matches!(
            self,
            Self::MoldAxeHeadFired
                | Self::MoldChiselHeadFired
                | Self::MoldHammerHeadFired
                | Self::MoldHoeHeadFired
                | Self::MoldIngotFired
                | Self::MoldKnifeBladeFired
                | Self::MoldMaceHeadFired
                | Self::MoldPickaxeHeadFired
                | Self::MoldProspectingHammerHeadFired
                | Self::MoldSawBladeFired
                | Self::MoldScytheBladeFired
                | Self::MoldShovelHeadFired
                | Self::MoldSpearHeadFired
                | Self::MoldSwordBladeFired
        )
    }

    /// Класс предмета: определяет, в какие слоты его можно класть
    /// (и к какой секции он тяготеет). Match без wildcard: добавление
    /// нового вида не компилируется, пока класс не решён явно.
    pub fn class(self) -> ItemClass {
        match self {
            ItemKind::Stick
            | ItemKind::Rock
            | ItemKind::Apple
            | ItemKind::GrassBunch
            | ItemKind::PlantFiber
            | ItemKind::Cordage
            | ItemKind::AxePrimal
            | ItemKind::PickaxePrimal
            | ItemKind::HoePrimal
            | ItemKind::ShovelPrimal
            | ItemKind::SpearPrimal
            | ItemKind::KnifePrimal
            | ItemKind::FishingRodPrimal
            | ItemKind::Arrow
            | ItemKind::Bow
            | ItemKind::Bone
            | ItemKind::ShardBone
            | ItemKind::ArrowFletching
            | ItemKind::Feather
            | ItemKind::String
            | ItemKind::StickBundle
            | ItemKind::Book
            | ItemKind::Paper
            | ItemKind::PaperPulp
            | ItemKind::ClayClod
            | ItemKind::ClayBrickUnfired
            | ItemKind::ClayBrickBaked
            | ItemKind::Wheat
            | ItemKind::HammerStone
            | ItemKind::NuggetCopper
            | ItemKind::NuggetGold
            | ItemKind::NuggetSilver
            | ItemKind::IngotCopper
            | ItemKind::IngotBronze
            | ItemKind::IngotTin
            | ItemKind::IngotGold
            | ItemKind::IngotSilver
            | ItemKind::GemQuartz
            | ItemKind::GemFlint
            | ItemKind::GemEmerald
            | ItemKind::GemRuby
            | ItemKind::DustBronze
            | ItemKind::DustCharcoal
            | ItemKind::DustCopper
            | ItemKind::DustFlour
            | ItemKind::DustGold
            | ItemKind::DustPitAsh
            | ItemKind::DustSilver
            | ItemKind::DustSugar
            | ItemKind::DustSulfur
            | ItemKind::DustTin
            | ItemKind::DustWoodChips
            | ItemKind::AppleBaked
            | ItemKind::Carrot
            | ItemKind::CarrotBaked
            | ItemKind::Egg
            | ItemKind::EggRoasted
            | ItemKind::Lard
            | ItemKind::MeatBirdRaw
            | ItemKind::MeatBirdCooked
            | ItemKind::MeatHerbivoreRaw
            | ItemKind::MeatHerbivoreCooked
            | ItemKind::MeatPredatorRaw
            | ItemKind::MeatPredatorCooked
            | ItemKind::FishRaw
            | ItemKind::FishCooked
            | ItemKind::Potato
            | ItemKind::PotatoBaked
            | ItemKind::StrangeTuber
            | ItemKind::RawCopper
            | ItemKind::RawGold
            | ItemKind::RawSilver
            | ItemKind::RawTin
            | ItemKind::AxeCopper
            | ItemKind::HammerCopper
            | ItemKind::HoeCopper
            | ItemKind::PickaxeCopper
            | ItemKind::SawCopper
            | ItemKind::ShearsCopper
            | ItemKind::ShovelCopper
            | ItemKind::SickleCopper
            | ItemKind::Beetroot
            | ItemKind::BeetrootRoasted
            | ItemKind::Cherry
            | ItemKind::Coal
            | ItemKind::Charcoal
            | ItemKind::Torch
            | ItemKind::TreeLog
            | ItemKind::Seeds
            | ItemKind::ProspectingHammerCopper
            | ItemKind::RefractoryClayBall
            | ItemKind::RefractoryBrick
            | ItemKind::DustSand
            | ItemKind::CrucibleUnfired
            | ItemKind::CrucibleFired
            | ItemKind::MoldBlank
            | ItemKind::MoldAxeHeadUnfired
            | ItemKind::MoldAxeHeadFired
            | ItemKind::MoldChiselHeadUnfired
            | ItemKind::MoldChiselHeadFired
            | ItemKind::MoldHammerHeadUnfired
            | ItemKind::MoldHammerHeadFired
            | ItemKind::MoldHoeHeadUnfired
            | ItemKind::MoldHoeHeadFired
            | ItemKind::MoldIngotUnfired
            | ItemKind::MoldIngotFired
            | ItemKind::MoldKnifeBladeUnfired
            | ItemKind::MoldKnifeBladeFired
            | ItemKind::MoldMaceHeadUnfired
            | ItemKind::MoldMaceHeadFired
            | ItemKind::MoldPickaxeHeadUnfired
            | ItemKind::MoldPickaxeHeadFired
            | ItemKind::MoldProspectingHammerHeadUnfired
            | ItemKind::MoldProspectingHammerHeadFired
            | ItemKind::MoldSawBladeUnfired
            | ItemKind::MoldSawBladeFired
            | ItemKind::MoldScytheBladeUnfired
            | ItemKind::MoldScytheBladeFired
            | ItemKind::MoldShovelHeadUnfired
            | ItemKind::MoldShovelHeadFired
            | ItemKind::MoldSpearHeadUnfired
            | ItemKind::MoldSpearHeadFired
            | ItemKind::MoldSwordBladeUnfired
            | ItemKind::MoldSwordBladeFired
            | ItemKind::AxeHeadCopper
            | ItemKind::ChiselHeadCopper
            | ItemKind::FishHookCopper
            | ItemKind::HammerHeadCopper
            | ItemKind::HoeHeadCopper
            | ItemKind::KnifeBladeCopper
            | ItemKind::MaceHeadCopper
            | ItemKind::PickaxeHeadCopper
            | ItemKind::ProspectingHammerHeadCopper
            | ItemKind::RodCopper
            | ItemKind::SawBladeCopper
            | ItemKind::ScytheBladeCopper
            | ItemKind::SheetCopper
            | ItemKind::ShovelHeadCopper
            | ItemKind::SpearHeadCopper
            | ItemKind::UnfinishedLampCopper
            | ItemKind::SwordBladeCopper
            | ItemKind::KnifeCopper
            | ItemKind::ScytheCopper
            | ItemKind::SpearCopper
            | ItemKind::SwordCopper => ItemClass::Misc,
            ItemKind::HelmetChainmail => ItemClass::Armor(BodySlot::Head),
            ItemKind::ChestplateChainmail => ItemClass::Armor(BodySlot::Chest),
            ItemKind::LeggingsChainmail => ItemClass::Armor(BodySlot::Legs),
            ItemKind::BootsChainmail => ItemClass::Armor(BodySlot::Boots),
            ItemKind::HelmetSnow => ItemClass::Clothes(BodySlot::Head),
            ItemKind::HelmetHutWeaver => ItemClass::Clothes(BodySlot::Head),
            ItemKind::HelmetOptimal => ItemClass::Clothes(BodySlot::Head),
            ItemKind::ChestplateSnow => ItemClass::Clothes(BodySlot::Chest),
            ItemKind::ChestplateHutWeaver => ItemClass::Clothes(BodySlot::Chest),
            ItemKind::ChestplateOptimal => ItemClass::Clothes(BodySlot::Chest),
            ItemKind::LeggingsSnow => ItemClass::Clothes(BodySlot::Legs),
            ItemKind::LeggingsHutWeaver => ItemClass::Clothes(BodySlot::Legs),
            ItemKind::LeggingsOptimal => ItemClass::Clothes(BodySlot::Legs),
            ItemKind::BootsSnow => ItemClass::Clothes(BodySlot::Boots),
            ItemKind::BootsHutWeaver => ItemClass::Clothes(BodySlot::Boots),
            ItemKind::BootsOptimal => ItemClass::Clothes(BodySlot::Boots),
        }
    }

    /// Максимальный размер стака предмета. Инструменты и оружие не
    /// стакаются (по одному в слоте; в будущем у каждого будет своё
    /// состояние/износ), расходники и материалы — до `MAX_STACK`.
    /// Match без wildcard: новый вид не компилируется, пока предел не решён.
    pub fn max_stack(self) -> u32 {
        match self {
            ItemKind::AxePrimal
            | ItemKind::PickaxePrimal
            | ItemKind::HoePrimal
            | ItemKind::ShovelPrimal
            | ItemKind::SpearPrimal
            | ItemKind::KnifePrimal
            | ItemKind::FishingRodPrimal
            | ItemKind::Bow
            | ItemKind::HelmetChainmail
            | ItemKind::ChestplateChainmail
            | ItemKind::LeggingsChainmail
            | ItemKind::BootsChainmail
            | ItemKind::HelmetSnow
            | ItemKind::HelmetHutWeaver
            | ItemKind::HelmetOptimal
            | ItemKind::ChestplateSnow
            | ItemKind::ChestplateHutWeaver
            | ItemKind::ChestplateOptimal
            | ItemKind::LeggingsSnow
            | ItemKind::LeggingsHutWeaver
            | ItemKind::LeggingsOptimal
            | ItemKind::BootsSnow
            | ItemKind::BootsHutWeaver
            | ItemKind::BootsOptimal
            | ItemKind::HammerStone
            | ItemKind::AxeCopper
            | ItemKind::HammerCopper
            | ItemKind::HoeCopper
            | ItemKind::PickaxeCopper
            | ItemKind::SawCopper
            | ItemKind::ShearsCopper
            | ItemKind::ShovelCopper
            | ItemKind::SickleCopper
            | ItemKind::ProspectingHammerCopper
            | ItemKind::CrucibleUnfired
            | ItemKind::CrucibleFired
            | ItemKind::KnifeCopper
            | ItemKind::ScytheCopper
            | ItemKind::SpearCopper
            | ItemKind::SwordCopper => 1,
            ItemKind::Stick
            | ItemKind::Rock
            | ItemKind::Apple
            | ItemKind::GrassBunch
            | ItemKind::PlantFiber
            | ItemKind::Cordage
            | ItemKind::Arrow
            | ItemKind::Bone
            | ItemKind::ShardBone
            | ItemKind::ArrowFletching
            | ItemKind::Feather
            | ItemKind::String
            | ItemKind::StickBundle
            | ItemKind::Book
            | ItemKind::Paper
            | ItemKind::PaperPulp
            | ItemKind::ClayClod
            | ItemKind::ClayBrickUnfired
            | ItemKind::ClayBrickBaked
            | ItemKind::Wheat
            | ItemKind::NuggetCopper
            | ItemKind::NuggetGold
            | ItemKind::NuggetSilver
            | ItemKind::IngotCopper
            | ItemKind::IngotBronze
            | ItemKind::IngotTin
            | ItemKind::IngotGold
            | ItemKind::IngotSilver
            | ItemKind::GemQuartz
            | ItemKind::GemFlint
            | ItemKind::GemEmerald
            | ItemKind::GemRuby
            | ItemKind::DustBronze
            | ItemKind::DustCharcoal
            | ItemKind::DustCopper
            | ItemKind::DustFlour
            | ItemKind::DustGold
            | ItemKind::DustPitAsh
            | ItemKind::DustSilver
            | ItemKind::DustSugar
            | ItemKind::DustSulfur
            | ItemKind::DustTin
            | ItemKind::DustWoodChips
            | ItemKind::AppleBaked
            | ItemKind::Carrot
            | ItemKind::CarrotBaked
            | ItemKind::Egg
            | ItemKind::EggRoasted
            | ItemKind::Lard
            | ItemKind::MeatBirdRaw
            | ItemKind::MeatBirdCooked
            | ItemKind::MeatHerbivoreRaw
            | ItemKind::MeatHerbivoreCooked
            | ItemKind::MeatPredatorRaw
            | ItemKind::MeatPredatorCooked
            | ItemKind::FishRaw
            | ItemKind::FishCooked
            | ItemKind::Potato
            | ItemKind::PotatoBaked
            | ItemKind::StrangeTuber
            | ItemKind::RawCopper
            | ItemKind::RawGold
            | ItemKind::RawSilver
            | ItemKind::RawTin
            | ItemKind::Beetroot
            | ItemKind::BeetrootRoasted
            | ItemKind::Cherry
            | ItemKind::Coal
            | ItemKind::Charcoal
            | ItemKind::Torch
            | ItemKind::TreeLog
            | ItemKind::Seeds
            | ItemKind::RefractoryClayBall
            | ItemKind::RefractoryBrick
            | ItemKind::DustSand
            | ItemKind::MoldBlank
            | ItemKind::MoldAxeHeadUnfired
            | ItemKind::MoldAxeHeadFired
            | ItemKind::MoldChiselHeadUnfired
            | ItemKind::MoldChiselHeadFired
            | ItemKind::MoldHammerHeadUnfired
            | ItemKind::MoldHammerHeadFired
            | ItemKind::MoldHoeHeadUnfired
            | ItemKind::MoldHoeHeadFired
            | ItemKind::MoldIngotUnfired
            | ItemKind::MoldIngotFired
            | ItemKind::MoldKnifeBladeUnfired
            | ItemKind::MoldKnifeBladeFired
            | ItemKind::MoldMaceHeadUnfired
            | ItemKind::MoldMaceHeadFired
            | ItemKind::MoldPickaxeHeadUnfired
            | ItemKind::MoldPickaxeHeadFired
            | ItemKind::MoldProspectingHammerHeadUnfired
            | ItemKind::MoldProspectingHammerHeadFired
            | ItemKind::MoldSawBladeUnfired
            | ItemKind::MoldSawBladeFired
            | ItemKind::MoldScytheBladeUnfired
            | ItemKind::MoldScytheBladeFired
            | ItemKind::MoldShovelHeadUnfired
            | ItemKind::MoldShovelHeadFired
            | ItemKind::MoldSpearHeadUnfired
            | ItemKind::MoldSpearHeadFired
            | ItemKind::MoldSwordBladeUnfired
            | ItemKind::MoldSwordBladeFired
            | ItemKind::AxeHeadCopper
            | ItemKind::ChiselHeadCopper
            | ItemKind::FishHookCopper
            | ItemKind::HammerHeadCopper
            | ItemKind::HoeHeadCopper
            | ItemKind::KnifeBladeCopper
            | ItemKind::MaceHeadCopper
            | ItemKind::PickaxeHeadCopper
            | ItemKind::ProspectingHammerHeadCopper
            | ItemKind::RodCopper
            | ItemKind::SawBladeCopper
            | ItemKind::ScytheBladeCopper
            | ItemKind::SheetCopper
            | ItemKind::ShovelHeadCopper
            | ItemKind::SpearHeadCopper
            | ItemKind::UnfinishedLampCopper
            | ItemKind::SwordBladeCopper => MAX_STACK,
        }
    }

    /// Характеристики ближнего боя предмета; `None` — предмет не оружие.
    /// Атака без оружия (или этим предметом) — базовый удар рукой
    /// (см. `HAND_ATTACK`). Копьё в ближнем бою — укол: +20% к базовой
    /// дальности, топор — +5%.
    pub fn weapon_stats(self) -> Option<WeaponStats> {
        match self {
            ItemKind::KnifePrimal => Some(WeaponStats {
                damage: 5.0,
                cooldown_ticks: 6,
                range_tiles: BASE_ATTACK_RANGE_TILES,
            }),
            ItemKind::SpearPrimal => Some(WeaponStats {
                damage: 5.0,
                cooldown_ticks: 10,
                range_tiles: BASE_ATTACK_RANGE_TILES * 1.2,
            }),
            ItemKind::AxePrimal => Some(WeaponStats {
                damage: 7.0,
                cooldown_ticks: 15,
                range_tiles: BASE_ATTACK_RANGE_TILES * 1.05,
            }),
            ItemKind::KnifeCopper => Some(WeaponStats {
                damage: 6.0,
                cooldown_ticks: 6,
                range_tiles: BASE_ATTACK_RANGE_TILES,
            }),
            ItemKind::SpearCopper => Some(WeaponStats {
                damage: 6.0,
                cooldown_ticks: 10,
                range_tiles: BASE_ATTACK_RANGE_TILES * 1.2,
            }),
            ItemKind::SwordCopper => Some(WeaponStats {
                damage: 8.0,
                cooldown_ticks: 12,
                range_tiles: BASE_ATTACK_RANGE_TILES,
            }),
            // Лук — оружие дальнего боя: в ближнем бою бесполезен (стрельба
            // обрабатывается отдельно), рука бьёт базовым ударом.
            _ => None,
        }
    }

    /// Класс инструмента/оружия: обобщённая проверка «умеет ли предмет
    /// это действие» (любая кирка добывает камень, любая мотыга пашет —
    /// идея из Minecraft). `None` — предмет не инструмент. Match без
    /// wildcard: новый инструмент не компилируется, пока класс не решён.
    pub fn tool_class(self) -> Option<ToolClass> {
        match self {
            ItemKind::PickaxePrimal | ItemKind::PickaxeCopper => Some(ToolClass::Pickaxe),
            ItemKind::AxePrimal | ItemKind::AxeCopper => Some(ToolClass::Axe),
            ItemKind::ShovelPrimal | ItemKind::ShovelCopper => Some(ToolClass::Shovel),
            ItemKind::HoePrimal | ItemKind::HoeCopper => Some(ToolClass::Hoe),
            ItemKind::SpearPrimal | ItemKind::SpearCopper => Some(ToolClass::Spear),
            ItemKind::KnifePrimal | ItemKind::KnifeCopper => Some(ToolClass::Knife),
            ItemKind::HammerStone | ItemKind::HammerCopper => Some(ToolClass::Hammer),
            ItemKind::SawCopper => Some(ToolClass::Saw),
            ItemKind::SickleCopper => Some(ToolClass::Sickle),
            ItemKind::ScytheCopper => Some(ToolClass::Scythe),
            ItemKind::ShearsCopper => Some(ToolClass::Shears),
            ItemKind::FishingRodPrimal => Some(ToolClass::FishingRod),
            ItemKind::ProspectingHammerCopper => Some(ToolClass::GeoProspecting),
            ItemKind::SwordCopper => Some(ToolClass::Sword),
            _ => None,
        }
    }

    /// Эффективность инструмента для работы: во сколько раз меньше усилий
    /// требует действие по сравнению с базовым инструментом. Не-инструменты
    /// и примитивные инструменты имеют 1.0.
    pub fn tool_efficiency(self) -> f32 {
        match self {
            ItemKind::AxeCopper
            | ItemKind::PickaxeCopper
            | ItemKind::HoeCopper
            | ItemKind::ShovelCopper
            | ItemKind::HammerCopper
            | ItemKind::KnifeCopper
            | ItemKind::SickleCopper
            | ItemKind::ScytheCopper
            | ItemKind::SpearCopper
            | ItemKind::SwordCopper
            | ItemKind::ShearsCopper => 1.5,
            ItemKind::SawCopper => 2.0,
            _ => 1.0,
        }
    }

    /// Время горения предмета как топлива в тиках печи; 0 — не топливо.
    pub fn burn_time(self) -> u32 {
        match self {
            ItemKind::Stick => 100,
            ItemKind::StickBundle => 400,
            ItemKind::DustWoodChips => 50,
            ItemKind::DustCharcoal => 400,
            ItemKind::Charcoal => 1200,
            ItemKind::Coal => 1600,
            _ => 0,
        }
    }

    /// Питательность еды в единицах сытости (`Hunger::eat`); 0 —
    /// несъедобное. Значения согласованны: сырая еда дешевле готовой,
    /// ягоды — лёгкая еда, мясо — сытная.
    pub fn food_value(self) -> f32 {
        match self {
            ItemKind::Apple => 10.0,
            ItemKind::AppleBaked => 12.0,
            ItemKind::Cherry => 2.0,
            ItemKind::Carrot => 4.0,
            ItemKind::CarrotBaked => 7.0,
            ItemKind::Potato => 4.0,
            ItemKind::PotatoBaked => 8.0,
            ItemKind::Beetroot => 4.0,
            ItemKind::BeetrootRoasted => 7.0,
            ItemKind::Egg => 4.0,
            ItemKind::EggRoasted => 6.0,
            ItemKind::Lard => 10.0,
            ItemKind::StrangeTuber => 6.0,
            ItemKind::MeatBirdRaw => 5.0,
            ItemKind::MeatBirdCooked => 12.0,
            ItemKind::MeatHerbivoreRaw => 6.0,
            ItemKind::MeatHerbivoreCooked => 14.0,
            ItemKind::MeatPredatorRaw => 4.0,
            ItemKind::MeatPredatorCooked => 10.0,
            ItemKind::FishRaw => 3.0,
            ItemKind::FishCooked => 8.0,
            _ => 0.0,
        }
    }

    /// Еда ли это для волка: хищник ест мясо (сырое и приготовленное).
    /// Остальная еда и несъедобное — нет; новый вид должен решить это
    /// явно (match без wildcard, как у `food_value`).
    pub fn is_wolf_food(self) -> bool {
        matches!(
            self,
            ItemKind::MeatBirdRaw
            | ItemKind::MeatBirdCooked
            | ItemKind::MeatHerbivoreRaw
            | ItemKind::MeatHerbivoreCooked
            | ItemKind::MeatPredatorRaw
            | ItemKind::MeatPredatorCooked
            | ItemKind::FishRaw
            | ItemKind::FishCooked
        )
    }
}

/// Класс инструмента/оружия — обобщённое поведение вместо проверки десятков
/// отдельных видов (любая кирка добывает камень, любая мотыга пашет землю).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // Sword — задел: мечей в игре пока нет
pub enum ToolClass {
    Pickaxe,
    Axe,
    Shovel,
    Hoe,
    Sword,
    Knife,
    Hammer,
    Spear,
    Saw,
    Sickle,
    Shears,
    /// Удочка: заброс в воду, ожидание клёва и подсечка.
    FishingRod,
    /// Геологический молоток: разведка руд в тайле по ПКМ.
    GeoProspecting,
    /// Коса.
    Scythe,
}

/// Базовый радиус атаки в тайлах — расстояние от существа до цели.
/// Совпадает с радиусом взаимодействия игрока (`INTERACT_REACH`).
pub const BASE_ATTACK_RANGE_TILES: f32 = 2.0;

/// Базовая атака: рука или любой предмет без собственных характеристик.
pub const HAND_ATTACK: WeaponStats = WeaponStats {
    damage: 1.0,
    cooldown_ticks: 10,
    range_tiles: BASE_ATTACK_RANGE_TILES,
};

/// Характеристики удара в ближнем бою.
#[derive(Clone, Copy, Debug)]
pub struct WeaponStats {
    /// Урон за удар (HP существа).
    pub damage: f32,
    /// Кулдаун в тиках: следующая атака не раньше этого смещения.
    pub cooldown_ticks: u64,
    /// Радиус атаки в тайлах: цель не дальше этого расстояния от атакующего.
    pub range_tiles: f32,
}
