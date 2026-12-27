//! Тесты крафта: разбор и сопоставление рецептов (shaped/shapeless),
//! списывание ингредиентов, загрузка JSON из `data/crafts`.

/// Разбор формы: рецепты обрезаются по занятым клеткам и совпадают
/// в любом месте сетки, а количество в клетке не важно.
#[test]
fn shaped_recipe_matches_trimmed_pattern_anywhere() {
    use crate::simulation::crafts::{parse_recipe, GRID_SLOTS};
    use crate::simulation::items::ItemKind;
    use crate::simulation::ItemStack;

    let recipe = parse_recipe(
        r#"{
            "id": "pair_of_sticks",
            "parent": "manual",
            "ingredients": { "S": "stick" },
            "grid": [
                ["S", null, null],
                ["S", null, null],
                [null, null, null]
            ],
            "result": { "item": "stick", "count": 2 }
        }"#,
    )
    .expect("рецепт должен разбираться");
    assert!(!recipe.is_shapeless());
    let pattern = recipe.pattern().unwrap();
    assert_eq!((pattern.width, pattern.height), (1, 2));

    let stack = |kind| Some(ItemStack { kind, tag: None, count: 2 });
    // Пустая сетка не должна вызывать переполнение при поиске границ.
    assert!(!recipe.matches(&[None; GRID_SLOTS]));
    let mut grid: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    // Вертикальная пара в средней колонке: форма найдена со сдвигом.
    grid[4] = stack(ItemKind::Stick);
    grid[7] = stack(ItemKind::Stick);
    assert!(recipe.matches(&grid));

    // Горизонтальная пара — другая форма.
    let mut wrong: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    wrong[4] = stack(ItemKind::Stick);
    wrong[5] = stack(ItemKind::Stick);
    assert!(!recipe.matches(&wrong));
}

/// Бесформенный рецепт совпадает по точным количествам, а не по форме;
/// после крафта списывается ровно указанное число ингредиентов.
#[test]
fn shapeless_recipe_matches_counts_and_consumes() {
    use crate::simulation::crafts::{parse_recipe, GRID_SLOTS};
    use crate::simulation::items::ItemKind;
    use crate::simulation::ItemStack;

    let recipe = parse_recipe(
        r#"{
            "id": "plant_fiber_test",
            "parent": "manual",
            "shapeless": true,
            "ingredients": [{ "item": "grass_bunch", "count": 2 }],
            "result": { "item": "plant_fiber", "count": 1 }
        }"#,
    )
    .expect("рецепт должен разбираться");
    assert!(recipe.is_shapeless());

    let grass = |count| Some(ItemStack { kind: ItemKind::GrassBunch, tag: None, count });
    let mut grid: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    grid[0] = grass(1);
    grid[8] = grass(1);
    assert!(recipe.matches(&grid));

    // Три пучка — уже не тот набор.
    grid[8] = grass(2);
    assert!(!recipe.matches(&grid));

    // Ровно два пучка в одном стеке — совпадает и списывает оба.
    let mut stacked: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    stacked[3] = grass(2);
    assert!(recipe.matches(&stacked));
    recipe.consume(&mut stacked);
    assert_eq!(stacked[3], None);
}

/// Массовый крафт считает ингредиенты и в сетке, и в инвентаре: двух
/// пучков травы в сетке и четырёх в инвентаре хватает на три волокна.
#[test]
fn bulk_craft_uses_grid_and_inventory_ingredients() {
    use crate::simulation::crafts::{parse_recipe, GRID_SLOTS};
    use crate::simulation::items::{Inventory, ItemKind};
    use crate::simulation::ItemStack;

    let recipe = parse_recipe(
        r#"{
            "id": "fiber_bulk",
            "parent": "manual",
            "shapeless": true,
            "ingredients": [{ "item": "grass_bunch", "count": 2 }],
            "result": { "item": "plant_fiber", "count": 1 }
        }"#,
    )
    .expect("рецепт должен разбираться");

    let mut grid: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    grid[0] = Some(ItemStack { kind: ItemKind::GrassBunch, tag: None, count: 2 });
    let mut inventory = Inventory::default();
    inventory.add(ItemKind::GrassBunch, 4);

    assert_eq!(recipe.max_crafts(&grid, &inventory), 3);
    for _ in 0..3 {
        assert!(recipe.try_craft_one(&mut grid, &mut inventory));
    }
    assert_eq!(inventory.count_of(ItemKind::PlantFiber), 3);
    assert_eq!(inventory.count_of(ItemKind::GrassBunch), 0);
    assert!(grid.iter().all(Option::is_none));
    assert!(!recipe.try_craft_one(&mut grid, &mut inventory));
}

