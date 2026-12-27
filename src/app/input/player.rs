//! Ввод режима игрока (захваченного существа): захват по F1, движение,
//! ЛКМ (добыча/бой/ломание построек/лук/копьё), ПКМ (станции, посев,
//! подбор, сбор плодов, еда, рыбалка), выброс и бросок предметов.

use bevy::camera::Camera2d;
use bevy::input::mouse::MouseButton;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::ui_widgets::TextInput;

use crate::app::settings::{ControlAction, Settings};
use crate::app::state::{ClockRes, CommandQueueRes, GameMode, GameState, HEIGHT_BRUSH_STEP, HeightTool, MenuKind};
use crate::app::input::{PlayerInput, WeaponFx, WeaponFxKind, move_dir, player_grid_dir};
use crate::rendering::{EntitySpriteVisuals, TextureAtlases};
use crate::simulation::actions;
use crate::simulation::commands::Command;
use crate::simulation::crafts::ManualProcessingMaterial;
use crate::simulation::crops::CropKind;
use crate::simulation::items::ItemKind;
use crate::simulation::mine;
use crate::simulation::objects::{BuildingKind, ObjectKind};
use crate::simulation::prospecting;
use crate::simulation::{EntityKind, TILE_SIZE, TilePos, TileType, ToolClass};
use crate::ui::crucible::CrucibleUi;
use crate::ui::manual_processing::ManualProcessingUi;
use crate::ui::mine_menu::MineUi;
use crate::ui::UiFont;
use crate::ui::inventory::{InventoryRoot, InventoryUi};
use crate::ui::pause_menu::BindingCapture;
use crate::ui::{BlocksWorldInput, UiDragBlockers, cursor_over_ui, text_input_focused};

use super::helpers::{cursor_world_pos, cursor_world_position, cursor_world_tile, entity_at};

/// Сколько секунд ЛКМ нужно удержать с копьём, чтобы отпускание бросило
/// его, а не укололо. Меньше удержания — удар в ближнем бою.
const SPEAR_THROW_HOLD_SECS: f32 = 0.5;

/// Минимальный интервал повторной добычи при зажатой ЛКМ, секунды реального
/// времени (не игрового: ускорение мира не должно превращать удержание
/// в очередь команд).
const INTERACT_REPEAT_SECS: f32 = 0.5;

/// Состояние удержания кнопки в режиме игрока: время до следующей добычи.
#[derive(Default)]
pub(crate) struct HarvestHold {
    cooldown: f32,
}

impl HarvestHold {
    pub(crate) fn reset(&mut self) {
        self.cooldown = 0.0;
    }
    /// Запускает кулдаун после первого действия (нажатия).
    pub(crate) fn start(&mut self) {
        self.cooldown = INTERACT_REPEAT_SECS;
    }
    /// Тикает кулдаун; `true` — пора повторять действие.
    pub(crate) fn ready_after(&mut self, delta_secs: f32) -> bool {
        self.cooldown -= delta_secs;
        if self.cooldown > 0.0 {
            return false;
        }
        self.cooldown = INTERACT_REPEAT_SECS - (-self.cooldown).rem_euclid(INTERACT_REPEAT_SECS);
        true
    }
}

