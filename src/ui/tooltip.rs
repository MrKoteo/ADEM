//! Тултипы предметов: всплывающее название при наведении на слот
//! инвентаря, клетку крафта или слот хотбара, в котором лежит предмет.
//! Под названием — характеристики предмета (урон, питательность,
//! скорость атаки), собранные и отформатированные при старте.
//!
//! Названия предметов — строки локализации `item.<id>.name`.
//! Отсутствующий ключ оставляет технический id предмета.

use bevy::picking::hover::Hovered;
use bevy::picking::Pickable;
use bevy::prelude::*;

use crate::app::localization::Localization;
use crate::app::state::{GameMode, GameState};
use crate::simulation::armor::protection_of;
use crate::simulation::containers;
use crate::simulation::crops::CropKind;
use crate::simulation::items::{
    HAND_ATTACK, ItemClass, ItemKind, ItemStack, SlotRef, ToolClass, ITEM_KIND_COUNT,
};
use crate::simulation::knowledge::{KnowledgeCatalog, KnowledgeSet};
use crate::simulation::time::TICKS_PER_SEC;
use crate::ui::UiFont;
use crate::ui::bottom_panel::{self, PanelAction};
use crate::ui::creative::{CreativeTile, CreativeUi};
use crate::ui::inspector::{
    BuildingInspectorSlot, BuildingInspectorUi, InspectorRoot, InspectorSlot, InspectorUi,
    top_window_at,
};
use crate::ui::crucible::{CrucibleSlot, CrucibleUi};
use crate::ui::inventory::{
    CraftBookRes, CraftResultSlot, CraftSlot, CraftingUi, InvSlot, InventoryUi, InventoryWindowSlot,
};
use crate::ui::manual_processing::{ManualOutputSlot, ManualProcessingUi};
use crate::ui::stations::{SlotIndex, StationPlayerSlot, StationSlot, StationUi};
use crate::ui::style;

pub struct TooltipPlugin;

impl Plugin for TooltipPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ItemNames>()
            .init_resource::<ItemTooltipStats>()
            .add_systems(Startup, (load_item_names, build_item_tooltip_stats))
            .add_systems(
                Update,
                (update_item_names, update_item_tooltip_stats, update_tooltip).chain(),
            );
    }
}

/// Названия предметов, разложенные по дискриминанту `ItemKind`: вместо
/// поиска в `HashMap` по строковому id на каждый кадр/тултип — прямой
/// индекс массива. `lowercase` — те же названия в нижнем регистре для
/// поиска в творческом меню: `to_lowercase` на каждый ввод/кадр по 91
/// предмету был лишней работой в UI-потоке.
#[derive(Resource, Default)]
pub struct ItemNames {
    names: Vec<Option<String>>,
    lowercase: Vec<Option<String>>,
}

impl ItemNames {
    /// Собирает названия из текущей локализации.
    fn from_localization(localization: &Localization) -> Self {
        let mut names = ItemNames {
            names: vec![None; ITEM_KIND_COUNT],
            lowercase: vec![None; ITEM_KIND_COUNT],
        };
        let mut loaded = 0;
        for kind in ItemKind::ALL {
            let key = format!("item.{}.name", kind.id());
            if let Some(name) = localization.optional(&key) {
                names.lowercase[kind as usize] = Some(name.to_lowercase());
                names.names[kind as usize] = Some(name.to_string());
                loaded += 1;
            }
        }
        debug!("Загружено названий предметов: {loaded}");
        names
    }

    /// Название предмета. Нет записи в файле — технический id, чтобы
    /// новый предмет не оставался безымянным до правки данных.
    /// Возвращается заимствование: тултипы не аллоцируют строку на каждое
    /// наведение (текст копируется только при фактической смене названия).
    pub fn name(&self, kind: ItemKind) -> &str {
        self.names
            .get(kind as usize)
            .and_then(|name| name.as_deref())
            .unwrap_or_else(|| kind.id())
    }

