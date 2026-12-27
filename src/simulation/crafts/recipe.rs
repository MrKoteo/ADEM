//! Сопоставление рецепта с сеткой, стоимость, расход и крафт.

use super::*;

impl CraftRecipe {
    /// Сеточный ли рецепт (shaped/shapeless).
    pub fn is_grid(&self) -> bool {
        matches!(
            self.body,
            RecipeBody::Shaped(_) | RecipeBody::Shapeless(_)
        )
    }

    /// Бесформенный ли рецепт.
    #[cfg(test)] // потребитель — тесты
    pub fn is_shapeless(&self) -> bool {
        matches!(self.body, RecipeBody::Shapeless(_))
    }

    /// Форма рецепта (только для shaped).
    pub fn pattern(&self) -> Option<&ShapedPattern> {
        match &self.body {
            RecipeBody::Shaped(pattern) => Some(pattern),
            _ => None,
        }
    }

    /// Вход кулинарного рецепта (вид + тег + количество).
    pub fn cooking_input(&self) -> Option<(ItemKind, Option<ItemTag>, u32)> {
        match &self.body {
            RecipeBody::Cooking { input } => Some(*input),
            _ => None,
        }
    }

    /// Вход литейного рецепта (вид руды + тег + количество).
    pub fn casting_input(&self) -> Option<(ItemKind, Option<ItemTag>, u32)> {
        match &self.body {
            RecipeBody::Casting { input, .. } => Some(*input),
            _ => None,
        }
    }

    /// Обожжённая форма литейного рецепта.
    pub fn casting_mold(&self) -> Option<ItemKind> {
        match &self.body {
            RecipeBody::Casting { mold, .. } => Some(*mold),
            _ => None,
        }
    }

    /// Материал и узор рецепта ручной формовки.
    #[cfg(test)]
    pub fn manual_processing_pattern(
        &self,
    ) -> Option<(ManualProcessingMaterial, [bool; 25])> {
        match &self.body {
            RecipeBody::ManualProcessing { material, pattern } => {
                Some((*material, *pattern))
            }
            _ => None,
        }
    }

    /// Совпадает ли рецепт ручной формовки с материалом и узором.
    pub fn manual_processing_matches(
        &self,
        material: ManualProcessingMaterial,
        pattern: &[bool; 25],
    ) -> bool {
        match &self.body {
            RecipeBody::ManualProcessing {
                material: recipe_material,
                pattern: recipe_pattern,
            } => *recipe_material == material && recipe_pattern == pattern,
            _ => false,
        }
    }

    /// Подходит ли рецепт под сетку игрока.
    pub fn matches(&self, grid: &[Option<ItemStack>; GRID_SLOTS]) -> bool {
        match &self.body {
            RecipeBody::Shaped(_) => self.matches_shaped(grid),
            RecipeBody::Shapeless(_) => self.matches_shapeless(grid),
            RecipeBody::Cooking { .. }
            | RecipeBody::Casting { .. }
            | RecipeBody::ManualProcessing { .. } => false,
        }
    }

    /// Лежат ли все требуемые инструменты в слотах инструментов (набор,
    /// порядок не важен). Инструменты не расходуются.
    pub fn tools_satisfied(&self, held_tools: &[ItemKind]) -> bool {
        self.tools
            .iter()
            .all(|tool| held_tools.contains(tool))
    }

    /// Все ли требования знания выполнены. Неизвестный id считается
    /// невыполненным требованием (защита от опечаток в данных).
    pub fn knowledge_satisfied(
        &self,
        known: &KnowledgeSet,
        catalog: &KnowledgeCatalog,
    ) -> bool {
        self.knowledge.iter().all(|id| {
            catalog
                .index_of(id)
                .is_some_and(|index| known.has(index))
        })
    }
    /// Неизученные требования рецепта компактным набором индексов.
    /// Используется тултипом: по нему показываются только недостающие
    /// технологии и он же служит ключом перестройки тултипа.
    pub fn missing_knowledge(
        &self,
        known: &KnowledgeSet,
        catalog: &KnowledgeCatalog,
    ) -> KnowledgeSet {
        let mut missing = KnowledgeSet::new();
        for id in &self.knowledge {
            if let Some(index) = catalog.index_of(id) && !known.has(index) {
                missing.insert(index);
            }
        }
        missing
    }
    /// Стоимость рецепта без инструментов.
    pub fn cost(&self) -> &[(ItemKind, Option<ItemTag>, u32)] {
        &self.cost
    }