/// F1 — захват существа под курсором / отпускание.
///
/// По целевому формату отдельного игрока в мире нет: управление передаётся
/// существу. Захват без сущности под курсором — no-op.
pub(crate) fn toggle_player_mode(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window>,
    mut state: ResMut<GameState>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    capture: Res<BindingCapture>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
    atlases: Option<Res<TextureAtlases>>,
    visuals: Res<EntitySpriteVisuals>,
) {
    if !keys.just_pressed(KeyCode::F1) {
        return;
    }
    // Пока фокус в текстовом поле, идёт захват бинда или открыт пауз-меню, смена режима отключена.
    if capture.0.is_some() || text_input_focused(&focus, &text_inputs) {
        return;
    }
    if state.active_menu == Some(MenuKind::Pause) {
        return;
    }

    match state.mode {
        GameMode::Player => {
            // Отпускание: сброс FSM-ходьбы, иначе освобождённое существо
            // продолжило бы путь к устаревшей точке (цель осталась с
            // момента захвата, а существо ушло далеко).
            if let Some(entity) = state.controlled_entity_mut() {
                entity.reset_fsm_motion();
            }
            state.set_controlled(None);
        }
        GameMode::Observer => {
            let Ok(window) = windows.single() else {
                return;
            };
            if cursor_over_ui(window, &blockers) {
                return;
            }
            let Some(world) = state.world.as_ref() else {
                return;
            };
            let Some(atlases) = atlases.as_deref() else {
                return;
            };
            let Some(id) = entity_at(world, window, &cameras, atlases, &visuals) else {
                return;
            };
            state.set_controlled(Some(id));
            // Захват перехватывает управление: сброс в стояние. Иначе
            // спрайт анимировал бы FSM-путь, которым существо больше не
            // идёт, а захваченный лежащим оставался бы лежащим до ввода.
            if let Some(entity) = state.controlled_entity_mut() {
                entity.reset_fsm_motion();
            }
        }
    }
}

/// Бинды движения — направление игрока. Пока фокус в текстовом поле
/// или открыто модальное меню (пауза, деревья, творческое), движение
/// замирает: набор цифр и навигация в меню не должны двигать существо.
pub(crate) fn player_move_input(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    state: Res<GameState>,
    mut input: ResMut<PlayerInput>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
) {
    let dir = if state.mode != GameMode::Player
        || text_input_focused(&focus, &text_inputs)
        || state.active_menu.is_some()
    {
        (0.0, 0.0)
    } else {
        player_grid_dir(move_dir(&keys, &settings))
    };
    // Ресурс — состояние направления: пишем только при изменении.
    if input.dir != dir {
        input.dir = dir;
    }
}

