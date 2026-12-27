//! Типы существ: виды, пол, роли, ум, состояния и взгляд.

use super::*;

/// Вид существа. Значения стабильны для сохранений; новые — только в конец.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum EntityKind {
    Wolf,
    Human,
    Rabbit,
}

impl EntityKind {
    /// Все виды существ в стабильном порядке (генерация, UI редактора).
    pub const ALL: [EntityKind; 3] = [EntityKind::Wolf, EntityKind::Human, EntityKind::Rabbit];

    /// Номинальная продолжительность жизни вида в игровых годах.
    /// Фактическая при спавне отклоняется на ±10% (см. `SimEntity::new`).
    /// Значения сбалансированы под текущий календарь; правятся здесь.
    pub fn nominal_lifespan_years(self) -> u64 {
        match self {
            EntityKind::Wolf => 12,
            EntityKind::Human => 70,
            EntityKind::Rabbit => 6,
        }
    }

    /// Номинальная продолжительность жизни вида в тиках.
    pub fn nominal_lifespan_ticks(self) -> u64 {
        self.nominal_lifespan_years().saturating_mul(TICKS_PER_YEAR)
    }

    /// Максимальный запас здоровья вида.
    pub fn max_hp(self) -> f32 {
        match self {
            EntityKind::Wolf => 80.0,
            EntityKind::Human => HUMAN_MAX_HP,
            EntityKind::Rabbit => 40.0,
        }
    }

    /// Базовая скорость ходьбы вида, тайлов за тик.
    pub fn walk_speed(self) -> f32 {
        match self {
            EntityKind::Wolf => 0.18,
            EntityKind::Human => HUMAN_WALK_SPEED,
            EntityKind::Rabbit => 0.14,
        }
    }

    /// Базовая скорость метаболизма вида за тик в покое: мелкие виды
    /// тратят больше сытости на единицу массы.
    pub fn base_metabolism_rate(self) -> f32 {
        use crate::simulation::metabolism::BASE_METABOLISM_RATE;
        let multiplier = match self {
            EntityKind::Rabbit => 1.8,
            EntityKind::Wolf => 1.15,
            EntityKind::Human => 1.0,
        };
        BASE_METABOLISM_RATE * multiplier
    }

    /// Разумен ли вид (есть ли «ум»: инвентарь, голод, автономное поведение).
    pub fn is_sentient(self) -> bool {
        matches!(self, EntityKind::Human)
    }

    /// Число кадров анимации ходьбы. Рендер строит по этому значению
    /// текстуры кадров в атласе; `walk_frame` обязан возвращать индекс
    /// в этих пределах.
    pub fn walk_frame_count(self) -> u8 {
        match self {
            EntityKind::Wolf => 2,
            EntityKind::Rabbit => 3, // 3 кадра движения
            EntityKind::Human => 1,
        }
    }

    /// Вид существа по стабильному значению u8 (сохранения).
    pub fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Wolf),
            1 => Some(Self::Human),
            2 => Some(Self::Rabbit),
            _ => None,
        }
    }
}

/// Пол существа.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Gender {
    Male,
    Female,
}

impl Gender {
    /// Пол по стабильному значению u8 (сохранения).
    pub fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Male),
            1 => Some(Self::Female),
            _ => None,
        }
    }

}

/// Социальная роль. Если роль не назначена вручную, человек сам выбирает
/// подходящее занятие (автономный запасной вариант).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum SocialRole {
    #[default]
    Unassigned = 0,
    Hunter = 1,
    Gatherer = 2,
    Builder = 3,
    Farmer = 4,
    Cook = 5,
}

impl SocialRole {
    pub const ALL: [SocialRole; 6] = [
        SocialRole::Unassigned,
        SocialRole::Hunter,
        SocialRole::Gatherer,
        SocialRole::Builder,
        SocialRole::Farmer,
        SocialRole::Cook,
    ];