    /// Название в нижнем регистре (кэш для поиска творческого меню).
    pub fn lower_name(&self, kind: ItemKind) -> &str {
        self.lowercase
            .get(kind as usize)
            .and_then(|name| name.as_deref())
            .unwrap_or_else(|| kind.id())
    }
}

/// Готовая строка характеристики: текст и цвет. Строки собираются при
/// старте, чтобы тултип не форматировал числа и не подбирал цвета при
/// каждом наведении.
struct StatLine {
    text: String,
    color: Color,
}

/// Характеристики одного вида предмета в порядке отображения.
#[derive(Default)]
struct ItemStats {
    lines: Vec<StatLine>,
}

/// Кэш расширенных тултипов по дискриминанту `ItemKind`: прямой индекс
/// массива вместо вычисления урона/питательности/скорости на кадр.
#[derive(Resource, Default)]
struct ItemTooltipStats {
    items: Vec<ItemStats>,
}

impl ItemTooltipStats {
    /// Строки характеристик предмета; пустой срез — показывать нечего.
    fn lines(&self, kind: ItemKind) -> &[StatLine] {
        self.items
            .get(kind as usize)
            .map(|stats| stats.lines.as_slice())
            .unwrap_or(&[])
    }

    /// Считает характеристики всех видов. Урон и питательность берутся
    /// из каталога; скорость атаки — из кулдауна оружия, у инструмента
    /// без своих `weapon_stats` — из удара рукой.
    fn generate(loc: &Localization) -> Self {
        let mut items = Vec::with_capacity(ITEM_KIND_COUNT);
        for (index, kind) in ItemKind::ALL.into_iter().enumerate() {
            debug_assert_eq!(kind as usize, index, "порядок ItemKind::ALL");
            let weapon = kind.weapon_stats();
            let mut lines = Vec::with_capacity(4);
            if let Some(weapon) = weapon {
                let damage = format!("{:.1}", weapon.damage);
                lines.push(StatLine {
                    text: loc.format("ui.tooltip_damage.text", &[&damage]),
                    color: style::STAT_DAMAGE,
                });
            }
            if matches!(kind.class(), ItemClass::Armor(_)) {
                let armor = format!("{:.1}", protection_of(kind));
                lines.push(StatLine {
                    text: loc.format("ui.tooltip_armor.text", &[&armor]),
                    color: style::STAT_ARMOR,
                });
            }
            let food = kind.food_value();
            if food > 0.0 {
                let food = format!("{:.1}", food);
                lines.push(StatLine {
                    text: loc.format("ui.tooltip_food.text", &[&food]),
                    color: style::STAT_FOOD,
                });
            }
            if kind
                .tool_class()
                .is_some_and(|class| class != ToolClass::GeoProspecting)
            {
                let efficiency = format!("{:.1}", kind.tool_efficiency());
                lines.push(StatLine {
                    text: loc.format("ui.tooltip_efficiency.text", &[&efficiency]),
                    color: style::PURPLE,
                });
                let cooldown = weapon
                    .map_or(HAND_ATTACK.cooldown_ticks, |stats| stats.cooldown_ticks);
                let per_second = TICKS_PER_SEC as f32 / cooldown as f32;
                let per_second = format!("{:.1}", per_second);
                lines.push(StatLine {
                    text: loc.format("ui.tooltip_attack_speed.text", &[&per_second]),
                    color: style::STAT_ATTACK_SPEED,
                });
            }
            items.push(ItemStats { lines });
        }
        Self { items }
    }
}

/// Заполняет кэш один раз при старте.
fn load_item_names(mut names: ResMut<ItemNames>, loc: Res<Localization>) {
    *names = ItemNames::from_localization(&loc);
}

