//! Разбор JSON-рецептов в структуры книги рецептов.

use super::*;
use super::recipe::{add_cost, build_cost, ingredient_sort_key};

/// Сырой JSON-рецепт: строки предметов разрешаются в `ItemKind`.
#[derive(Deserialize)]
struct RawRecipe {
    id: String,
    parent: OneOrMany<String>,
    #[serde(default)]
    shapeless: bool,
    #[serde(default)]
    grid: Vec<Vec<Option<String>>>,
    #[serde(default)]
    ingredients: Option<RawIngredients>,
    #[serde(default)]
    input: Option<RawStack>,
    #[serde(default)]
    mold: Option<String>,
    #[serde(default)]
    material: Option<String>,
    #[serde(default)]
    pattern: Vec<Vec<bool>>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    knowledge: Vec<String>,
    result: RawStack,
}

/// `ingredients` — объект «символ → предмет» у shaped и массив входов
/// у shapeless. Форма JSON выбирается по виду рецепта.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawIngredients {
    Keyed(BTreeMap<String, RawItemRef>),
    List(Vec<RawIngredient>),
}

/// Ссылка на предмет в карте символов: строка или объект с тегом.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawItemRef {
    Id(String),
    Detailed(RawItemObject),
}

#[derive(Deserialize)]
struct RawItemObject {
    item: String,
    #[serde(default)]
    tag: Option<RawTag>,
}

#[derive(Deserialize)]
struct RawIngredient {
    item: String,
    #[serde(default = "one")]
    count: u32,
    #[serde(default)]
    tag: Option<RawTag>,
}

#[derive(Deserialize)]
struct RawStack {
    item: String,
    #[serde(default = "one")]
    count: u32,
    #[serde(default)]
    tag: Option<RawTag>,
}

/// Тег предмета в JSON: дополнительные данные стека. Поля строгие, чтобы
/// опечатка в данных не молча теряла тег; пустой объект — отсутствие тега.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTag {
    #[serde(default)]
    crop: Option<String>,
}

/// Разрешает тег из JSON. `None` и пустой объект нормализуются в `None`;
/// неизвестная культура — ошибка загрузки рецепта.
fn parse_tag(raw: Option<&RawTag>) -> Result<Option<ItemTag>, String> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let Some(crop) = raw.crop.as_deref() else {
        return Ok(None);
    };
    CropKind::from_id(crop)
        .map(|crop| Some(ItemTag::for_crop(crop)))
        .ok_or_else(|| format!("неизвестная культура в теге: {crop}"))
}

/// `parent` в JSON: одна строка или массив строк.
#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        }
    }
}

fn one() -> u32 {
    1
}

/// Разбирает один JSON-файл рецепта. Папка файла здесь не проверяется —
/// это делает загрузчик (несовпадение = предупреждение, не ошибка).
pub fn parse_recipe(json: &str) -> Result<CraftRecipe, String> {
    let mut raw: RawRecipe = serde_json::from_str(json).map_err(|error| error.to_string())?;
    if raw.id.is_empty() {
        return Err("пустой id рецепта".to_string());
    }

    // Крафтеры: известные, без дублей, одной схемы.
    let parent_ids =
        std::mem::replace(&mut raw.parent, OneOrMany::Many(Vec::new())).into_vec();
    if parent_ids.is_empty() {
        return Err("пустой parent".to_string());
    }
    let mut parents: Vec<CrafterKind> = Vec::with_capacity(parent_ids.len());
    for id in parent_ids {
        let kind = CrafterKind::from_id(&id)
            .ok_or_else(|| format!("неизвестный крафтер: {id}"))?;
        if !parents.contains(&kind) {
            parents.push(kind);
        }
    }
    let shape = parents[0].recipe_shape();
    if parents.iter().any(|parent| parent.recipe_shape() != shape) {
        return Err("parent смешивает сеточных и кулинарных крафтеров".to_string());
    }

    let result_kind = ItemKind::from_id(&raw.result.item)
        .ok_or_else(|| format!("неизвестный предмет результата: {}", raw.result.item))?;
    if raw.result.count == 0 {
        return Err("количество результата должно быть больше нуля".to_string());
    }
    let result_tag = parse_tag(raw.result.tag.as_ref())?;

    // Требуемые инструменты: известные предметы, не больше слотов стола.
    if raw.tools.len() > 4 {
        return Err("больше четырёх требуемых инструментов".to_string());
    }
    let mut tools = Vec::with_capacity(raw.tools.len());
    for tool in &raw.tools {
        let kind = ItemKind::from_id(tool)
            .ok_or_else(|| format!("неизвестный инструмент: {tool}"))?;
        tools.push(kind);
    }
    if shape != RecipeShape::Grid && !tools.is_empty() {
        return Err("рецепт этого вида не поддерживает tools".to_string());
    }

    let body = match shape {
        RecipeShape::Cooking => parse_cooking_body(&raw)?,
        RecipeShape::Grid => parse_grid_body(&raw)?,
        RecipeShape::Casting => parse_casting_body(&raw)?,
        RecipeShape::ManualProcessing => parse_manual_processing_body(&raw)?,
    };
    let cost = build_cost(&body);

    let mut seen_knowledge = std::collections::HashSet::new();
    for id in &raw.knowledge {
        if id.trim().is_empty() {
            return Err("пустой id в knowledge".to_string());
        }
        if !seen_knowledge.insert(id.as_str()) {
            return Err(format!("повтор знания в knowledge: {id}"));
        }
    }

    Ok(CraftRecipe {
        id: raw.id,
        parents,
        body,
        result: ItemStack {
            kind: result_kind,
            tag: result_tag,
            count: raw.result.count,
        },
        tools,
        cost,
        knowledge: raw.knowledge,
    })
}