    pub fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(SocialRole::Unassigned),
            1 => Some(SocialRole::Hunter),
            2 => Some(SocialRole::Gatherer),
            3 => Some(SocialRole::Builder),
            4 => Some(SocialRole::Farmer),
            5 => Some(SocialRole::Cook),
            _ => None,
        }
    }

    /// Следующая роль для клика в инспекторе.
    pub fn next(self) -> Self {
        let index = self as usize;
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

/// «Ум» разумного существа: то, что делает человека человеком —
/// инвентарь и кулдауны действий. Живёт в `SimEntity.mind` только у
/// разумных видов, поэтому неразумные существа не платят
/// памятью за механики, которых у них нет. Голод — общая потребность
/// существа, живёт на `SimEntity`.
///
/// По целевому формату (GAME_DESIGN) игрок — это захваченная сущность:
/// UI отдаёт команды управляемому существу.
#[derive(Clone, PartialEq, Debug)]
pub struct HumanMind {
    /// Инвентарь человека: 8 предметов + 4 брони + 4 одежды
    /// + 4 косметики + слот-мусорка UI.
    pub inventory: Inventory,
    /// Выбранный слот хотбара (индекс в секции misc), 0..MISC_SLOTS.
    pub selected_slot: usize,
    /// Тик, с которого снова можно есть (кулдаун поедания). Transient.
    pub eat_ready_tick: u64,
    /// Тик, с которого снова доступна атака в ближнем бою (кулдаун оружия).
    /// Атака без попадания кулдаун не списывает. Transient.
    pub attack_ready_tick: u64,
    /// Текущий заброс удочки (поплавок, фаза, таймер клёва). Transient.
    pub fishing: Option<crate::simulation::fishing::Fishing>,
    /// Текущая цель автономного поведения (ИИ выживания). У захваченного
    /// человека цель не используется — им управляет контроллер. Transient.
    pub goal: Option<HumanGoal>,
    /// Запомненный костёр племени (ИИ ходит и ищет, найдя — помнит).
    /// Transient.
    pub known_campfire: Option<PackedTilePos>,
    /// Запомненный шалаш, в котором человек живёт (заявка хранится в мире
    /// и переживает загрузку; память — transient).
    pub known_hut: Option<PackedTilePos>,
    /// Запомненный тайл с едой (яблоня с плодами, зрелая культура).
    /// Transient.
    pub known_food: Option<PackedTilePos>,
    /// Тик следующего «обдумывания» ИИ (переоценка цели, скан окрестностей).
    /// Разрежает дорогие сканы объектов: между обдумываниями ИИ только
    /// исполняет текущую цель. Transient.
    pub next_think_tick: u64,
    /// Личный набор изученных технологий и социальных институтов.
    pub knowledge: KnowledgeSet,
    /// Социальная роль, назначенная в инспекторе (или выбранная автономно).
    pub social_role: SocialRole,
    /// Индекс знания, которое человек изучает прямо сейчас.
    pub studying: Option<u16>,
    /// Тик, на котором текущее изучение завершится. Transient для UI,
    /// в сейв пишется вместе с `studying`, чтобы таймер не терялся.
    pub study_finish_tick: u64,
    /// Запомненный склад поселения.
    pub known_storage: Option<PackedTilePos>,
    /// Тик, с которого можно снова поделиться знанием.
    pub share_ready_tick: u64,
    /// Что готовится на костре: результат и количество. Transient.
    pub cooking: Option<crate::simulation::items::ItemStack>,
    /// Тик готовности текущего блюда. Transient.
    pub cook_finish_tick: u64,
    /// Выбранная секция текущей шахты. Transient: при выходе сбрасывается.
    pub mine_selection: Option<PackedTilePos>,
}

/// Цель автономного поведения человека (ИИ выживания, simulation/ai.rs).
/// Данные цели — только то, что нужно для проверки её исполнения.
/// Transient.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HumanGoal {
    /// Ночь: лечь в своём шалаше (или занять свободный) до утра.
    Hut(TilePos),
    /// Ночь: дойти до костра племени и стоять рядом до утра.
    Campfire(TilePos),
    /// Дойти до тайла с едой (яблоня с плодами или зрелая культура)
    /// и собрать урожай в инвентарь.
    Food(TilePos),
    /// Охота: догнать животное и убить (мясо подберётся с земли).
    Hunt(u64),
    /// Сбор ресурсов: куст, камень, трава или другое интерактивное место.
    Gather(TilePos),
    /// Отнести добычу/еду на склад.
    Deposit(TilePos),
    /// Взять готовую еду со склада.
    TakeFood(TilePos),
    /// Приготовить еду на костре.
    Cook(TilePos),
    /// Построить здание в указанной точке.
    Build(TilePos, BuildingKind),
    /// Фермерское дело: вспахать/посеять/собрать урожай.
    Farm(TilePos),
}

impl HumanMind {
    /// Новый ум с пустым инвентарём.
    pub fn new() -> Self {
        Self {
            inventory: Inventory::default(),
            selected_slot: 0,
            eat_ready_tick: 0,
            attack_ready_tick: 0,
            fishing: None,
            goal: None,
            known_campfire: None,
            known_hut: None,
            known_food: None,
            next_think_tick: 0,
            knowledge: KnowledgeSet::new(),
            social_role: SocialRole::Unassigned,
            studying: None,
            study_finish_tick: 0,
            known_storage: None,
            share_ready_tick: 0,
            cooking: None,
            cook_finish_tick: 0,
            mine_selection: None,
        }
    }

    /// Стек в выбранном слоте хотбара, если там что-то лежит.
    pub fn selected_stack(&self) -> Option<crate::simulation::items::ItemStack> {
        let slot = self.selected_slot.min(crate::simulation::items::MISC_SLOTS - 1);
        self.inventory.items[slot]
    }

    /// Предмет в выбранном слоте хотбара, если там что-то лежит.
    pub fn selected_item(&self) -> Option<crate::simulation::items::ItemKind> {
        self.selected_stack().map(|stack| stack.kind)
    }
}

/// Состояние поведения существа. Значения стабильны для сохранений.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum EntityState {
    /// Стоит на месте. Промежуточное состояние между ходьбой и лежанием.
    Standing,
    /// Идёт к выбранной точке.
    Walking,
    /// Лежит на месте.
    Lying,
}

impl EntityState {
    /// Состояние по стабильному значению u8 (сохранения).
    pub fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Standing),
            1 => Some(Self::Walking),
            2 => Some(Self::Lying),
            _ => None,
        }
    }
}

/// Направление взгляда. Текстуры нарисованы смотрящими вправо, поэтому
/// при взгляде влево рендер зеркалит спрайт по горизонтали. Взгляд
/// меняется только при экранно-горизонтальном движении (см. `screen_facing`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Facing {
    Right,
    Left,
}

impl Facing {
    /// Направление по стабильному значению u8 (сохранения).
    pub fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Right),
            1 => Some(Self::Left),
            _ => None,
        }
    }
}

/// Взгляд по экранной горизонтали движения/цели в изометрии:
/// экранное «вправо» — знак (dx − dy). `None` — движение экранно
/// вертикально (вверх/вниз): взгляд не меняется.
pub fn screen_facing(dx: f32, dy: f32) -> Option<Facing> {
    let sx = dx - dy;
    if sx.abs() > f32::EPSILON {
        Some(if sx > 0.0 { Facing::Right } else { Facing::Left })
    } else {
        None
    }
}