fn update_item_names(
    mut names: ResMut<ItemNames>,
    loc: Res<Localization>,
    mut last_language: Local<Option<String>>,
) {
    if last_language.as_deref() == Some(loc.language()) {
        return;
    }
    *last_language = Some(loc.language().to_string());
    *names = ItemNames::from_localization(&loc);
}

fn build_item_tooltip_stats(mut cache: ResMut<ItemTooltipStats>, loc: Res<Localization>) {
    *cache = ItemTooltipStats::generate(&loc);
}

fn update_item_tooltip_stats(
    mut cache: ResMut<ItemTooltipStats>,
    loc: Res<Localization>,
    mut last_language: Local<Option<String>>,
) {
    if last_language.as_deref() == Some(loc.language()) {
        return;
    }
    *last_language = Some(loc.language().to_string());
    *cache = ItemTooltipStats::generate(&loc);
}

/// Что показать в тултипе: предмет с характеристиками или служебную
/// подпись (кнопка панели, роль пустого слота станции). `LockedItem` —
/// результат крафта, рецепт которого заблокирован знаниями; набор хранит
/// только недостающие индексы и служит ключом перестройки тултипа.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TooltipTarget {
    Text(&'static str),
    Item(ItemStack),
    LockedItem(ItemStack, KnowledgeSet),
}

/// Маркер узла тултипа и его текущее содержимое: пересборка дочерних
/// узлов идёт только при смене наведённого предмета, не каждый кадр.
#[derive(Component)]
struct TooltipNode(TooltipTarget);

/// Смещение тултипа от курсора, px (право-низ, как подсказка у курсора).
pub(crate) const TOOLTIP_OFFSET: f32 = 16.0;