/// Тело кулинарного рецепта: ровно один `input`, без сетки и `shapeless`.
fn parse_cooking_body(raw: &RawRecipe) -> Result<RecipeBody, String> {
    if raw.shapeless {
        return Err("у кулинарного рецепта не должно быть shapeless".to_string());
    }
    if !raw.grid.is_empty() {
        return Err("у кулинарного рецепта не должно быть grid".to_string());
    }
    if raw.ingredients.is_some() {
        return Err("у кулинарного рецепта не должно быть ingredients".to_string());
    }
    let input = raw
        .input
        .as_ref()
        .ok_or_else(|| "у кулинарного рецепта нет input".to_string())?;
    let kind = ItemKind::from_id(&input.item)
        .ok_or_else(|| format!("неизвестный входной предмет: {}", input.item))?;
    if input.count == 0 {
        return Err(format!("нулевое количество входа: {}", input.item));
    }
    let tag = parse_tag(input.tag.as_ref())?;
    Ok(RecipeBody::Cooking { input: (kind, tag, input.count) })
}

/// Тело литейного рецепта: сырая руда (`input`) и обожжённая форма (`mold`).
fn parse_casting_body(raw: &RawRecipe) -> Result<RecipeBody, String> {
    if raw.shapeless || !raw.grid.is_empty() || raw.ingredients.is_some() {
        return Err("у литейного рецепта не должно быть сетки".to_string());
    }
    if raw.material.is_some() || !raw.pattern.is_empty() {
        return Err("у литейного рецепта не должно быть material/pattern".to_string());
    }
    let input = raw
        .input
        .as_ref()
        .ok_or_else(|| "у литейного рецепта нет input".to_string())?;
    let kind = ItemKind::from_id(&input.item)
        .ok_or_else(|| format!("неизвестная руда литейного рецепта: {}", input.item))?;
    if !kind.is_raw_ore() {
        return Err(format!("вход литейного рецепта не сырая руда: {}", input.item));
    }
    if input.count == 0 {
        return Err(format!("нулевое количество входа: {}", input.item));
    }
    let tag = parse_tag(input.tag.as_ref())?;
    let mold_id = raw
        .mold
        .as_deref()
        .ok_or_else(|| "у литейного рецепта нет mold".to_string())?;
    let mold = ItemKind::from_id(mold_id)
        .ok_or_else(|| format!("неизвестная форма литейного рецепта: {mold_id}"))?;
    if !mold.is_fired_mold() {
        return Err(format!("форма литейного рецепта не обожжена: {mold_id}"));
    }
    Ok(RecipeBody::Casting {
        input: (kind, tag, input.count),
        mold,
    })
}

/// Тело ручной формовки: материал и узор 5×5.
fn parse_manual_processing_body(raw: &RawRecipe) -> Result<RecipeBody, String> {
    if raw.shapeless
        || !raw.grid.is_empty()
        || raw.ingredients.is_some()
        || raw.input.is_some()
        || raw.mold.is_some()
    {
        return Err("у формовки не должно быть сетки, input или mold".to_string());
    }
    let material_id = raw
        .material
        .as_deref()
        .ok_or_else(|| "у формовки нет material".to_string())?;
    let material = ManualProcessingMaterial::from_id(material_id)
        .ok_or_else(|| format!("неизвестный материал формовки: {material_id}"))?;
    if raw.pattern.len() != 5 || raw.pattern.iter().any(|row| row.len() != 5) {
        return Err("узор формовки должен быть сеткой 5×5".to_string());
    }
    let mut pattern = [false; 25];
    for (y, row) in raw.pattern.iter().enumerate() {
        for (x, &touched) in row.iter().enumerate() {
            pattern[y * 5 + x] = touched;
        }
    }
    Ok(RecipeBody::ManualProcessing { material, pattern })
}