/// ЛКМ по карте.
///
/// Наблюдатель с выбранным инструментом — размещение: по нажатию и затем
/// при каждой смене тайла под курсором, пока ЛКМ зажата (спам по одному
/// месту без движения мыши исключён). Режим игрока — зависит от предмета
/// в руке: лук стреляет по нажатию (добычи нет), копьё на коротком
/// нажатии бьёт, а на отпускании после удержания бросается в тайл под
/// курсором; остальное — удар/добыча: сразу по нажатию, затем повтор
/// каждые `INTERACT_REPEAT_SECS`. Неразумное захваченное (волк) — только
/// укус по курсору с тем же автоповтором (`Command::PlayerBite`): ломать
/// и добывать он не умеет. Бой и кулдауны считаются в симуляции;
/// след взмаха — косметика, сообщение уходит и на промахе. Публичная для
/// порядка `apply_commands` в главном плагине.
pub(crate) fn world_click_input(
    mouse: Res<ButtonInput<MouseButton>>,
    (keys, mine_ui): (Res<ButtonInput<KeyCode>>, Res<MineUi>),
    time: Res<Time>,
    windows: Query<&Window>,
    state: Res<GameState>,
    clock: Res<ClockRes>,
    mut queue: ResMut<CommandQueueRes>,
    mut fx: MessageWriter<WeaponFx>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    ui_drag: UiDragBlockers,
    mut drag: Local<Option<TilePos>>,
    mut hold: Local<HarvestHold>,
    mut spear_hold: Local<Option<f32>>,
    // Тик, с которого снова можно показывать анимацию выпада (в игровых
    // тиках: на паузе лимитер замирает вместе с миром).
    mut thrust_fx_ready_tick: Local<u64>,
) {
    // Перетаскивание в UI блокирует ввод изменений в мир.
    if ui_drag.is_dragging() {
        hold.reset();
        *drag = None;
        *spear_hold = None;
        return;
    }
    // Наблюдатель: инструменты «бога».
    if state.mode == GameMode::Observer {
        hold.reset();
        if !mouse.pressed(MouseButton::Left) {
            *drag = None;
            return;
        }
        let Ok(window) = windows.single() else {
            return;
        };
        let Some(world) = state.world.as_ref() else {
            return;
        };
        if cursor_over_ui(window, &blockers) {
            *drag = None;
            return;
        }
        let Some(tool) = state.selected_tool else {
            *drag = None;
            return;
        };
        let Some(tile) = cursor_world_tile(window, &cameras, Some(world)) else {
            return;
        };
        // Ставим по нажатию и при смене тайла под курсором.
        if *drag == Some(tile) {
            return;
        }
        let command = match tool {
            crate::app::state::Tool::Tile(kind) => Command::SetTerrain { pos: tile, kind },
            crate::app::state::Tool::Object(kind) => Command::SetObject {
                pos: tile,
                object: Some(super::editor::placed_object(kind)),
            },
            crate::app::state::Tool::Building(kind) => Command::SetObject {
                pos: tile,
                object: Some(crate::simulation::objects::WorldObject::building(kind)),
            },
            crate::app::state::Tool::Entity(kind) => Command::SpawnEntity { kind, pos: tile },
            crate::app::state::Tool::Height(tool) => match tool {
                HeightTool::Raise => Command::AddHeight {
                    pos: tile,
                    delta: HEIGHT_BRUSH_STEP,
                },
                HeightTool::Lower => Command::AddHeight {
                    pos: tile,
                    delta: -HEIGHT_BRUSH_STEP,
                },
                HeightTool::Smooth => Command::SmoothHeight { pos: tile },
            },
        };
        queue.0.push(command);
        *drag = Some(tile);
        return;
    }

    // Режим игрока: на паузе мир не тикает — и действие невозможно, как и
    // всё, что является частью симуляции. Таймеры удержания сбрасываются:
    // после снятия паузы зажатая ЛКМ начинает цикл заново, а не даёт
    // внеочередную добычу по устаревшему кулдауну.
    if state.paused {
        *spear_hold = None;
        hold.reset();
        return;
    }
    if state
        .controlled_entity()
        .is_some_and(|entity| entity.sleeping)
    {
        *spear_hold = None;
        *drag = None;
        hold.reset();
        return;
    }
    let Some(world) = state.world.as_ref() else {
        hold.reset();
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    if cursor_over_ui(window, &blockers) {
        *spear_hold = None;
        *drag = None;
        return;
    }
    let Some(p) = state.controlled_entity() else {
        return;
    };
    let attack_ready = p.mind.as_ref().map_or(u64::MAX, |m| m.attack_ready_tick);
    let held = p.mind.as_ref().and_then(|m| m.selected_item());
    let actor = p.id;
    let (actor_pos_x, actor_pos_y) = (p.pos.x, p.pos.y);
    let pressed = mouse.pressed(MouseButton::Left);
    let just_pressed = mouse.just_pressed(MouseButton::Left);
    let just_released = mouse.just_released(MouseButton::Left);

    // Внутри шахты ЛКМ занята шахтой: выбор секции (Ctrl+LMB), прокопка
    // туннеля в режиме постройки (ЛКМ по жёлтому кандидату) или добыча из
    // выбранной секции с автоповтором.
    if let Some(inside_mine) = mine::inside_mine(world, actor) {
        if !pressed {
            hold.reset();
            return;
        }
        if let Some(tile) = cursor_world_tile(window, &cameras, Some(world)) {
            super::mine::handle_inside_mine_click(
                world,
                inside_mine,
                tile,
                &keys,
                mine_ui.placing_tunnel,
                pressed,
                just_pressed,
                time.delta_secs(),
                &mut hold,
                &mut queue,
            );
        }
        return;
    }

    // Неразумное захваченное существо: ЛКМ — видовое действие по курсору
    // с автоповтором зажатия. Волк кусает (`PlayerBite`), кролик ест
    // траву (`PlayerGraze`). Ломать постройки и добывать они не умеют,
    // поэтому ветки ниже (ломание, лук, копьё, добыча) им недоступны.
    if !p.kind.is_sentient() {
        if !pressed {
            hold.reset();
            return;
        }
        let Some(tile) = cursor_world_tile(window, &cameras, Some(world)) else {
            return;
        };
        let action = |tile: TilePos| match p.kind {
            EntityKind::Rabbit => Command::PlayerGraze { pos: tile },
            _ => Command::PlayerBite { pos: tile },
        };
        if just_pressed {
            queue.0.push(action(tile));
            hold.start();
            return;
        }
        if hold.ready_after(time.delta_secs()) {
            queue.0.push(action(tile));
        }
        return;
    }

    // Удочка: заброс — ПКМ (`player_pickup_input`). ЛКМ с удочкой ничего
    // не делает: не бьёт, не ломает постройки и не добывает, поэтому
    // ветка стоит до ломания построек и ударов.
    if held.and_then(|item| item.tool_class()) == Some(ToolClass::FishingRod) {
        hold.reset();
        *spear_hold = None;
        return;
    }
    // Без нажатия и отпускания ЛКМ в режиме игрока делать нечего.
    if !pressed && !just_released {
        hold.reset();
        *spear_hold = None;
        return;
    }
    let Some(tile) = cursor_world_tile(window, &cameras, Some(world)) else {
        return;
    };
    let origin = Vec2::new(actor_pos_x * TILE_SIZE, actor_pos_y * TILE_SIZE);

    // Постройка под курсором — зажатие ЛКМ ломает её (любым предметом):
    // команда уходит каждый кадр зажатия, тики непрерывности и разрушение
    // считает симуляция. Обычная добыча и удары оружием на тайле постройки
    // недоступны — ЛКМ занята ломанием.
    if world.object_at(tile).is_some_and(|obj| obj.kind.is_building()) {
        if pressed {
            queue.0.push(Command::PlayerBreakBuilding { pos: tile });
        }
        return;
    }

    // Лук: стрельба по нажатию. Добычи и ударов нет — луком нельзя ломать.
    // Эффект показывается только при реальном выстреле: на кулдауне
    // симуляция команду отклонит, и текстура лука не должна появляться.
    if held == Some(ItemKind::Bow) {
        if just_pressed && clock.0.tick >= attack_ready {
            queue.0.push(Command::PlayerShootBow { target: tile });
            let aim = cursor_world_pos(window, &cameras, world).unwrap_or_default();
            fx.write(WeaponFx { kind: WeaponFxKind::Bow, origin, aim });
        }
        return;
    }

    // Копьё: короткое нажатие — укол (мимо существ — обычная добыча),
    // удержание дольше `SPEAR_THROW_HOLD_SECS` — бросок на отпускание.
    if held.is_some_and(|kind| kind.tool_class() == Some(ToolClass::Spear)) {
        if just_pressed {
            *spear_hold = Some(0.0);
        }
        if let Some(secs) = spear_hold.as_mut()
            && pressed
        {
            *secs += time.delta_secs();
        }
        if just_released && let Some(secs) = spear_hold.take() {
            if secs < SPEAR_THROW_HOLD_SECS {
                // Укол: анимация выпада только когда кулдаун прошлой атаки
                // вышел (иначе симуляция удар отклонит, а текстура была бы
                // видна). На промахе кулдаун не тратится — выпад виден и там.
                // Свой ограничитель анимации: симуляция списывает кулдаун
                // только при попадании, поэтому без него заклик мимо играл
                // бы выпад на каждое нажатие. Интервал — кулдаун копья.
                let spear_cooldown = held
                    .and_then(|kind| kind.weapon_stats())
                    .map(|stats| stats.cooldown_ticks)
                    .unwrap_or(10);
                if clock.0.tick >= attack_ready && clock.0.tick >= *thrust_fx_ready_tick {
                    let aim = cursor_world_pos(window, &cameras, world).unwrap_or_default();
                    fx.write(WeaponFx { kind: WeaponFxKind::Thrust, origin, aim });
                    *thrust_fx_ready_tick = clock.0.tick + spear_cooldown;
                }
                queue.0.push(Command::PlayerInteract { pos: tile });
            } else {
                queue.0.push(Command::PlayerThrowSpear { target: tile });
            }
        }
        if !pressed {
            *spear_hold = None;
        }
        return;
    }

    // Остальные предметы и рука: удар/добыча. Первое действие выполняется
    // сразу, последующие — строго с интервалом по реальному времени, даже
    // если курсор перемещается между тайлами.
    if !pressed {
        hold.reset();
        return;
    }
    if just_pressed {
        // След взмаха — только у лезвий (нож; меч появится позже): рука
        // и инструменты без анимации, бой при этом считается всегда.
        // Анимация только когда кулдаун прошлой атаки вышел — как у лука
        // и копья, чтобы визуал не убегал вперёд реального урона.
        if held.is_some_and(|kind| kind.tool_class() == Some(ToolClass::Knife))
            && clock.0.tick >= attack_ready
        {
            let aim = cursor_world_pos(window, &cameras, world).unwrap_or_default();
            fx.write(WeaponFx { kind: WeaponFxKind::Blade, origin, aim });
        }
        queue.0.push(Command::PlayerInteract { pos: tile });
        hold.start();
        return;
    }

    if hold.ready_after(time.delta_secs()) {
        queue.0.push(Command::PlayerInteract { pos: tile });
    }
}

/// Бинд «Положить предмет» (по умолчанию V) — положить предмет из руки на
/// тайл под курсором. Тайл должен быть в радиусе взаимодействия игрока
/// (как для добычи); финальную проверку радиуса всё равно делает симуляция
/// при применении команды.
pub(crate) fn player_drop_input(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    windows: Query<&Window>,
    state: Res<GameState>,
    mut queue: ResMut<CommandQueueRes>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
    capture: Res<BindingCapture>,
) {
    if state.mode != GameMode::Player || state.paused {
        return;
    }
    if capture.0.is_some() || text_input_focused(&focus, &text_inputs) {
        return;
    }
    if !keys.just_pressed(settings.controls.key(ControlAction::DropItem)) {
        return;
    }
    let Some(actor) = state.controlled else {
        return;
    };
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    if cursor_over_ui(window, &blockers) {
        return;
    }
    let Some(tile) = cursor_world_tile(window, &cameras, Some(world)) else {
        return;
    };
    if !actions::reachable(world, actor, tile) {
        return;
    }
    queue.0.push(Command::PlayerDropItem { pos: tile });
}

/// Клавиша «Бросить предмет»: один предмет из выбранного слота летит к
/// точке под курсором внутри тайла (дальность ограничена симуляцией). Вне
/// режима игрока, на паузе, при наборе текста и над UI не срабатывает.
pub(crate) fn player_throw_input(
    mut queue: ResMut<CommandQueueRes>,
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    state: Res<GameState>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
    capture: Res<BindingCapture>,
) {
    if state.mode != GameMode::Player || state.paused {
        return;
    }
    if capture.0.is_some() || text_input_focused(&focus, &text_inputs) {
        return;
    }
    if !keys.just_pressed(settings.controls.key(ControlAction::ThrowItem)) {
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    if cursor_over_ui(window, &blockers) {
        return;
    }
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let Some(target) = cursor_world_position(window, &cameras, world) else {
        return;
    };
    // Shift/Ctrl + бросок — вылетает весь слот (до стака), без — один предмет.
    let whole_slot = crate::app::camera::zoom_modifier_pressed(&keys);
    if whole_slot
        && let Some(m) = state.controlled_mind()
    {
        let slot = m.selected_slot.min(crate::simulation::MISC_SLOTS - 1) as u8;
        queue.0.push(Command::PlayerThrowStack { target, slot });
        return;
    }
    queue.0.push(Command::PlayerThrowItem { target });
}

/// ПКМ по лежащей стопке предметов — подобрать её; по яблоне с плодами —
/// собрать плоды. Зажатие действует как ЛКМ-добыча: первое действие по
/// нажатию, затем повтор каждые `INTERACT_REPEAT_SECS` по тайлу под
/// курсором. Выбранная постройка в меню строительства перехватывает ПКМ:
/// клик строит, а не подбирает. Удочка перехватывает ПКМ раньше еды:
/// клик — заброс, подсечка или сматывание. Яблоко в выбранном слоте
/// хотбара перехватывает ПКМ: клик ест его (побочный эффект — с яблоком
/// в руке нельзя подобрать предмет или собрать плоды; еда не повторяется
/// зажатием — у неё свой кулдаун в симуляции).
pub(crate) fn player_pickup_input(
    mouse: Res<ButtonInput<MouseButton>>,
    time: Res<Time>,
    windows: Query<&Window>,
    state: Res<GameState>,
    construction: Res<crate::ui::construction::ConstructionUi>,
    mut queue: ResMut<CommandQueueRes>,
    mut station: ResMut<crate::ui::stations::StationUi>,
    mut inventory: ResMut<InventoryUi>,
    mut commands: Commands,
    (font, localization): (
        Res<UiFont>,
        Res<crate::app::localization::Localization>,
    ),
    station_roots: Query<Entity, With<crate::ui::stations::StationRoot>>,
    inventory_roots: Query<Entity, With<InventoryRoot>>,
    (mut hut_menu, mut mine_ui, mut crucible, mut manual): (
        ResMut<crate::ui::hut_menu::HutMenuUi>,
        ResMut<MineUi>,
        ResMut<CrucibleUi>,
        ResMut<ManualProcessingUi>,
    ),
    mut hold: Local<HarvestHold>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
) {
    if state.mode != GameMode::Player || state.paused {
        hold.reset();
        return;
    }
    if state
        .controlled_entity()
        .is_some_and(|entity| entity.sleeping)
    {
        hold.reset();
        return;
    }
    if crate::ui::construction::ConstructionUi::building_selected(&construction) {
        hold.reset();
        return;
    }
    // Режим прокопки туннеля: ПКМ отменяет режим, не открывая меню.
    if mine_ui.placing_tunnel {
        hold.reset();
        if mouse.just_pressed(MouseButton::Right) {
            mine_ui.cancel_tunnel_placement();
        }
        return;
    }
    // Без зажатой ПКМ действий нет: не тратим кадр на окно, UI и луч.
    if !mouse.pressed(MouseButton::Right) {
        hold.reset();
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    if cursor_over_ui(window, &blockers) {
        hold.reset();
        return;
    }
    // Еда в руке — ПКМ ест по нажатию (зажатие без повторов: кулдаун
    // поедания всё равно отбрасывал бы команды). НО сажаемый предмет
    // (семена, корнеплоды — тоже еда) по подходящей пашне сажается,
    // а не съедается: проверка как в `rmb_action`/`Player::sow`.
    let held_stack = state.controlled_mind().and_then(|m| m.selected_stack());
    let held = held_stack.map(|stack| stack.kind);
    let just_pressed = mouse.just_pressed(MouseButton::Right);
    let is_rod = held.is_some_and(|kind| kind.tool_class() == Some(ToolClass::FishingRod));
    let is_seed = held_stack
        .is_some_and(|stack| CropKind::from_seed_item(stack.kind, stack.tag).is_some());
    // Удочке и семенам тайл нужен каждый кадр удержания; остальным — только в момент действия.
    let tile = (is_rod || is_seed)
        .then(|| cursor_world_tile(window, &cameras, state.world.as_ref()))
        .flatten();

    // Удочка: ПКМ — заброс, подсечка или сматывание.
    if is_rod {
        let over_hut = match (state.controlled, tile, state.world.as_ref()) {
            (Some(actor), Some(tile), Some(world)) => {
                world.object_at(tile).is_some_and(|obj| {
                    matches!(
                        obj.kind,
                        ObjectKind::Building(BuildingKind::Hut | BuildingKind::Mine)
                    )
                }) && actions::reachable(world, actor, tile)
            }
            _ => false,
        };
        if !over_hut {
            if just_pressed && let Some(target) = tile {
                queue.0.push(Command::PlayerUseRod { target });
            }
            hold.reset();
            return;
        }
    }
    let sow_ready = is_seed
        && match state.world.as_ref() {
            Some(world) => tile.is_some_and(|tile| {
                world.terrain_kind(tile) == TileType::Farmland
                    && world.object_at(tile).is_none()
                    && world.crop_at(tile).is_none()
                    && world.item_at(tile).is_none()
            }),
            None => false,
        };
    if !sow_ready && held.is_some_and(|kind| kind.food_value() > 0.0) {
        if just_pressed {
            queue.0.push(Command::PlayerEat);
        }
        hold.reset();
        return;
    }

    // Зажатие ПКМ — как ЛКМ-добыча: действие по нажатию и повтором.
    // Тайл под курсором для удочки/семян уже посчитан выше и переиспользуется.
    if just_pressed {
        let tile = tile.or_else(|| cursor_world_tile(window, &cameras, state.world.as_ref()));
        rmb_action(
            &mut queue,
            &state,
            tile,
            &mut station,
            &mut inventory,
            &mut commands,
            &font,
            &localization,
            &station_roots,
            &inventory_roots,
            &mut hut_menu,
            &mut mine_ui,
            &mut crucible,
            &mut manual,
            window.cursor_position(),
            true,
        );
        hold.start();
        return;
    }
    if hold.ready_after(time.delta_secs()) {
        let tile = tile.or_else(|| cursor_world_tile(window, &cameras, state.world.as_ref()));
        rmb_action(
            &mut queue,
            &state,
            tile,
            &mut station,
            &mut inventory,
            &mut commands,
            &font,
            &localization,
            &station_roots,
            &inventory_roots,
            &mut hut_menu,
            &mut mine_ui,
            &mut crucible,
            &mut manual,
            window.cursor_position(),
            false,
        );
    }
}

/// Одно действие ПКМ в режиме игрока: открыть GUI станции, посеять
/// культуру в пашню, подобрать стопку предметов с тайла или собрать
/// плоды с яблони. Тайл читается заново на каждый повтор.
fn rmb_action(
    queue: &mut CommandQueueRes,
    state: &GameState,
    tile: Option<TilePos>,
    station: &mut crate::ui::stations::StationUi,
    inventory: &mut InventoryUi,
    commands: &mut Commands,
    font: &UiFont,
    localization: &crate::app::localization::Localization,
    station_roots: &Query<Entity, With<crate::ui::stations::StationRoot>>,
    inventory_roots: &Query<Entity, With<InventoryRoot>>,
    hut_menu: &mut crate::ui::hut_menu::HutMenuUi,
    mine_ui: &mut MineUi,
    crucible: &mut CrucibleUi,
    manual: &mut ManualProcessingUi,
    cursor: Option<Vec2>,
    allow_hut: bool,
) {
    let Some(actor) = state.controlled else {
        return;
    };
    let mind = state.controlled_mind();
    let has_mind = mind.is_some();
    let held_stack = mind.and_then(|m| m.selected_stack());
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let Some(tile) = tile else {
        return;
    };
    let object = world.object_at(tile);
    // Геомолоток в руке перехватывает ПКМ: разведка тайла (снаружи — в
    // радиусе взаимодействия, внутри шахты — только построенные секции).
    if held_stack.is_some_and(|stack| prospecting::profile(stack.kind).is_some()) {
        queue.0.push(Command::PlayerProspect { pos: tile });
        return;
    }
    // Станция под курсором — открыть её GUI (приоритет над всем остальным),
    // только если она в радиусе взаимодействия с тайлами. Неразумным
    // (волк, кролик) рабочие станции недоступны: GUI и инвентаря у них нет.
    if has_mind
        && let Some(kind) = object
            .map(|obj| obj.kind)
            .filter(|kind| kind.is_station())
            .filter(|_| actions::reachable(world, actor, tile))
    {
        crucible.close();
        manual.close();
        // Окна инвентаря и станции взаимоисключающие: у станции с крафтом
        // общая сетка и правило слотов инвентаря. Первый ПКМ закрывает
        // инвентарь и возвращает его сетку, следующий открывает станцию.
        if inventory.open {
            if inventory.drag.is_some() {
                return;
            }
            inventory.open = false;
            inventory.selected = None;
            for e in inventory_roots {
                commands.entity(e).try_despawn();
            }
            return;
        }
        crate::ui::stations::toggle_station(
            commands,
            station,
            station_roots,
            font,
            localization,
            tile,
            kind,
        );
        return;
    }
    // Шалаш — всплывающее меню по нажатию (не по зажатию): «Зайти/Выйти»
    // или «Спать». Движение из состояния лежания тоже выводит наружу.
    if has_mind && object.is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Hut)) {
        if allow_hut && actions::reachable(world, actor, tile) {
            mine_ui.close();
            hut_menu.open(tile, cursor.unwrap_or_default());
        }
        return;
    }
    // Шахта — всплывающее меню входа/выхода и прокопки туннеля.
    if has_mind && object.is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Mine)) {
        if allow_hut && actions::reachable(world, actor, tile) {
            hut_menu.close();
            mine_ui.open(tile, cursor.unwrap_or_default());
        }
        return;
    }
    let held_slot = mind.map_or(0, |m| m.selected_slot.min(crate::simulation::MISC_SLOTS - 1));
    if held_stack.is_some_and(|stack| stack.kind == ItemKind::CrucibleFired) {
        if !crucible.open {
            if inventory.open {
                inventory.open = false;
                inventory.selected = None;
                for e in inventory_roots {
                    commands.entity(e).try_despawn();
                }
            }
            if station.open {
                station.open = false;
                station.selected = None;
            }
            manual.close();
            crucible.open_at(held_slot);
        }
        return;
    }
    if let Some(material) = held_stack
        .and_then(|stack| ManualProcessingMaterial::from_blank_item(stack.kind))
    {
        if !manual.open {
            if inventory.open {
                inventory.open = false;
                inventory.selected = None;
                for e in inventory_roots {
                    commands.entity(e).try_despawn();
                }
            }
            if station.open {
                station.open = false;
                station.selected = None;
            }
            crucible.close();
            manual.open_for(held_slot, material);
        }
        return;
    }
    // Сажаемый предмет в руке и пашня без объекта — посев.
    if held_stack.is_some_and(|stack| CropKind::from_seed_item(stack.kind, stack.tag).is_some())
        && world.terrain_kind(tile) == TileType::Farmland
        && object.is_none()
        && world.crop_at(tile).is_none()
        && world.item_at(tile).is_none()
    {
        queue.0.push(Command::PlayerSow { pos: tile });
        return;
    }
    if world.item_at(tile).is_some() {
        queue.0.push(Command::PlayerPickupItem { pos: tile });
    } else if object.is_some_and(|obj| obj.fruit_yield().is_some()) {
        // ПКМ по яблоне или вишнёвому кусту — собрать плоды.
        queue.0.push(Command::PlayerHarvestFruit { pos: tile });
    } else if held_stack.is_some_and(|stack| stack.kind.tool_class() == Some(ToolClass::Hoe))
        && world.terrain_kind(tile) == TileType::Farmland
        && world.crop_at(tile).is_none()
        && object.is_none()
    {
        // ПКМ мотыгой по пустой пашне — вернуть землю.
        queue.0.push(Command::PlayerUnplow { pos: tile });
    }
}