/// Максимум крафта ограничен местом под результат: при полностью занятом
/// инвентаре не крафтится ничего, а сетка не тратится.
#[test]
fn bulk_craft_respects_inventory_space() {
    use crate::simulation::crafts::{parse_recipe, GRID_SLOTS};
    use crate::simulation::items::{Inventory, ItemKind, MISC_SLOTS};
    use crate::simulation::ItemStack;

    let recipe = parse_recipe(
        r#"{
            "id": "arrow_bulk",
            "parent": "manual",
            "shapeless": true,
            "ingredients": [{ "item": "stick", "count": 1 }],
            "result": { "item": "arrow", "count": 1 }
        }"#,
    )
    .expect("рецепт должен разбираться");

    let mut grid: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    grid[0] = Some(ItemStack { kind: ItemKind::Stick, tag: None, count: 1 });
    let mut inventory = Inventory::default();
    for slot in &mut inventory.items {
        *slot = Some(ItemStack { kind: ItemKind::Arrow, tag: None, count: ItemKind::Arrow.max_stack() });
    }
    assert_eq!(inventory.items.len(), MISC_SLOTS);

    assert_eq!(recipe.max_crafts(&grid, &inventory), 0);
    assert!(!recipe.try_craft_one(&mut grid, &mut inventory));
    assert_eq!(grid[0], Some(ItemStack { kind: ItemKind::Stick, tag: None, count: 1 }));

    // Один arrow можно доложить — ровно один крафт.
    inventory.items[0].as_mut().unwrap().count -= 1;
    assert_eq!(recipe.max_crafts(&grid, &inventory), 1);
    assert!(recipe.try_craft_one(&mut grid, &mut inventory));
    assert_eq!(grid[0], None);
}

// Все рецепты из `data/crafts` читаются без ошибок: `parent` определяет
// группу, папки совпадают с `parent`, рецепты с инструментами (кузнечный
// стол) читаются, общие рецепты костра и печи не дублируются, отдельные
// рецепты костра загружаются из своей папки.
// #[test]


/// Связка палок: 8 палок → связка и обратно, оба рецепта ручные.
#[test]
fn stick_bundle_recipe_is_bidirectional() {
    use crate::simulation::crafts::{CraftBook, GRID_SLOTS};
    use crate::simulation::items::{Inventory, ItemKind};
    use crate::simulation::ItemStack;

    let load = CraftBook::load_dir("data/crafts");
    assert!(load.errors.is_empty(), "ошибки рецептов: {:?}", load.errors);
    let book = load.book;

    let mut grid: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    grid[0] = Some(ItemStack { kind: ItemKind::Stick, tag: None, count: 8 });
    let pack = book.matching_recipe(&grid).expect("8 палок должны давать связку");
    assert_eq!(pack.result, ItemStack { kind: ItemKind::StickBundle, tag: None, count: 1 });

    let mut inventory = Inventory::default();
    assert!(pack.try_craft_one(&mut grid, &mut inventory));
    assert_eq!(inventory.count_of(ItemKind::StickBundle), 1);

    grid[0] = Some(ItemStack { kind: ItemKind::StickBundle, tag: None, count: 1 });
    let unpack = book.matching_recipe(&grid).expect("связка должна развязываться");
    assert_eq!(unpack.result, ItemStack { kind: ItemKind::Stick, tag: None, count: 8 });

    let mut inventory = Inventory::default();
    assert!(unpack.try_craft_one(&mut grid, &mut inventory));
    assert_eq!(inventory.count_of(ItemKind::Stick), 8);
    assert_eq!(inventory.count_of(ItemKind::StickBundle), 0);
}