/// Показывает тултип над слотом с предметом. Кадр без наведённого слота с
/// предметом — тултипа нет. Перетаскивание стека скрывает тултип: под
/// курсором «виртуальная рука», а не содержимое слота.
fn update_tooltip(
    mut commands: Commands,
    windows: Query<&Window>,
    state: Res<GameState>,
    inv: Res<InventoryUi>,
    craft: Res<CraftingUi>,
    book: Res<CraftBookRes>,
    (station, inspector, building, creative, crucible, manual): (
        Res<StationUi>,
        Res<InspectorUi>,
        Res<BuildingInspectorUi>,
        Res<CreativeUi>,
        Res<CrucibleUi>,
        Res<ManualProcessingUi>,
    ),
    inspector_roots: Query<(&InspectorRoot, &ComputedNode, &UiGlobalTransform)>,
    (names, stats, localization, font): (
        Res<ItemNames>,
        Res<ItemTooltipStats>,
        Res<Localization>,
        Res<UiFont>,
    ),
    inv_slots: Query<(&InvSlot, Has<InventoryWindowSlot>, &Hovered)>,
    craft_slots: Query<(&CraftSlot, &Hovered)>,
    result_slots: Query<&Hovered, With<CraftResultSlot>>,
    // Слоты всех окон и кнопки панели редактора одним параметром-кортежем:
    // у систем Bevy предел в 16 параметров.
    (
        creative_tiles,
        station_slots,
        station_player_slots,
        inspector_slots,
        building_slots,
        panel_buttons,
        crucible_slots,
        manual_output,
    ): (
        Query<(&CreativeTile, &Hovered)>,
        Query<(&StationSlot, &Hovered)>,
        Query<(&StationPlayerSlot, &SlotIndex, &Hovered)>,
        Query<(&InspectorSlot, &Hovered)>,
        Query<(&BuildingInspectorSlot, &Hovered)>,
        Query<(&PanelAction, &Hovered)>,
        Query<(&CrucibleSlot, &Hovered)>,
        Query<&Hovered, With<ManualOutputSlot>>,
    ),
    mut tooltips: Query<(Entity, &mut Node, &TooltipNode, Option<&Children>)>,
) {
    // Модальные меню поверх всего (деревья, пауза): тултип слота под ними
    // вылезал бы поверх полноэкранного фона — спрайтов под курсором там
    // нет и показывать нечего.
    if state.active_menu.is_some() {
        for (entity, _, _, _) in &mut tooltips {
            commands.entity(entity).despawn();
        }
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        for (entity, _, _, _) in &mut tooltips {
            commands.entity(entity).despawn();
        }
        return;
    };
    let top_inspector_id =
        top_window_at(&inspector, cursor, window, &inspector_roots).map(|(id, _)| id);
    let target = hovered_tooltip(
        &state,
        &inv,
        &craft,
        &book,
        state.controlled_mind(),
        &station,
        &inspector,
        top_inspector_id,
        &building,
        &creative,
        &crucible,
        &manual,
        &inv_slots,
        &craft_slots,
        &result_slots,
        &creative_tiles,
        &station_slots,
        &building_slots,
        &inspector_slots,
        &station_player_slots,
        &panel_buttons,
        &crucible_slots,
        &manual_output,
    );

    let Some(target) = target else {
        for (entity, _, _, _) in &mut tooltips {
            commands.entity(entity).despawn();
        }
        return;
    };

    let left = cursor.x + TOOLTIP_OFFSET;
    let top = cursor.y + TOOLTIP_OFFSET;
    let catalog = state.world.as_ref().map(|world| &world.knowledge);
    let Some((entity, mut node, current, children)) = tooltips.iter_mut().next() else {
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(left),
                    top: Val::Px(top),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    padding: UiRect::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(style::BACKGROUND),
                BorderColor::all(style::BORDER),
                // Тултип следует за курсором и не должен перехватывать
                // наведение/клики у слота под ним.
                Pickable::IGNORE,
                // Поверх панелей и модальных меню (творческое меню тоже
                // показывает тултипы своих плиток).
                GlobalZIndex(i32::MAX - 1),
                TooltipNode(target),
            ))
            .with_children(|tip| {
                spawn_tooltip_content(tip, target, &names, &stats, catalog, &font, &localization);
            });
        return;
    };

    // Тултип уже на экране: двигаем узел; содержимое меняется только
    // при переходе на другой предмет/подпись.
    node.left = Val::Px(left);
    node.top = Val::Px(top);
    if current.0 == target {
        return;
    }
    if let Some(children) = children {
        for child in children.iter() {
            commands.entity(child).despawn();
        }
    }
    commands
        .entity(entity)
        .insert(TooltipNode(target))
        .with_children(|tip| {
            spawn_tooltip_content(tip, target, &names, &stats, catalog, &font, &localization);
        });
}