/// Тело сеточного рецепта: shaped (карта символов + grid) или shapeless.
fn parse_grid_body(raw: &RawRecipe) -> Result<RecipeBody, String> {
    if raw.input.is_some() {
        return Err("у сеточного рецепта не должно быть input".to_string());
    }
    if raw.mold.is_some() || raw.material.is_some() || !raw.pattern.is_empty() {
        return Err("у сеточного рецепта не должно быть mold/material/pattern".to_string());
    }
    if raw.shapeless {
        if !raw.grid.is_empty() {
            return Err("у shapeless-рецепта не должно быть grid".to_string());
        }
        let Some(RawIngredients::List(list)) = raw.ingredients.as_ref() else {
            return Err("у shapeless-рецепта ingredients должен быть массивом входов".to_string());
        };
        if list.is_empty() {
            return Err("у бесформенного рецепта нет ингредиентов".to_string());
        }
        let mut ingredients = Vec::with_capacity(list.len());
        for ingredient in list {
            let kind = ItemKind::from_id(&ingredient.item)
                .ok_or_else(|| format!("неизвестный ингредиент: {}", ingredient.item))?;
            if ingredient.count == 0 {
                return Err(format!("нулевое количество ингредиента: {}", ingredient.item));
            }
            let tag = parse_tag(ingredient.tag.as_ref())?;
            add_cost(&mut ingredients, kind, tag, ingredient.count);
        }
        if ingredients.len() > GRID_SLOTS {
            return Err("у бесформенного рецепта больше девяти разных ингредиентов".to_string());
        }
        ingredients.sort_by_key(ingredient_sort_key);
        return Ok(RecipeBody::Shapeless(ingredients));
    }

    let Some(RawIngredients::Keyed(keys)) = raw.ingredients.as_ref() else {
        return Err("у shaped-рецепта ingredients должен быть объектом «символ → предмет»".to_string());
    };
    if keys.is_empty() {
        return Err("у shaped-рецепта пустая карта ingredients".to_string());
    }
    let mut resolved: BTreeMap<&str, (ItemKind, Option<ItemTag>)> = BTreeMap::new();
    for (symbol, item) in keys {
        if symbol.is_empty() {
            return Err("пустой символ в ingredients".to_string());
        }
        let (kind, tag) = match item {
            RawItemRef::Id(id) => {
                let kind = ItemKind::from_id(id)
                    .ok_or_else(|| format!("неизвестный ингредиент формы: {id}"))?;
                (kind, None)
            }
            RawItemRef::Detailed(object) => {
                let kind = ItemKind::from_id(&object.item)
                    .ok_or_else(|| format!("неизвестный ингредиент формы: {}", object.item))?;
                (kind, parse_tag(object.tag.as_ref())?)
            }
        };
        resolved.insert(symbol.as_str(), (kind, tag));
    }
    let pattern = parse_pattern(&raw.grid, &resolved)?;
    Ok(RecipeBody::Shaped(pattern))
}

/// Проверяет сетку 3×3, разворачивает символы в вид+тег и обрезает
/// форму по занятым клеткам.
fn parse_pattern(
    grid: &[Vec<Option<String>>],
    keys: &BTreeMap<&str, (ItemKind, Option<ItemTag>)>,
) -> Result<ShapedPattern, String> {
    if grid.len() != 3 || grid.iter().any(|row| row.len() != 3) {
        return Err("форма рецепта должна быть сеткой 3×3".to_string());
    }
    let mut cells: [Option<(ItemKind, Option<ItemTag>)>; GRID_SLOTS] = [None; GRID_SLOTS];
    let mut left = 3;
    let mut top = 3;
    let mut right = 0;
    let mut bottom = 0;
    let mut any = false;

    for (y, row) in grid.iter().enumerate() {
        for (x, cell) in row.iter().enumerate() {
            let Some(symbol) = cell else { continue };
            let Some(&item) = keys.get(symbol.as_str()) else {
                return Err(format!("символ '{symbol}' не описан в ingredients"));
            };
            cells[y * 3 + x] = Some(item);
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
            any = true;
        }
    }
    if !any {
        return Err("пустая форма рецепта".to_string());
    }

    let width = right - left + 1;
    let height = bottom - top + 1;
    let mut trimmed = Vec::with_capacity(width * height);
    for y in top..=bottom {
        for x in left..=right {
            trimmed.push(cells[y * 3 + x]);
        }
    }

    Ok(ShapedPattern { width, height, cells: trimmed })
}
