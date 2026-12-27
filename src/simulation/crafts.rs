//! Рецепты крафта из `data/crafts/**/*.json` и сопоставление с сеткой 3×3.
//!
//! У каждого рецепта есть `parent` — вид (или виды) крафтера, которому
//! рецепт доступен. Значения: `manual`, `workshop`, `smithy`,
//! `campfire`, `furnace`, `foundry`, `manual_processing`. Схема рецепта
//! зависит от вида крафтера:
//! - сеточные (`manual`, `workshop`, `smithy`) — `shaped`
//!   (по умолчанию) с картой символов `ingredients` и сеткой `grid` или
//!   `shapeless` с массивом `ingredients`;
//! - кулинарные (`campfire`, `furnace`) — один `input`, без сетки;
//! - литейные (`foundry`) — `input` (сырая руда) и `mold` (обожжённая форма);
//! - формовка (`manual_processing`) — `material` и `pattern` 5×5.
//!
//! Папка остаётся организацией категорий рецептов, а видимость определяет `parent`. 
//! Загрузчик проверяет раскладку (папка должна входить в `parent`), но при 
//! расхождении пишет предупреждение в debug-сборке и **не** блокирует загрузку.
//!
//! Рецепты хранятся по группам крафтеров: матчинг смотрит только свою
//! группу, а у готовки есть индекс `входной предмет → рецепт` (O(1)).
//! Верстак наследует группу `manual`; кузнечный стол — только свою.
//!
//! Формат `grid` использует ссылки (как в Minecraft): в `ingredients`
//! перечислены символы, в клетках сетки — символы или `null`. При загрузке
//! это один раз разворачивается в компактный `ShapedPattern` с `ItemKind`.
//!
//! Рецепт может требовать инструменты (кузнечный стол): поле `tools`
//! перечисляет предметы, которые должны лежать в слотах инструментов.
//! Инструменты не расходуются — это требование «чем работаешь».

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::crops::CropKind;
use super::items::{ITEM_KIND_COUNT, Inventory, ItemKind, ItemStack, ItemTag};
use super::knowledge::{KnowledgeCatalog, KnowledgeSet};
use super::objects::BuildingKind;

/// Имя корневой группы (и корневой папки данных): ручной крафт в инвентаре.
pub const MANUAL_CATEGORY: &str = "manual";

/// Число ячеек сетки крафта.
pub const GRID_SLOTS: usize = 9;

/// Предохранитель для массового крафта: рецепт, который не уменьшает
/// суммарное количество предметов (например, 1 предмет → 1 предмет),
/// иначе крутил бы цикл подсчёта бесконечно. На реальных данных недостижим.
const MAX_BULK_CRAFTS: u32 = 10_000;

/// Вид крафтера — группа рецептов и источник правил их схемы.
///
/// Порядок вариантов — порядок групп в `CraftBook` (не сохраняется в
/// сейвах, поэтому стабильность дискриминантов не требуется).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum CrafterKind {
    /// Сетка 3×3 в окне инвентаря.
    Manual,
    /// Верстак: сетка 3×3, наследует `manual`.
    Workshop,
    /// Кузня: сетка 3×3 + обязательные инструменты.
    SmithingTable,
    /// Костёр: готовая еда, топливо не нужно.
    Campfire,
    /// Печь: готовка на топливе.
    Furnace,
    /// Литейная мастерская: тигель с рудой + форма → отливка.
    Foundry,
    /// Ручная формовка: холст 5×5.
    ManualProcessing,
}

/// Схема рецептов крафтера.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecipeShape {
    /// Сетка 3×3: shaped или shapeless.
    Grid,
    /// Один вход → результат, без сетки.
    Cooking,
    /// Тигель с рудой + форма → отливка.
    Casting,
    /// Холст формовки 5×5.
    ManualProcessing,
}

/// Материал ручной формовки (определяет текстуру клеток и предмет-заготовку).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ManualProcessingMaterial {
    Clay,
}

impl ManualProcessingMaterial {
    /// Все материалы формовки.
    pub const ALL: [Self; 1] = [Self::Clay];

    /// Строковый id в JSON.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Clay => "clay",
        }
    }

    /// Материал по id из JSON.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|material| material.id() == id)
    }

    /// Предмет-заготовка, с которым открывается формовка этого материала.
    pub const fn blank_item(self) -> ItemKind {
        match self {
            Self::Clay => ItemKind::MoldBlank,
        }
    }

    /// Материал формовки по предмету-заготовке.
    pub fn from_blank_item(kind: ItemKind) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|material| material.blank_item() == kind)
    }
}

const MANUAL_CHAIN: &[CrafterKind] = &[CrafterKind::Manual];
const CRAFTING_TABLE_CHAIN: &[CrafterKind] =
    &[CrafterKind::Manual, CrafterKind::Workshop];