/// `parent` принимает строку и массив; кулинарная схема использует `input`.
#[test]
fn parent_accepts_one_or_many_and_cooking_schema() {
    use crate::simulation::crafts::{CrafterKind, parse_recipe};
    use crate::simulation::items::ItemKind;

    let single = parse_recipe(
        r#"{
            "id": "apple_baked",
            "parent": "furnace",
            "input": { "item": "apple", "count": 1 },
            "result": { "item": "apple_baked", "count": 1 }
        }"#,
    )
    .expect("одиночный parent должен разбираться");
    assert_eq!(single.parents, vec![CrafterKind::Furnace]);
    assert_eq!(single.cooking_input(), Some((ItemKind::Apple, None, 1)));

    let shared = parse_recipe(
        r#"{
            "id": "apple_baked",
            "parent": ["campfire", "furnace"],
            "input": { "item": "apple", "count": 1 },
            "result": { "item": "apple_baked", "count": 1 }
        }"#,
    )
    .expect("массив parent должен разбираться");
    assert_eq!(
        shared.parents,
        vec![CrafterKind::Campfire, CrafterKind::Furnace]
    );
}

/// Символы `grid` разворачиваются в `ItemKind`; неизвестный символ — ошибка.
#[test]
fn shaped_recipe_resolves_symbols() {
    use crate::simulation::crafts::parse_recipe;
    use crate::simulation::items::ItemKind;

    let recipe = parse_recipe(
        r#"{
            "id": "symbols",
            "parent": "manual",
            "ingredients": { "0": "rock", "A": "stick" },
            "grid": [
                ["0", "A", null],
                [null, "0", null],
                [null, null, null]
            ],
            "result": { "item": "primal_axe", "count": 1 }
        }"#,
    )
    .expect("символы должны разбираться");
    let pattern = recipe.pattern().expect("это shaped-рецепт");
    assert_eq!(
        pattern.cells,
        vec![
            Some((ItemKind::Rock, None)),
            Some((ItemKind::Stick, None)),
            None,
            Some((ItemKind::Rock, None)),
        ]
    );

    let error = parse_recipe(
        r#"{
            "id": "bad_symbol",
            "parent": "manual",
            "ingredients": { "0": "rock" },
            "grid": [
                ["Z", null, null],
                [null, null, null],
                [null, null, null]
            ],
            "result": { "item": "primal_axe", "count": 1 }
        }"#,
    )
    .expect_err("неизвестный символ должен давать ошибку");
    assert!(error.contains("символ"), "неожиданная ошибка: {error}");
}

/// Схемы сетки и готовки не смешиваются, `parent` проверяется.
#[test]
fn recipe_schema_mismatches_are_errors() {
    use crate::simulation::crafts::parse_recipe;

    let unknown_parent = parse_recipe(
        r#"{
            "id": "x",
            "parent": "microwave",
            "input": { "item": "apple", "count": 1 },
            "result": { "item": "apple_baked", "count": 1 }
        }"#,
    )
    .expect_err("неизвестный крафтер должен давать ошибку");
    assert!(unknown_parent.contains("крафтер"));

    let cooking_with_grid = parse_recipe(
        r#"{
            "id": "x",
            "parent": "furnace",
            "grid": [["apple", null, null], [null, null, null], [null, null, null]],
            "result": { "item": "apple_baked", "count": 1 }
        }"#,
    )
    .expect_err("grid у готовки должен давать ошибку");
    assert!(cooking_with_grid.contains("grid"));

    let mixed_parents = parse_recipe(
        r#"{
            "id": "x",
            "parent": ["manual", "furnace"],
            "input": { "item": "apple", "count": 1 },
            "result": { "item": "apple_baked", "count": 1 }
        }"#,
    )
    .expect_err("смешение схем должно давать ошибку");
    assert!(mixed_parents.contains("смешивает"));
}

/// Мастерская наследует ручные рецепты, кузнечный стол — нет.
#[test]
fn crafting_table_inherits_manual_but_smithing_does_not() {
    use crate::simulation::crafts::{CraftBook, CrafterKind, GRID_SLOTS};
    use crate::simulation::items::ItemKind;
    use crate::simulation::ItemStack;

    let load = CraftBook::load_dir("data/crafts");
    assert!(load.errors.is_empty(), "ошибки рецептов: {:?}", load.errors);
    let book = load.book;

    let mut grid: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    grid[0] = Some(ItemStack { kind: ItemKind::Stick, tag: None, count: 8 });
    assert!(
        book.matching_recipe_for(
            CrafterKind::Workshop.recipe_chain(),
            &grid,
            &[],
        )
        .is_some(),
        "мастерская должена видеть ручную связку палок"
    );
    assert!(
        book.matching_recipe_for(
            CrafterKind::SmithingTable.recipe_chain(),
            &grid,
            &[],
        )
        .is_none(),
        "кузнечный стол не должен видеть ручные рецепты"
    );
}