/// Строит заголовок и строки характеристик. Все строки уже отформатированы
/// в ресурсе-кэше, поэтому здесь только копирование текста в узлы.
/// У заблокированного рецепта в конец добавляется красное предупреждение
/// и жёлтый список недостающих технологий.
fn spawn_tooltip_content(
    tip: &mut ChildSpawnerCommands,
    target: TooltipTarget,
    names: &ItemNames,
    stats: &ItemTooltipStats,
    catalog: Option<&KnowledgeCatalog>,
    font: &UiFont,
    loc: &Localization,
) {
    let title = match target {
        TooltipTarget::Text(key) => loc.get(key),
        TooltipTarget::Item(stack) | TooltipTarget::LockedItem(stack, _) => names.name(stack.kind),
    };
    let (lines, stack, locked) = match target {
        TooltipTarget::Text(_) => (&[][..], None, None),
        TooltipTarget::Item(stack) => (stats.lines(stack.kind), Some(stack), None),
        TooltipTarget::LockedItem(stack, missing) => {
            (stats.lines(stack.kind), Some(stack), Some(missing))
        }
    };
    let plantable = stack.and_then(|stack| {
        CropKind::from_seed_item(stack.kind, stack.tag).map(|crop| {
            if stack.kind == ItemKind::Seeds {
                let key = format!("crop.{}.name", crop.id());
                loc.get(&key).to_owned()
            } else {
                loc.get("ui.tooltip_plantable.text").to_owned()
            }
        })
    });
    tip.spawn((
        Text::new(title),
        TextFont {
            font: font.0.clone().into(),
            font_size: 14.0.into(),
            ..default()
        },
        TextColor(style::TEXT),
    ));
    if !lines.is_empty() || plantable.is_some() {
        spawn_tooltip_separator(tip);
        for line in lines {
            tip.spawn((
                Text::new(line.text.clone()),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 13.0.into(),
                    ..default()
                },
                TextColor(line.color),
            ));
        }
        if let Some(text) = plantable {
            tip.spawn((
                Text::new(text),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 13.0.into(),
                    ..default()
                },
                TextColor(style::PLANTABLE),
            ));
        }
    }
    let Some(missing) = locked else {
        return;
    };
    spawn_tooltip_separator(tip);
    tip.spawn((
        Text::new(loc.get("ui.tooltip_locked.text")),
        TextFont {
            font: font.0.clone().into(),
            font_size: 13.0.into(),
            ..default()
        },
        TextColor(style::RED),
    ));
    let Some(catalog) = catalog else {
        return;
    };
    let mut required = String::new();
    missing.for_each(|index| {
        let Some(info) = catalog.get(index) else {
            return;
        };
        if !required.is_empty() {
            required.push_str(", ");
        }
        required.push_str(&info.name);
    });
    if required.is_empty() {
        return;
    }
    // Название требования — жёлтым, подпись «Требуется:» — красным.
    tip.spawn(Node {
        flex_direction: FlexDirection::Row,
        column_gap: Val::Px(4.0),
        ..default()
    })
    .with_children(|row| {
        row.spawn((
            Text::new(loc.get("ui.tooltip_requires.text")),
            TextFont {
                font: font.0.clone().into(),
                font_size: 13.0.into(),
                ..default()
            },
            TextColor(style::RED),
        ));
        row.spawn((
            Text::new(required),
            TextFont {
                font: font.0.clone().into(),
                font_size: 13.0.into(),
                ..default()
            },
            TextColor(style::YELLOW),
        ));
    });
}

/// Тонкая линия-разделитель на всю ширину тултипа.
fn spawn_tooltip_separator(tip: &mut ChildSpawnerCommands) {
    tip.spawn((
        Node {
            width: Val::Percent(100.0),
            height: Val::Px(1.0),
            ..default()
        },
        BackgroundColor(style::BORDER),
    ));
}