const SMITHING_TABLE_CHAIN: &[CrafterKind] = &[CrafterKind::SmithingTable];
const CAMPFIRE_CHAIN: &[CrafterKind] = &[CrafterKind::Campfire];
const FURNACE_CHAIN: &[CrafterKind] = &[CrafterKind::Furnace];
const FOUNDRY_CHAIN: &[CrafterKind] = &[CrafterKind::Foundry];
const MANUAL_PROCESSING_CHAIN: &[CrafterKind] = &[CrafterKind::ManualProcessing];

impl CrafterKind {
    /// Все виды крафтеров в порядке групп.
    pub const ALL: [CrafterKind; 7] = [
        Self::Manual,
        Self::Workshop,
        Self::SmithingTable,
        Self::Campfire,
        Self::Furnace,
        Self::Foundry,
        Self::ManualProcessing,
    ];

    /// Число видов (размер массива групп).
    pub const COUNT: usize = Self::ALL.len();

    /// Стабильный строковый id из JSON.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Workshop => "workshop",
            Self::SmithingTable => "smithy",
            Self::Campfire => "campfire",
            Self::Furnace => "furnace",
            Self::Foundry => "foundry",
            Self::ManualProcessing => "manual_processing",
        }
    }

    /// Вид крафтера по строковому id из JSON.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// Схема рецептов, которую принимает крафтер.
    pub const fn recipe_shape(self) -> RecipeShape {
        match self {
            Self::Manual | Self::Workshop | Self::SmithingTable => RecipeShape::Grid,
            Self::Campfire | Self::Furnace => RecipeShape::Cooking,
            Self::Foundry => RecipeShape::Casting,
            Self::ManualProcessing => RecipeShape::ManualProcessing,
        }
    }

    /// Работает ли крафтер по событийному циклу станции.
    pub const fn station_process(self) -> bool {
        matches!(self, Self::Campfire | Self::Furnace | Self::Foundry)
    }

    /// Цепочка групп для матчинга: верстак видит свои рецепты и `manual`,
    /// остальные — только свои.
    pub const fn recipe_chain(self) -> &'static [CrafterKind] {
        match self {
            Self::Manual => MANUAL_CHAIN,
            Self::Workshop => CRAFTING_TABLE_CHAIN,
            Self::SmithingTable => SMITHING_TABLE_CHAIN,
            Self::Campfire => CAMPFIRE_CHAIN,
            Self::Furnace => FURNACE_CHAIN,
            Self::Foundry => FOUNDRY_CHAIN,
            Self::ManualProcessing => MANUAL_PROCESSING_CHAIN,
        }
    }

    /// Крафтер, соответствующий постройке. `None` — постройка без рецептов.
    pub fn from_building(kind: BuildingKind) -> Option<Self> {
        match kind {
            BuildingKind::Campfire => Some(Self::Campfire),
            BuildingKind::Workshop => Some(Self::Workshop),
            BuildingKind::Furnace => Some(Self::Furnace),
            BuildingKind::Foundry => Some(Self::Foundry),
            BuildingKind::SmithingTable => Some(Self::SmithingTable),
            // Остальное не имеет функций крафта.
            BuildingKind::Barrel
            | BuildingKind::Storage
            | BuildingKind::Hut
            | BuildingKind::Mine => None,
        }
    }
}

/// Тело рецепта в уже разрешённом (оптимизированном) виде.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipeBody {
    /// Форма сетки: обрезана по занятым клеткам.
    Shaped(ShapedPattern),
    /// Набор ингредиентов: вид + тег + количество, слитые и отсортированные.
    Shapeless(Vec<(ItemKind, Option<ItemTag>, u32)>),
    /// Кулинарный вход: вид + тег + количество.
    Cooking { input: (ItemKind, Option<ItemTag>, u32) },
    /// Литейный рецепт: руда в тигле + обожжённая форма.
    Casting {
        input: (ItemKind, Option<ItemTag>, u32),
        mold: ItemKind,
    },
    /// Ручная формовка: материал и узор 5×5.
    ManualProcessing {
        material: ManualProcessingMaterial,
        pattern: [bool; 25],
    },
}

/// Разобранный рецепт с уже разрешёнными видами предметов.
#[derive(Clone, Debug)]
pub struct CraftRecipe {
    /// Стабильный идентификатор рецепта (имя файла без расширения).
    pub id: String,
    /// Крафтеры, которым доступен рецепт (порядок из JSON, без дублей).
    pub parents: Vec<CrafterKind>,
    /// Тело рецепта: форма, набор ингредиентов или кулинарный вход.
    pub body: RecipeBody,
    /// Что получается.
    pub result: ItemStack,
    /// Требуемые инструменты (кузнечный стол): должны лежать в слотах
    /// инструментов, не расходуются. Пусто — инструменты не нужны.
    pub tools: Vec<ItemKind>,
    /// Стоимость одного крафта (слитая и отсортированная). Для готовки —
    /// вход. Считается один раз при загрузке: массовый крафт не аллоцирует.
    cost: Vec<(ItemKind, Option<ItemTag>, u32)>,
    /// Требуемые технологии/SI (id карточек). Пусто — требований нет.
    pub knowledge: Vec<String>,
}