/// Общий рецепт еды проиндексирован у костра и печи одинаково.
#[test]
fn shared_food_recipe_is_visible_in_both_cookers() {
    use crate::simulation::crafts::{CraftBook, CrafterKind};
    use crate::simulation::items::ItemKind;

    let load = CraftBook::load_dir("data/crafts");
    assert!(load.errors.is_empty(), "ошибки рецептов: {:?}", load.errors);
    let book = load.book;

    let campfire = book
        .cooking_recipe(CrafterKind::Campfire, ItemKind::Apple, None)
        .expect("костёр должен жарить яблоко");
    let furnace = book
        .cooking_recipe(CrafterKind::Furnace, ItemKind::Apple, None)
        .expect("печь должна печь яблоко");
    assert_eq!(campfire.result, furnace.result);
    assert_eq!(campfire.id, furnace.id);
    assert!(book.cooking_recipe(CrafterKind::Manual, ItemKind::Apple, None).is_none());

    let torch = book
        .cooking_recipe(CrafterKind::Campfire, ItemKind::Stick, None)
        .expect("костёр должен превращать палку в факел");
    assert_eq!(torch.result.kind, ItemKind::Torch);
    assert_eq!(torch.result.count, 1);
    assert!(book.cooking_recipe(CrafterKind::Furnace, ItemKind::Stick, None).is_none());
}

/// Раскладка «папка не из parent» — предупреждение, но рецепт загружается.
#[test]
fn folder_mismatch_warns_but_recipe_loads() {
    use crate::simulation::crafts::{CraftBook, CrafterKind};
    use crate::simulation::items::ItemKind;
    use std::fs;

    let dir = std::env::temp_dir().join(format!("adem_crafts_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let folder = dir.join("furnace");
    fs::create_dir_all(&folder).expect("временная папка");
    fs::write(
        folder.join("apple.json"),
        r#"{
            "id": "mismatched",
            "parent": "campfire",
            "input": { "item": "apple", "count": 1 },
            "result": { "item": "apple_baked", "count": 1 }
        }"#,
    )
    .expect("временный рецепт");

    let load = CraftBook::load_dir(dir.to_str().unwrap());
    assert!(load.errors.is_empty(), "ошибки: {:?}", load.errors);
    assert_eq!(load.warnings.len(), 1, "ожидалось предупреждение о папке");
    assert_eq!(load.book.recipes.len(), 1);
    assert!(
        load.book
            .cooking_recipe(CrafterKind::Campfire, ItemKind::Apple, None)
            .is_some()
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Тег ингредиента участвует в матчинге и расходуется: разные культуры
/// универсальных семян не взаимозаменяемы, результат сохраняет тег.
#[test]
fn tagged_ingredient_requires_matching_tag() {
    use crate::simulation::crafts::{GRID_SLOTS, parse_recipe};
    use crate::simulation::crops::CropKind;
    use crate::simulation::items::{Inventory, ItemKind, ItemStack, ItemTag};

    let recipe = parse_recipe(
        r#"{
            "id": "tagged_seeds_pack",
            "parent": "manual",
            "ingredients": { "S": { "item": "seeds", "tag": { "crop": "wheat" } } },
            "grid": [
                ["S", null, null],
                [null, null, null],
                [null, null, null]
            ],
            "result": { "item": "seeds", "tag": { "crop": "wheat" }, "count": 2 }
        }"#,
    )
    .expect("рецепт с тегами должен разбираться");
    let wheat_tag = Some(ItemTag::for_crop(CropKind::Wheat));
    let beet_tag = Some(ItemTag::for_crop(CropKind::Beetroot));
    let mut grid: [Option<ItemStack>; GRID_SLOTS] = [None; GRID_SLOTS];
    grid[0] = Some(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 2));
    assert!(recipe.matches(&grid));
    assert_eq!(recipe.cost(), &[(ItemKind::Seeds, wheat_tag, 1)]);

    // Другая культура и безымянные семена не подходят.
    grid[0] = Some(ItemStack::tagged(ItemKind::Seeds, beet_tag, 2));
    assert!(!recipe.matches(&grid));
    grid[0] = Some(ItemStack::new(ItemKind::Seeds, 2));
    assert!(!recipe.matches(&grid));

    // Забирает ровно тегированный ингредиент и кладёт тегированный результат;
    // сетка добирается из инвентаря обратно до шаблона.
    let mut inventory = Inventory::default();
    grid[0] = Some(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 2));
    assert!(recipe.try_craft_one(&mut grid, &mut inventory));
    assert_eq!(
        grid[0],
        Some(ItemStack::tagged(ItemKind::Seeds, wheat_tag, 2))
    );
    assert_eq!(inventory.count_of_tagged(ItemKind::Seeds, wheat_tag), 1);
    assert_eq!(inventory.count_of(ItemKind::Seeds), 0);
}