    /// Хватает ли ингредиентов и инструментов в инвентаре (без сетки).
    /// Нужно ИИ, который крафтит «в уме», а не через UI-сетку.
    pub fn can_craft_from_inventory(&self, inventory: &Inventory) -> bool {
        if !self.is_grid() || !self.tools.iter().all(|tool| inventory.count_of(*tool) > 0) {
            return false;
        }
        self.cost
            .iter()
            .all(|&(kind, tag, count)| inventory.count_of_tagged(kind, tag) >= count)
    }

    /// Крафт напрямую из инвентаря, без сетки 3×3. Используется ИИ.
    /// Возвращает false, если не хватает ингредиентов/инструментов или
    /// результат не помещается даже после расхода ингредиентов.
    pub fn try_craft_from_inventory(&self, inventory: &mut Inventory) -> bool {
        if !self.can_craft_from_inventory(inventory) {
            return false;
        }

        let mut probe = *inventory;
        for &(kind, tag, count) in &self.cost {
            if !probe.take_tagged(kind, tag, count) {
                return false;
            }
        }
        if probe.add_stack(self.result) != 0 {
            return false;
        }

        for &(kind, tag, count) in &self.cost {
            let _ = inventory.take_tagged(kind, tag, count);
        }
        let left = inventory.add_stack(self.result);
        debug_assert_eq!(left, 0, "проверка места должна гарантировать стак");
        true
    }

    /// Снимает ингредиенты с сетки после успешного крафта. Для формы —
    /// по одному предмету из каждой занятой клетки; для бесформенного —
    /// ровно столько, сколько указано в рецепте. Инструменты в сетке —
    /// помощники и не расходуются (см. `is_grid_tool`).
    pub fn consume(&self, grid: &mut [Option<ItemStack>; GRID_SLOTS]) {
        match &self.body {
            RecipeBody::Shapeless(ingredients) => {
                for &(kind, tag, count) in ingredients {
                    if is_grid_tool(kind) {
                        continue;
                    }
                    let mut left = count;
                    for cell in grid.iter_mut() {
                        if left == 0 {
                            break;
                        }
                        let Some(stack) = cell else { continue };
                        if stack.kind != kind || stack.tag != tag || is_grid_tool(stack.kind) {
                            continue;
                        }
                        let take = stack.count.min(left);
                        stack.count -= take;
                        left -= take;
                        if stack.count == 0 {
                            *cell = None;
                        }
                    }
                }
            }
            RecipeBody::Shaped(_) => {
                for cell in grid.iter_mut() {
                    let Some(stack) = cell else { continue };
                    if is_grid_tool(stack.kind) {
                        continue;
                    }
                    stack.count -= 1;
                    if stack.count == 0 {
                        *cell = None;
                    }
                }
            }
            RecipeBody::Cooking { .. }
            | RecipeBody::Casting { .. }
            | RecipeBody::ManualProcessing { .. } => {}
        }
    }

    /// Стоимость одного крафта по видам и тегам предметов. Для формы — по
    /// одному предмету с каждой занятой клетки, для бесформенного — количества
    /// из рецепта. Одинаковые вид+тег сложены при загрузке.
    fn ingredient_cost(&self) -> &[(ItemKind, Option<ItemTag>, u32)] {
        &self.cost
    }

    /// Сколько крафтов рецепта позволяет запас ингредиентов (сетка +
    /// инвентарь), без учёта места под результат.
    fn max_crafts_by_ingredients(
        &self,
        grid: &[Option<ItemStack>; GRID_SLOTS],
        inventory: &Inventory,
    ) -> u32 {
        let mut max = u32::MAX;
        for &(kind, tag, need) in self.ingredient_cost() {
            if need == 0 {
                continue;
            }
            let in_grid: u32 = grid
                .iter()
                .flatten()
                .filter(|stack| stack.kind == kind && stack.tag == tag)
                .map(|stack| stack.count)
                .sum();
            let available = in_grid + inventory.count_of_tagged(kind, tag);
            max = max.min(available / need);
        }
        // Пустой рецепт не должен давать бесконечность.
        if max == u32::MAX {
            0
        } else {
            max.min(MAX_BULK_CRAFTS)
        }
    }