/// Цель тултипа под курсором, если такая есть.
fn hovered_tooltip(
    state: &GameState,
    inv: &InventoryUi,
    craft: &CraftingUi,
    book: &CraftBookRes,
    mind: Option<&crate::simulation::entities::HumanMind>,
    station: &StationUi,
    inspector: &InspectorUi,
    top_inspector_id: Option<u64>,
    building: &BuildingInspectorUi,
    creative: &CreativeUi,
    crucible: &CrucibleUi,
    manual: &ManualProcessingUi,
    inv_slots: &Query<(&InvSlot, Has<InventoryWindowSlot>, &Hovered)>,
    craft_slots: &Query<(&CraftSlot, &Hovered)>,
    result_slots: &Query<&Hovered, With<CraftResultSlot>>,
    creative_tiles: &Query<(&CreativeTile, &Hovered)>,
    station_slots: &Query<(&StationSlot, &Hovered)>,
    building_slots: &Query<(&BuildingInspectorSlot, &Hovered)>,
    inspector_slots: &Query<(&InspectorSlot, &Hovered)>,
    station_player_slots: &Query<(&StationPlayerSlot, &SlotIndex, &Hovered)>,
    panel_buttons: &Query<(&PanelAction, &Hovered)>,
    crucible_slots: &Query<(&CrucibleSlot, &Hovered)>,
    manual_output: &Query<&Hovered, With<ManualOutputSlot>>,
) -> Option<TooltipTarget> {
    if inv.drag.is_some()
        || station.drag.is_some()
        || crucible.drag.is_some()
        || crucible.window_drag.is_some()
        || manual.window_drag.is_some()
        || building.is_dragging()
        || inspector.is_dragging()
        || creative.is_dragging()
    {
        return None;
    }
    // Ховер берётся из Bevy picking (`Hovered`): слоты и кнопки уже носят
    // этот компонент, и он обновляется движком.

    // Нижняя панель редактора: названия категорий, инструментов и линз.
    // Панель живёт в наблюдателе (в режиме игрока она скрыта), тултип
    // не нужен поверх модальных меню.
    if state.mode == GameMode::Observer  &&  state.active_menu.is_none()
        && let Some((action, _)) = panel_buttons.iter().find(|(_, hovered)| hovered.get())
    {
        // Над кнопкой панели показывается только её название (у плиток
        // времени названия нет — они подписаны сами).
        return bottom_panel::panel_action_tooltip(action).map(TooltipTarget::Text);
    }

    // Окно инспектора (верхнее под курсором): слот показывает название
    // предмета из инвентаря своего существа. Слоты перекрытого нижнего
    // окна игнорируются.
    if let Some(id) = top_inspector_id {
        let (slot, _) = inspector_slots
            .iter()
            .find(|(slot, hovered)| slot.owner == id && hovered.get())?;
        let slot_ref = slot.slot_ref();
        if let Some(stack) = state
            .world
            .as_ref()
            .and_then(|world| world.entities.get(id))
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.inventory.get(slot_ref))
        {
            return Some(TooltipTarget::Item(stack));
        }
        return None;
    }

    // Окна инспектора построек: слот показывает предмет из контейнера,
    // пустой слот печи/костра — подсказку роли.
    if let Some((slot, _)) = building_slots
        .iter()
        .find(|(_, hovered)| hovered.get())
        && let Some(world) = state.world.as_ref()
        && let Some(kind) = world.object_at(slot.pos).map(|object| object.kind)
    {
        let stack = containers::container_at(world, slot.pos).and_then(|c| c.get(slot.index));
        return Some(match stack {
            Some(stack) => TooltipTarget::Item(stack),
            None => TooltipTarget::Text(slot_hint_key(kind, slot.index)?),
        });
    }

    // Творческое меню: плитка показывает название своего предмета.
    if creative.is_open()
        && let Some((tile, _)) = creative_tiles.iter().find(|(_, hovered)| hovered.get())
    {
        return Some(TooltipTarget::Item(tile.stack));
    }
    if state.active_menu.is_some() {
        return None;
    }

    // Окно станции: пустой слот показывает роль («Топливо», «Только уголь»).
    if station.open {
        if let Some(kind) = station.kind
            && let Some((slot, _)) = station_slots
                .iter()
                .find(|(_, hovered)| hovered.get())
        {
            let stack = state
                .world
                .as_ref()
                .and_then(|world| containers::container_at(world, station.pos?))
                .and_then(|container| container.get(slot.index));
            return Some(match stack {
                Some(stack) => TooltipTarget::Item(stack),
                None => TooltipTarget::Text(slot_hint_key(kind, slot.index)?),
            });
        }
        if let Some((slot, _)) = craft_slots
            .iter()
            .find(|(_, hovered)| hovered.get())
            && let Some(stack) = craft.slots.get(slot.index).copied().flatten()
        {
            return Some(TooltipTarget::Item(stack));
        }
        if let Some((_, index, _)) = station_player_slots
            .iter()
            .find(|(_, _, hovered)| hovered.get())
            && let Some(stack) = mind.and_then(|m| m.inventory.items.get(index.0).copied().flatten())
        {
            return Some(TooltipTarget::Item(stack));
        }
        return None;
    }

    if crucible.open
        && let Some((slot, _)) = crucible_slots
            .iter()
            .find(|(_, hovered)| hovered.get())
    {
        let p = mind?;
        let ui_slot = crucible.slot?;
        let stack = p.inventory.items.get(ui_slot).copied().flatten()?;
        let stored = stack.storage()?.get(slot.index)?;
        return Some(TooltipTarget::Item(stored.to_stack()));
    }

    if manual.open && manual_output.iter().any(|hovered| hovered.get()) {
        let material = manual.material?;
        let recipe = book
            .0
            .manual_processing_recipe(material, &manual.cells)?;
        return Some(TooltipTarget::Item(recipe.result));
    }

    let p = mind?;

    // Слот результата крафта: название подобранного рецепта. Если знаний
    // не хватает — в тултип добавляется предупреждение.
    if inv.open  &&  result_slots.iter().any(|hovered| hovered.get())
        && let Some(recipe) = book.0.matching_recipe(&craft.slots)
    {
        if let Some(world) = state.world.as_ref() {
            let missing = recipe.missing_knowledge(&p.knowledge, &world.knowledge);
            if !missing.is_empty() {
                return Some(TooltipTarget::LockedItem(recipe.result, missing));
            }
        }
        return Some(TooltipTarget::Item(recipe.result));
    }

    // Клетки крафта (окно инвентаря открыто, иначе клеток не существует).
    if inv.open
        && let Some(stack) = craft_slots
            .iter()
            .find(|(_, hovered)| hovered.get())
            .and_then(|(slot, _)| craft.slots.get(slot.index).copied().flatten())
    {
        return Some(TooltipTarget::Item(stack));
    }

    // Слоты инвентаря и хотбара (оба носят InvSlot). Слоты окна живут,
    // только пока окно открыто; хотбар виден в режиме игрока — скрытый
    // (Display::None) хотбар picking не подсвечивает.
    for (slot, window_slot, hovered) in inv_slots {
        if !hovered.get() {
            continue;
        }
        let visible = if window_slot { inv.open } else { state.mode == GameMode::Player };
        if !visible {
            continue;
        }
        let stack = p.inventory.get(SlotRef {
            area: slot.area,
            index: slot.index,
        })?;
        return Some(TooltipTarget::Item(stack));
    }
    None
}