/// Обрезанная по занятым клеткам форма рецепта.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapedPattern {
    pub width: usize,
    pub height: usize,
    /// Клетки row-major, длина `width * height`. `None` — пустая клетка
    /// внутри формы (дырка, которая должна остаться пустой).
    pub cells: Vec<Option<(ItemKind, Option<ItemTag>)>>,
}

/// Набор рецептов с индексами по крафтерам. Загружается один раз при старте.
#[derive(Clone, Debug)]
pub struct CraftBook {
    /// Арена рецептов в порядке загрузки (детерминированный матчинг).
    pub recipes: Vec<CraftRecipe>,
    /// Индексы рецептов по группам крафтеров (в порядке загрузки).
    groups: [Vec<u32>; CrafterKind::COUNT],
    /// Индекс готовки: `cooking[крафтер][входной предмет] → индекс рецепта`.
    /// `u32::MAX` — рецепта нет. Первый загруженный рецепт побеждает.
    cooking: [[u32; ITEM_KIND_COUNT]; CrafterKind::COUNT],
}

/// Результат загрузки: книга, фатальные ошибки файлов и предупреждения.
#[derive(Debug)]
pub struct CraftBookLoad {
    pub book: CraftBook,
    /// Файлы, которые не загрузились (игра продолжает работать).
    pub errors: Vec<String>,
    /// Некритичные расхождения данных (папка vs `parent`). Логируются
    /// только в debug-сборке.
    pub warnings: Vec<String>,
}

impl Default for CraftBook {
    fn default() -> Self {
        Self {
            recipes: Vec::new(),
            groups: std::array::from_fn(|_| Vec::new()),
            cooking: [[u32::MAX; ITEM_KIND_COUNT]; CrafterKind::COUNT],
        }
    }
}

impl CraftBook {
    /// Читает все `*.json` из каталога и его подпапок. Видимость рецепта
    /// определяет `parent`; папка — только организация (и проверка
    /// раскладки с предупреждением). Файлы и подпапки обходятся в
    /// лексикографическом порядке, поэтому набор рецептов детерминирован.
    /// Ошибки отдельных файлов не роняют игру: они возвращаются списком.
    pub fn load_dir(dir: &str) -> CraftBookLoad {
        let mut load = CraftBookLoad {
            book: CraftBook::default(),
            errors: Vec::new(),
            warnings: Vec::new(),
        };
        let mut seen: HashSet<(CrafterKind, String)> = HashSet::new();
        load_recipes_recursive(
            Path::new(dir),
            Some(MANUAL_CATEGORY),
            &mut load,
            &mut seen,
        );
        load
    }

    /// Рецепт ручной сетки, подходящий под содержимое. Первый по порядку
    /// загрузки — стабильное поведение при совпадении форм.
    pub fn matching_recipe(
        &self,
        grid: &[Option<ItemStack>; GRID_SLOTS],
    ) -> Option<&CraftRecipe> {
        self.matching_recipe_for(CrafterKind::Manual.recipe_chain(), grid, &[])
    }

    /// Рецепт первой подходящей группы из `crafters` (порядок важен:
    /// наследование — `manual` раньше `workshop`). `held_tools` —
    /// виды предметов в слотах инструментов станции (кузнечный стол).
    pub fn matching_recipe_for(
        &self,
        crafters: &[CrafterKind],
        grid: &[Option<ItemStack>; GRID_SLOTS],
        held_tools: &[ItemKind],
    ) -> Option<&CraftRecipe> {
        // Пустая сетка не подходит ни одному сеточному рецепту. Проверка
        // до перебора групп: этот вызов идёт каждый кадр из UI.
        if grid.iter().all(Option::is_none) {
            return None;
        }
        for &crafter in crafters {
            for &index in &self.groups[crafter as usize] {
                let recipe = &self.recipes[index as usize];
                if recipe.is_grid()
                    && recipe.tools_satisfied(held_tools)
                    && recipe.matches(grid)
                {
                    return Some(recipe);
                }
            }
        }
        None
    }