    /// Максимум крафтов из текущей сетки с добором ингредиентов из
    /// инвентаря и с учётом места под результат. Считается прогоном на
    /// копиях сетки и инвентаря — так же, как крафт идёт по одному:
    /// ингредиенты из сетки, недостающее из инвентаря, результат в
    /// инвентарь. Ограничение по ингредиентам не даёт циклу стать
    /// бесконечным даже у рецепта, который не уменьшает число предметов.
    pub fn max_crafts(
        &self,
        grid: &[Option<ItemStack>; GRID_SLOTS],
        inventory: &Inventory,
    ) -> u32 {
        if !self.is_grid() {
            return 0;
        }
        let limit = self.max_crafts_by_ingredients(grid, inventory);
        let mut grid = *grid;
        let mut inventory = *inventory;
        let mut crafts = 0;
        while crafts < limit {
            if !self.try_craft_one(&mut grid, &mut inventory) {
                break;
            }
            crafts += 1;
        }
        crafts
    }

    /// Один крафт: списывает ингредиенты из сетки, добирает недостающее из
    /// инвентаря и кладёт результат в инвентарь. Сетка после крафта
    /// восстанавливается до прежней формы из инвентаря — иначе следующий
    /// крафт «не узнал» бы рецепт. `false` — ингредиентов или места нет;
    /// в этом случае ничего не меняется.
    pub fn try_craft_one(
        &self,
        grid: &mut [Option<ItemStack>; GRID_SLOTS],
        inventory: &mut Inventory,
    ) -> bool {
        if !self.is_grid() {
            return false;
        }
        let enough_ingredients = self.ingredient_cost().iter().all(|&(kind, tag, need)| {
            let in_grid: u32 = grid
                .iter()
                .flatten()
                .filter(|stack| stack.kind == kind && stack.tag == tag)
                .map(|stack| stack.count)
                .sum();
            in_grid + inventory.count_of_tagged(kind, tag) >= need
        });
        if !enough_ingredients {
            return false;
        }

        let template = *grid;
        self.consume(grid);
        // Результат проверяем после списания: ингредиенты могли освободить
        // слот. Не влез — возвращаем сетку в исходное состояние.
        if !inventory.can_fit_stack(self.result) {
            *grid = template;
            return false;
        }
        let left = inventory.add_stack(self.result);
        debug_assert_eq!(left, 0, "проверка can_fit должна гарантировать место");
        self.refill_grid(grid, inventory, &template);
        true
    }

    /// Добирает пустые/неполные клетки сетки до исходного шаблона из
    /// инвентаря. Шаблон — состояние сетки до крафта: форма и количества
    /// остаются прежними, расходуется ровно стоимость одного крафта.
    fn refill_grid(
        &self,
        grid: &mut [Option<ItemStack>; GRID_SLOTS],
        inventory: &mut Inventory,
        template: &[Option<ItemStack>; GRID_SLOTS],
    ) {
        for (cell, template_cell) in grid.iter_mut().zip(template.iter()) {
            let Some(template_stack) = *template_cell else {
                continue;
            };
            let current = cell.map_or(0, |stack| stack.count);
            let missing = template_stack.count.saturating_sub(current);
            if missing == 0 || !inventory.take_tagged(template_stack.kind, template_stack.tag, missing) {
                continue;
            }
            *cell = Some(ItemStack {
                kind: template_stack.kind,
                tag: template_stack.tag,
                count: current + missing,
            });
        }
    }

    /// Бесформенное совпадение: одинаковый набор видов и количеств.
    /// Списки ингредиентов слиты и отсортированы при загрузке, поэтому
    /// проверка не аллоцирует (идёт каждый кадр из UI).
    fn matches_shapeless(&self, grid: &[Option<ItemStack>; GRID_SLOTS]) -> bool {
        let RecipeBody::Shapeless(ingredients) = &self.body else {
            return false;
        };
        if ingredients.is_empty() || ingredients.len() > GRID_SLOTS {
            return false;
        }
        let mut actual = [0u32; GRID_SLOTS];
        for stack in grid.iter().flatten() {
            let Some(index) = ingredients
                .iter()
                .position(|(kind, tag, _)| *kind == stack.kind && *tag == stack.tag)
            else {
                return false;
            };
            actual[index] += stack.count;
        }
        ingredients
            .iter()
            .enumerate()
            .all(|(index, &(_, _, need))| actual[index] == need)
    }