/// Тег в JSON: пустой объект — всё равно отсутствие тега, неизвестная
/// культура и лишние поля — ошибка загрузки рецепта.
#[test]
fn tag_json_normalizes_empty_and_rejects_bad_fields() {
    use crate::simulation::crafts::parse_recipe;
    use crate::simulation::items::ItemKind;

    let empty_tag = parse_recipe(
        r#"{
            "id": "empty_tag",
            "parent": "manual",
            "shapeless": true,
            "ingredients": [ { "item": "seeds", "tag": {} } ],
            "result": { "item": "apple", "tag": {}, "count": 1 }
        }"#,
    )
    .expect("пустой тег допустим и равен отсутствию тега");
    assert_eq!(empty_tag.cost(), &[(ItemKind::Seeds, None, 1)]);
    assert!(!empty_tag.result.has_tag());

    let bad_crop = parse_recipe(
        r#"{
            "id": "bad_crop",
            "parent": "manual",
            "shapeless": true,
            "ingredients": [ { "item": "seeds", "tag": { "crop": "rice" } } ],
            "result": { "item": "apple", "count": 1 }
        }"#,
    )
    .expect_err("неизвестная культура должна быть ошибкой");
    assert!(bad_crop.contains("культура"), "неожиданная ошибка: {bad_crop}");

    let bad_field = parse_recipe(
        r#"{
            "id": "bad_field",
            "parent": "manual",
            "shapeless": true,
            "ingredients": [ { "item": "seeds", "tag": { "color": "red" } } ],
            "result": { "item": "apple", "count": 1 }
        }"#,
    )
    .expect_err("лишнее поле тега должно быть ошибкой");
    assert!(!bad_field.is_empty());
}

/// Ручная формовка и литейный рецепт разбираются из JSON: узор 5×5
/// сравнивается точно, форма литья должна быть обожжённой.
#[test]
fn manual_processing_and_casting_recipes_parse() {
    use crate::simulation::crafts::{ManualProcessingMaterial, parse_recipe};
    use crate::simulation::items::ItemKind;

    let processing = parse_recipe(
        r#"{
            "id": "pickaxe_head_mold_unfired",
            "parent": "manual_processing",
            "material": "clay",
            "pattern": [
                [false, false, false, false, false],
                [false, true, true, true, false],
                [true, false, false, false, true],
                [false, false, false, false, false],
                [false, false, false, false, false]
            ],
            "result": { "item": "pickaxe_head_mold_unfired", "count": 1 }
        }"#,
    )
    .expect("рецепт формовки должен разбираться");
    let (material, pattern) = processing.manual_processing_pattern().unwrap();
    assert_eq!(material, ManualProcessingMaterial::Clay);
    assert!(processing.manual_processing_matches(material, &pattern));
    let mut shifted = pattern;
    shifted.rotate_right(1);
    assert!(!processing.manual_processing_matches(material, &shifted));

    let casting = parse_recipe(
        r#"{
            "id": "pickaxe_head_copper",
            "parent": "foundry",
            "input": { "item": "raw_copper", "count": 10 },
            "mold": "pickaxe_head_mold_fired",
            "result": { "item": "pickaxe_head_copper", "count": 1 }
        }"#,
    )
    .expect("литейный рецепт должен разбираться");
    assert_eq!(
        casting.casting_input(),
        Some((ItemKind::RawCopper, None, 10))
    );
    assert_eq!(casting.casting_mold(), Some(ItemKind::MoldPickaxeHeadFired));

    let bad_mold = parse_recipe(
        r#"{
            "id": "bad_cast",
            "parent": "foundry",
            "input": { "item": "raw_copper", "count": 10 },
            "mold": "pickaxe_head_mold_unfired",
            "result": { "item": "pickaxe_head_copper", "count": 1 }
        }"#,
    )
    .expect_err("необожжённая форма не должна приниматься");
    assert!(bad_mold.contains("обожжена"));
}