/// Ключ локализации подсказки пустого слота станции.
fn slot_hint_key(kind: crate::simulation::objects::ObjectKind, slot: usize) -> Option<&'static str> {
    use crate::simulation::objects::{BuildingKind, ObjectKind};
    let ObjectKind::Building(kind) = kind else {
        return None;
    };
    match kind {
        BuildingKind::Furnace => match slot {
            containers::FURNACE_INPUT => Some("ui.hint_furnace_input.text"),
            containers::FURNACE_FUEL => Some("ui.hint_fuel.text"),
            containers::FURNACE_OUTPUT => Some("ui.hint_output.text"),
            s if containers::FURNACE_WASTE.contains(&s) => Some("ui.ash.text"),
            _ => None,
        },
        BuildingKind::Foundry => match slot {
            containers::FOUNDRY_CRUCIBLE => Some("ui.hint_crucible.text"),
            containers::FOUNDRY_MOLD => Some("ui.hint_mold.text"),
            s if containers::FOUNDRY_FUEL.contains(&s) => Some("ui.hint_foundry_fuel.text"),
            containers::FOUNDRY_OUTPUT => Some("ui.hint_output.text"),
            s if containers::FOUNDRY_WASTE.contains(&s) => Some("ui.ash.text"),
            _ => None,
        },
        BuildingKind::Campfire => match slot {
            containers::CAMPFIRE_INPUT => Some("ui.hint_campfire_input.text"),
            containers::CAMPFIRE_OUTPUT => Some("ui.hint_output.text"),
            _ => None,
        },
        _ => None,
    }
}