    /// Совпадение по форме: та же обрезанная ширина/высота и те же виды
    /// в клетках. Количество в клетке не важно — тратится по одному.
    fn matches_shaped(&self, grid: &[Option<ItemStack>; GRID_SLOTS]) -> bool {
        let Some(pattern) = self.pattern() else {
            return false;
        };
        let Some((left, top, width, height)) = occupied_bounds(grid) else {
            return false;
        };
        if width != pattern.width || height != pattern.height {
            return false;
        }
        for row in 0..height {
            for col in 0..width {
                let index = (top + row) * 3 + left + col;
                let cell = grid[index].map(|stack| (stack.kind, stack.tag));
                let want = pattern.cells[row * width + col];
                if cell != want {
                    return false;
                }
            }
        }
        true
    }
}

/// Инструмент в сетке крафта — «помощник»: он нужен рецепту, но при
/// крафте не расходуется (иначе топор или молоток исчезал бы после
/// первого же предмета). Результат-инструмент правилом не затрагивается:
/// расходуется только содержимое клеток.
fn is_grid_tool(kind: ItemKind) -> bool {
    kind.tool_class().is_some()
}

/// Ключ сортировки ингредиентов: вид, затем тег (культура или конец).
pub(super) fn ingredient_sort_key(ingredient: &(ItemKind, Option<ItemTag>, u32)) -> (u8, u8) {
    let (kind, tag, _) = *ingredient;
    let crop = tag
        .and_then(|tag| tag.crop)
        .map_or(u8::MAX, |crop| crop as u8);
    (kind as u8, crop)
}

/// Складывает стоимость одного ингредиента в список «вид+тег → количество».
pub(super) fn add_cost(
    cost: &mut Vec<(ItemKind, Option<ItemTag>, u32)>,
    kind: ItemKind,
    tag: Option<ItemTag>,
    count: u32,
) {
    match cost
        .iter_mut()
        .find(|(existing_kind, existing_tag, _)| *existing_kind == kind && *existing_tag == tag)
    {
        Some((_, _, total)) => *total += count,
        None => cost.push((kind, tag, count)),
    }
}

/// Стоимость одного крафта по телу рецепта (считается при загрузке).
/// Инструменты в сетке — помощники и не расходуются, поэтому в стоимость
/// не входят: иначе один топор ограничивал бы массовый крафт одним разом.
pub(super) fn build_cost(body: &RecipeBody) -> Vec<(ItemKind, Option<ItemTag>, u32)> {
    let mut cost = Vec::new();
    match body {
        RecipeBody::Shaped(pattern) => {
            for &(kind, tag) in pattern.cells.iter().flatten() {
                if is_grid_tool(kind) {
                    continue;
                }
                add_cost(&mut cost, kind, tag, 1);
            }
        }
        RecipeBody::Shapeless(ingredients) => {
            for &(kind, tag, count) in ingredients {
                if is_grid_tool(kind) {
                    continue;
                }
                add_cost(&mut cost, kind, tag, count);
            }
        }
        RecipeBody::Cooking { input } | RecipeBody::Casting { input, .. } => {
            add_cost(&mut cost, input.0, input.1, input.2)
        }
        RecipeBody::ManualProcessing { .. } => {}
    }
    cost.sort_by_key(ingredient_sort_key);
    cost
}

/// Границы занятых клеток сетки: `(left, top, width, height)`.
fn occupied_bounds(grid: &[Option<ItemStack>; GRID_SLOTS]) -> Option<(usize, usize, usize, usize)> {
    let mut left = 3;
    let mut top = 3;
    let mut right = 0;
    let mut bottom = 0;
    let mut any = false;
    for (index, cell) in grid.iter().enumerate() {
        if cell.is_none() {
            continue;
        }
        any = true;
        let (x, y) = (index % 3, index / 3);
        left = left.min(x);
        top = top.min(y);
        right = right.max(x);
        bottom = bottom.max(y);
    }
    // Пустая сетка: границы не определены. Проверка обязана быть до вычисления `right - left` — при пустой сетке right < left.
    if !any {
        return None;
    }
    Some((left, top, right - left + 1, bottom - top + 1))
}