    /// Кулинарный рецепт для входа: без тега — O(1) по индексу предмета,
    /// с тегом — линейный обход группы (редкий путь, рецептов с тегами мало).
    pub fn cooking_recipe(
        &self,
        crafter: CrafterKind,
        input: ItemKind,
        tag: Option<ItemTag>,
    ) -> Option<&CraftRecipe> {
        let index = self.cooking[crafter as usize][input as usize];
        if tag.is_none() {
            return (index != u32::MAX).then(|| &self.recipes[index as usize]);
        }
        self.groups[crafter as usize].iter().find_map(|&index| {
            let recipe = &self.recipes[index as usize];
            match &recipe.body {
                RecipeBody::Cooking { input: wanted }
                    if wanted.0 == input && wanted.1 == tag =>
                {
                    Some(recipe)
                }
                _ => None,
            }
        })
    }

    /// Рецепты группы в порядке загрузки (отладка, тесты, будущий справочник).
    pub fn recipes_for(
        &self,
        crafter: CrafterKind,
    ) -> impl Iterator<Item = &CraftRecipe> + '_ {
        self.groups[crafter as usize]
            .iter()
            .map(move |&index| &self.recipes[index as usize])
    }

    /// Рецепт ручной формовки по материалу и узору 5×5 (первый загруженный).
    pub fn manual_processing_recipe(
        &self,
        material: ManualProcessingMaterial,
        pattern: &[bool; 25],
    ) -> Option<&CraftRecipe> {
        self.recipes_for(CrafterKind::ManualProcessing)
            .find(|recipe| recipe.manual_processing_matches(material, pattern))
    }
}

/// Рекурсивный обход каталога рецептов. `folder` — имя текущей папки
/// (для корня — `manual`); используется только для предупреждения о
/// несовпадении с `parent`.
fn load_recipes_recursive(
    dir: &Path,
    folder: Option<&str>,
    load: &mut CraftBookLoad,
    seen: &mut HashSet<(CrafterKind, String)>,
) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            load.errors.push(format!("{}: {error}", dir.display()));
            return;
        }
    };
    let mut files: Vec<PathBuf> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            files.push(path);
        }
    }
    files.sort();
    subdirs.sort();

    for path in files {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                load.errors.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        match parse_recipe(&text) {
            Ok(recipe) => {
                warn_folder_mismatch(&path, folder, &recipe, &mut load.warnings);
                push_recipe(&mut load.book, seen, recipe, &path, &mut load.errors);
            }
            Err(error) => load.errors.push(format!("{}: {error}", path.display())),
        }
    }
    for subdir in subdirs {
        // Имя подпапки — подсказка раскладки, а не категория рецепта.
        let Some(name) = subdir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        load_recipes_recursive(&subdir, Some(name), load, seen);
    }
}

/// Предупреждение, если файл лежит не в папке одного из своих крафтеров.
/// Загрузку не блокирует: удобнее отлаживать данные, не теряя рецепт.
fn warn_folder_mismatch(
    path: &Path,
    folder: Option<&str>,
    recipe: &CraftRecipe,
    warnings: &mut Vec<String>,
) {
    let Some(folder) = folder else { return };
    match CrafterKind::from_id(folder) {
        Some(folder_kind) if !recipe.parents.contains(&folder_kind) => {
            warnings.push(format!(
                "{}: папка '{folder}' не входит в parent ({})",
                path.display(),
                parent_list(&recipe.parents),
            ));
        }
        Some(_) => {}
        None => warnings.push(format!(
            "{}: папка '{folder}' не известна как крафтер",
            path.display(),
        )),
    }
}

fn parent_list(parents: &[CrafterKind]) -> String {
    parents
        .iter()
        .map(|parent| parent.id())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Кладёт рецепт в арену и во все его группы. Дубликат `(крафтер, id)`
/// отклоняется: иначе «первый подходящий» зависел бы от порядка файлов.
fn push_recipe(
    book: &mut CraftBook,
    seen: &mut HashSet<(CrafterKind, String)>,
    recipe: CraftRecipe,
    path: &Path,
    errors: &mut Vec<String>,
) {
    if let Some(&parent) = recipe
        .parents
        .iter()
        .find(|&&parent| seen.contains(&(parent, recipe.id.clone())))
    {
        errors.push(format!(
            "{}: дубликат id '{}' для крафтера '{}'",
            path.display(),
            recipe.id,
            parent.id(),
        ));
        return;
    }

    let index = book.recipes.len() as u32;
    for &parent in &recipe.parents {
        seen.insert((parent, recipe.id.clone()));
        book.groups[parent as usize].push(index);
        if let RecipeBody::Cooking { input } = &recipe.body
            && input.1.is_none()
        {
            let slot = &mut book.cooking[parent as usize][input.0 as usize];
            if *slot == u32::MAX {
                *slot = index;
            }
        }
    }
    book.recipes.push(recipe);
}

mod parse;
mod recipe;

pub use parse::parse_recipe;
