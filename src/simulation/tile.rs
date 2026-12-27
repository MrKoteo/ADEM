//! Описание тайла и его ресурсов.

/// Вид тайла. Значения — стабильные идентификаторы (repr(u8)),
/// чтобы позже использовать в сохранениях и при обмене с рендером.
/// Новые варианты добавляются только в конец, чтобы не сдвигать
/// значения существующих (правило то же, что у `ResourceKind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum TileType {
    Empty = 0,
    Water,
    Sand,
    Dirt,
    Grass,
    ForestGrass,
    Stone,
    Clay,
    Farmland,
    /// Глубокая вода: середина морей и глубокие озёра.
    DeepWater,
    /// Океан: самые глубокие воды у границ карты; в озёрах не встречается.
    Ocean,
    /// Гора: высокий рельеф над камнем.
    Mountain,
    /// Мох: пятнами в лесу на уровне лесной травы.
    Moss,
    /// Грязь.
    Mud,
    /// Подзол.
    Podzol,
    /// Гравий: русла рек, высокие берега и осыпи.
    Gravel,
    /// Лёд.
    Ice,
    /// Река: вода с наклонной поверхностью русла (в отличие от озёр/моря).
    River,
    /// Лава.
    Lava,
    /// Булыжник.
    Cobblestone,
}

impl TileType {
    /// Вид тайла по стабильному значению u8 (сохранения, обмен с рендером).
    pub const fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Empty),
            1 => Some(Self::Water),
            2 => Some(Self::Sand),
            3 => Some(Self::Dirt),
            4 => Some(Self::Grass),
            5 => Some(Self::ForestGrass),
            6 => Some(Self::Stone),
            7 => Some(Self::Clay),
            8 => Some(Self::Farmland),
            9 => Some(Self::DeepWater),
            10 => Some(Self::Ocean),
            11 => Some(Self::Mountain),
            12 => Some(Self::Moss),
            13 => Some(Self::Mud),
            14 => Some(Self::Podzol),
            15 => Some(Self::Gravel),
            16 => Some(Self::Ice),
            17 => Some(Self::River),
            18 => Some(Self::Lava),
            19 => Some(Self::Cobblestone),
            _ => None,
        }
    }

    /// Водный ли тайл (любая глубина, включая лёд и реку).
    pub fn is_water(self) -> bool {
        matches!(
            self,
            TileType::Water
            | TileType::DeepWater
            | TileType::Ocean
            | TileType::Ice
            | TileType::River
        )
    }

    /// Глубокая вода (океан и глубокие озёра). Проходима вплавь, но ИИ
    /// и выбор целей её избегают.
    pub fn is_deep_water(self) -> bool {
        matches!(self, TileType::DeepWater | TileType::Ocean)
    }

    /// Число непустых видов тайлов (без `Empty`). Выводится из
    /// `from_discriminant` на этапе компиляции, поэтому новый вид не требует
    /// правки счётчика в рендере — только своего пути в `texture_path`.
    pub const NON_EMPTY_COUNT: usize = {
        let mut count = 0;
        // Дискриминант непустых видов начинается с 1 и не выходит за u8.
        while count < u8::MAX as usize {
            if Self::from_discriminant((count + 1) as u8).is_none() {
                break;
            }
            count += 1;
        }
        count
    };

    pub const fn non_empty_count() -> usize {
        Self::NON_EMPTY_COUNT
    }
}

/// Вид ресурса, лежащего в тайле.
/// Варианты — стабильные идентификаторы (repr(u8)); новые добавляются
/// только в конец, чтобы не сдвигать значения существующих.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ResourceKind {
    None = 0,
    Copper,
    Clay,
    /// Дерево из тайла лесной травы; появится с добычей дерева.
    #[allow(dead_code)]
    Wood,
    /// Камень, откалываемый от валунов.
    Stone,
    /// Палка (из кустов, побочно из деревьев).
    Stick,
    /// Оловянная руда.
    Tin,
}

impl ResourceKind {
    /// Виды ресурсов, у которых есть свой разреженный слой чанка.
    /// Порядок задаёт индекс слоя и порядок записи в сохранении —
    /// новые виды добавляются только в конец.
    pub const LAYERED: [ResourceKind; 6] = [
        ResourceKind::Copper,
        ResourceKind::Clay,
        ResourceKind::Wood,
        ResourceKind::Stone,
        ResourceKind::Stick,
        ResourceKind::Tin,
    ];

    /// Вид ресурса по стабильному значению u8 (сохранения).
    pub fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Copper),
            2 => Some(Self::Clay),
            3 => Some(Self::Wood),
            4 => Some(Self::Stone),
            5 => Some(Self::Stick),
            6 => Some(Self::Tin),
            _ => None,
        }
    }

    /// Индекс разреженного слоя ресурса в чанке.
    pub const fn layer_index(self) -> Option<usize> {
        match self {
            ResourceKind::None => None,
            ResourceKind::Copper => Some(0),
            ResourceKind::Clay => Some(1),
            ResourceKind::Wood => Some(2),
            ResourceKind::Stone => Some(3),
            ResourceKind::Stick => Some(4),
            ResourceKind::Tin => Some(5),
        }
    }

    /// Руда ли ресурс (добывается из шахты).
    pub fn is_ore(self) -> bool {
        matches!(self, ResourceKind::Copper | ResourceKind::Tin)
    }

    /// Твёрдость руды для проверки инструмента при добыче; `None` — не руда.
    pub fn hardness(self) -> Option<f32> {
        match self {
            ResourceKind::Copper | ResourceKind::Tin => Some(1.5),
            ResourceKind::None
            | ResourceKind::Clay
            | ResourceKind::Wood
            | ResourceKind::Stone
            | ResourceKind::Stick => None,
        }
    }
}
