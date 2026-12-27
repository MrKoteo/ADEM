//! ESC-меню (пауза): продолжить / настройки / сейвы / выход. Содержимое
//! вкладки настроек (категории, слайдеры, перебиндивание) — в
//! `settings_window.rs`; здесь — каркас меню и единая цепочка ESC.
//!
//! Управление меню — один обработчик ESC: он же закрывает меню
//! технологий/институтов, ходит по категориям назад и открывает меню
//! заново. Единая цепочка вместо нескольких систем с согласованием
//! порядка: одно нажатие — ровно одно действие.
//!
//! Настройки применяются сразу (без черновика, как в Endless_Space:
//! в ADEM нет тяжёлых пересборок мира на смену настройки), файл
//! перезаписывается при закрытии меню и выходе из игры.

use bevy::input_focus::InputFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::Outline;
use bevy::ui_widgets::{Activate, Button, TextInput};

use crate::app::audio::{SoundGate, UiSounds, hover_just_entered, play_menu_sound};
use crate::app::localization::Localization;
use crate::app::saves::{LoadGameRequest, SAVE_SLOTS, SaveGameRequest, slot_info};
use crate::app::settings::{Settings, settings_path};
use crate::app::state::{CommandQueueRes, GameMode, GameState, MenuKind, WindowFocusState};
use crate::simulation::commands::Command;
use crate::simulation::save::SaveHeader;
use crate::simulation::GameClock;
use crate::ui::UiFont;
use crate::ui::construction::{ConstructionRoot, ConstructionUi};
use crate::ui::creative::CreativeUi;
use crate::ui::generation_menu::GenerationMenuUi;
use crate::ui::inspector::{BuildingInspectorUi, InspectorUi};
use crate::ui::inventory::{InventoryRoot, InventoryUi};
use crate::ui::mine_menu::MineUi;
use crate::ui::window::PAUSE_MENU_Z;
use crate::ui::settings_window::{
    BindButton, SettingsCategory, SliderBar, apply_settings_action, build_category, build_settings_root,
    capture_keybind, update_sliders,
};
use crate::ui::style;
use crate::ui::text_input_focused;
use crate::ui::BlocksWorldInput;

// Захват бинда переехал в settings_window, но канонический путь для
// остальных модулей остаётся прежним (мелкая правка вместо восьми).
pub use crate::ui::settings_window::BindingCapture;

pub struct PauseMenuPlugin;

impl Plugin for PauseMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PauseMenuView>()
            .init_resource::<BindingCapture>()
            .add_systems(Startup, load_menu_fonts)
            // Цепочка ESC → захват бинда строго в этом порядке: иначе в
            // одном кадре ESC мог бы отменить захват и одновременно
            // уйти назад по меню (capture обнуляется до проверки).
            .add_systems(Update, (handle_escape, capture_keybind).chain())
            .add_systems(
                Update,
                (
                    update_menu_button_visuals,
                    menu_select_sound,
                    update_sliders,
                ),
            )
            .add_observer(on_menu_button_activate)
            .add_observer(menu_click_sound);
    }
}

// ---------- Состояние меню ----------

/// Какой экран пауз-меню открыт.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseMenuView {
    /// Корень: продолжить / настройки / сейвы / выход.
    #[default]
    Root,
    /// Список категорий настроек.
    Settings,
    /// Открытая категория настроек.
    Category(SettingsCategory),
    /// Выбор слота для записи.
    SaveSlots,
    /// Выбор слота для чтения.
    LoadSlots,
    /// Подтверждение сброса настроек.
    ConfirmReset,
}

/// Действие кнопки меню.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    /// Продолжить игру (закрыть меню, снять паузу).
    Continue,
    /// Открыть список категорий настроек.
    OpenSettings,
    /// Открыть выбор слота для записи.
    OpenSaveSlots,
    /// Открыть выбор слота для чтения.
    OpenLoadSlots,
    /// Записать игру в слот (сообщение уходит системе сохранения).
    SaveToSlot(u8),
    /// Загрузить игру из слота (сообщение уходит системе загрузки).
    LoadFromSlot(u8),
    /// Выйти из игры.
    Quit,
    /// Открыть категорию настроек.
    OpenCategory(SettingsCategory),
    /// «Назад» из категории — к списку категорий.
    BackToSettings,
    /// «Назад» из настроек — в корень меню.
    BackToRoot,
    /// Открыть окно подтверждения сброса настроек.
    ResetSettings,
    /// Подтвердить сброс настроек к дефолтам.
    ConfirmReset,
    /// Выбрать язык по индексу в списке доступных локализаций.
    SetLanguage(usize),
    /// Тумблер «Пауза при потере фокуса».
    TogglePauseOnFocusLoss,
    /// Тумблер «Кнопка AI при захвате».
    ToggleAiButtonOnCapture,
    /// Цикл «Ограничение FPS».
    CycleFpsLimit,
    /// Цикл «Режим окна».
    CycleWindowMode,
    /// Цикл «Сглаживание» (Выкл / FXAA / MSAA / SMAA).
    CycleAntialias,
    /// Тумблер «Освещение» (ночная тьма и свет костров).
    ToggleLighting,
}

/// Кнопка меню. `Hovered` обязателен: пикинг обновляет его только у
/// сущностей, у которых компонент уже есть.
#[derive(Component, Clone, Copy, Debug)]
#[require(Hovered)]
pub struct MenuButton(pub MenuAction);

/// Строка-статус на экранах слотов: результат сохранения/загрузки
/// или текст ошибки. Пересоздаётся вместе с меню.
#[derive(Component)]
pub struct SaveStatusText;

/// Подпись слота на кнопке экрана слотов — обновляется на месте после
/// записи, без пересборки экрана.
#[derive(Component)]
pub struct SlotLabel(pub u8);

/// Маркер корня пауз-меню: по нему меню сносится целиком.
#[derive(Component)]
pub struct PauseMenuRoot;

/// Шрифты меню: bold для заголовков, medium (общий UiFont) для строк.
#[derive(Resource)]
pub(crate) struct MenuFonts {
    pub(crate) bold: Handle<Font>,
    pub(crate) medium: Handle<Font>,
}

/// Загружает шрифты меню. Medium берётся из общего ресурса UI.
fn load_menu_fonts(mut commands: Commands, ui: Res<UiFont>, assets: Res<AssetServer>) {
    commands.insert_resource(MenuFonts {
        bold: assets.load("fonts/FiraSans-Bold.ttf"),
        medium: ui.0.clone(),
    });
}

// ---------- ESC: единая цепочка ----------

/// Обрабатывает ESC для всех модальных меню.
///
/// Порядок: захват бинда (ESC отменяет его в `capture_keybind`, здесь
/// только блокирует навигацию) → технологическое/социальное меню
/// (закрыть) → категория настроек (назад) → корень настроек (назад) →
/// корень пауз-меню (закрыть) → ничего не открыто (открыть меню).
/// Пока фокус в текстовом поле, ESC отдаётся полю ввода.
fn handle_escape(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<GameState>,
    mut view: ResMut<PauseMenuView>,
    mut inventory: ResMut<InventoryUi>,
    mut station: ResMut<crate::ui::stations::StationUi>,
    mut inspector: ResMut<InspectorUi>,
    mut building: ResMut<BuildingInspectorUi>,
    mut creative: ResMut<CreativeUi>,
    mut construction: ResMut<ConstructionUi>,
    mut hut_menu: ResMut<crate::ui::hut_menu::HutMenuUi>,
    mut mine_menu: ResMut<MineUi>,
    mut queue: ResMut<CommandQueueRes>,
    (
        capture,
        focus,
        text_inputs,
        fonts,
        settings,
        localization,
        mut generation_menu,
        mut crucible,
        mut manual,
    ): (
        Res<BindingCapture>,
        Res<InputFocus>,
        Query<(), With<TextInput>>,
        Res<MenuFonts>,
        Res<Settings>,
        Res<Localization>,
        ResMut<GenerationMenuUi>,
        ResMut<crate::ui::crucible::CrucibleUi>,
        ResMut<crate::ui::manual_processing::ManualProcessingUi>,
    ),
    // Корни модальных окон одним параметром-кортежем: у систем Bevy
    // предел в 16 параметров, а закрытие окон трогает каждый из них.
    (
        roots,
        modal_roots,
        inventory_roots,
        station_roots,
        construction_roots,
        crucible_roots,
        manual_roots,
    ): (
        Query<Entity, With<PauseMenuRoot>>,
        Query<Entity, With<crate::ui::menus::MenuRoot>>,
        Query<Entity, With<InventoryRoot>>,
        Query<Entity, With<crate::ui::stations::StationRoot>>,
        Query<Entity, With<ConstructionRoot>>,
        Query<Entity, With<crate::ui::crucible::CrucibleRoot>>,
        Query<Entity, With<crate::ui::manual_processing::ManualProcessingRoot>>,
    ),
) {
    if capture.0.is_some() || !keys.just_pressed(KeyCode::Escape) {
        return;
    }
    // Меню генерации мира — отдельный модальный слой; ESC закрывает его
    // даже из поля ввода.
    if generation_menu.open || state.active_menu == Some(MenuKind::Generation) {
        generation_menu.close();
        state.active_menu = None;
        return;
    }
    if text_input_focused(&focus, &text_inputs) {
        return;
    }

    // Всплывающее меню шалаша закрывается первым.
    if mine_menu.handle_escape() {
        return;
    }
    if hut_menu.target.is_some() {
        hut_menu.close();
        return;
    }

    // Технологическое/социальное меню: закрываются первым слоем.
    if state.active_menu == Some(MenuKind::Tech)
        || state.active_menu == Some(MenuKind::Social)
    {
        for e in &modal_roots {
            commands.entity(e).despawn();
        }
        state.active_menu = None;
        return;
    }

    // Окна инспектора существ — следующий слой: ESC сначала отменяет
    // drag, затем закрывает верхнее окно.
    if inspector.handle_escape() {
        return;
    }
    // Окна инспектора построек — тот же слой.
    if building.handle_escape() {
        return;
    }
    // Творческий виджет — немодальное окно; ESC сначала отменяет drag,
    // затем закрывает его.
    if creative.handle_escape() {
        return;
    }

    // Окно станции — второй слой: ESC закрывает его, а не открывает меню
    // (содержимое сетки вернёт close_station_window).
    if station.open {
        station.open = false;
        station.selected = None;
        for e in &station_roots {
            commands.entity(e).try_despawn();
        }
        return;
    }

    // Окна тигля и ручной формовки — тот же слой.
    if crucible.open || manual.open {
        crucible.close();
        manual.close();
        for e in &crucible_roots {
            commands.entity(e).try_despawn();
        }
        for e in &manual_roots {
            commands.entity(e).try_despawn();
        }
        return;
    }

    // Окно инвентаря — второй слой: ESC закрывает его, а не открывает меню.
    if inventory.open {
        inventory.open = false;
        for e in &inventory_roots {
            commands.entity(e).despawn();
        }
        return;
    }

    // Меню строительства — тот же слой не-модальных окон, что и инвентарь.
    // ESC при выбранной постройке снимает выбор (окно снова видно), а если
    // постройка уже размещалась — прекращает строительство и закрывает окно.
    // Повторный ESC без выбора закрывает меню.
    if construction.open {
        if construction.selected.is_some() {
            if construction.cancel_selection() {
                for e in &construction_roots {
                    commands.entity(e).despawn();
                }
            }
        } else {
            construction.open = false;
            for e in &construction_roots {
                commands.entity(e).despawn();
            }
        }
        return;
    }

    if state.active_menu == Some(MenuKind::Pause) {
        match *view {
            PauseMenuView::Category(_) | PauseMenuView::ConfirmReset => {
                *view = PauseMenuView::Settings;
                rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
            }
            PauseMenuView::Settings | PauseMenuView::SaveSlots | PauseMenuView::LoadSlots => {
                *view = PauseMenuView::Root;
                rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
            }
            PauseMenuView::Root => {
                close_menu(&mut commands, &roots, &mut state, &mut view, &settings);
            }
        }
        return;
    }

    // Сон прерывается ESC без открытия паузы и оставляет существо внутри
    // шалаша; выполняется после закрытия окон, чтобы ESC обслуживал их.
    if state.mode == GameMode::Player
        && state
            .controlled_entity()
            .is_some_and(|entity| entity.sleeping)
    {
        queue.0.push(Command::PlayerWake);
        return;
    }

    // Ничего не открыто — ESC открывает меню и ставит игру на паузу.
    state.active_menu = Some(MenuKind::Pause);
    state.paused = true;
    *view = PauseMenuView::Root;
    spawn_pause_menu(
        &mut commands,
        *view,
        &settings,
        &fonts,
        &localization,
    );
}

/// Закрывает пауз-меню: сносит узлы, снимает паузу, пишет настройки.
/// Используется и загрузкой игры (app/saves.rs) — единственная точка
/// закрытия сохраняет единые правила выхода из меню.
pub(crate) fn close_menu(
    commands: &mut Commands,
    roots: &Query<Entity, With<PauseMenuRoot>>,
    state: &mut GameState,
    view: &mut PauseMenuView,
    settings: &Settings,
) {
    for e in roots {
        commands.entity(e).despawn();
    }
    state.active_menu = None;
    state.paused = false;
    *view = PauseMenuView::Root;
    settings.save(&settings_path());
}

/// Сносит текущий корень меню и строит новый под `view`.
pub(crate) fn rebuild_menu(
    commands: &mut Commands,
    roots: &Query<Entity, With<PauseMenuRoot>>,
    view: PauseMenuView,
    localization: &Localization,
    settings: &Settings,
    fonts: &MenuFonts,
) {
    for e in roots {
        commands.entity(e).despawn();
    }
    spawn_pause_menu(commands, view, settings, fonts, localization);
}

// ---------- Кнопки ----------

/// Клик по кнопке меню или бинда. Кнопки биндов начинают захват
/// клавиши, остальные выполняют действие. Пока идёт захват, клики
/// игнорируются, чтобы не открыть категорию той же рукой.
fn on_menu_button_activate(
    trigger: On<Activate>,
    mut commands: Commands,
    mut settings: ResMut<Settings>,
    mut state: ResMut<GameState>,
    mut view: ResMut<PauseMenuView>,
    mut capture: ResMut<BindingCapture>,
    mut localization: ResMut<Localization>,
    mut exits: MessageWriter<AppExit>,
    mut saves: MessageWriter<SaveGameRequest>,
    mut loads: MessageWriter<LoadGameRequest>,
    fonts: Res<MenuFonts>,
    roots: Query<Entity, With<PauseMenuRoot>>,
    buttons: Query<(&MenuButton, &Children)>,
    binds: Query<&BindButton>,
    mut texts: Query<&mut Text>,
) {
    if capture.0.is_some() {
        return;
    }

    // Кнопка бинда: фронт нажатия начинает захват клавиши. Подсветку
    // переключает update_menu_button_visuals по ресурсу захвата.
    if let Ok(bind) = binds.get(trigger.entity) {
        capture.0 = Some(bind.0);
        return;
    }

    let Ok((button, children)) = buttons.get(trigger.entity) else {
        return;
    };

    match button.0 {
        MenuAction::Continue => close_menu(&mut commands, &roots, &mut state, &mut view, &settings),
        MenuAction::OpenSettings => {
            *view = PauseMenuView::Settings;
            rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
        }
        MenuAction::OpenSaveSlots => {
            *view = PauseMenuView::SaveSlots;
            rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
        }
        MenuAction::OpenLoadSlots => {
            *view = PauseMenuView::LoadSlots;
            rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
        }
        // Сами файловые операции делают системы app/saves.rs: у них свой
        // набор параметров (часы, планировщик, аккумулятор).
        MenuAction::SaveToSlot(slot) => {
            saves.write(SaveGameRequest(slot));
        }
        MenuAction::LoadFromSlot(slot) => {
            loads.write(LoadGameRequest(slot));
        }
        MenuAction::Quit => {
            settings.save(&settings_path());
            exits.write(AppExit::Success);
        }
        MenuAction::BackToRoot => {
            *view = PauseMenuView::Root;
            rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
        }
        MenuAction::ConfirmReset => {
            let language = settings.language.clone();
            *settings = Settings::default();
            settings.language = language;
            *view = PauseMenuView::Settings;
            rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
        }
        MenuAction::SetLanguage(index) => {
            let Some(language) = localization.languages().get(index).cloned() else {
                return;
            };
            if settings.language != language {
                settings.language = language.clone();
                localization.reload(&language);
            }
            rebuild_menu(&mut commands, &roots, *view, &localization, &settings, &fonts);
        }
        // Остальные действия — вкладка настроек (settings_window.rs):
        // тумблеры/циклы правят настройки, категории и «Назад» — навигация.
        MenuAction::OpenCategory(_)
        | MenuAction::BackToSettings
        | MenuAction::ResetSettings
        | MenuAction::TogglePauseOnFocusLoss
        | MenuAction::ToggleAiButtonOnCapture
        | MenuAction::CycleFpsLimit
        | MenuAction::CycleWindowMode
        | MenuAction::CycleAntialias
        | MenuAction::ToggleLighting => {
            apply_settings_action(
                button.0,
                &mut commands,
                &mut settings,
                &mut view,
                &roots,
                &fonts,
                &localization,
                children,
                &mut texts,
            );
        }
    }
}

/// Пишет текст в строку-статус экранов слотов (app/saves.rs).
pub(crate) fn set_status_text(
    status: &Query<Entity, With<SaveStatusText>>,
    texts: &mut Query<&mut Text, Without<SlotLabel>>,
    text: &str,
) {
    for e in status {
        if let Ok(mut t) = texts.get_mut(e) {
            **t = text.to_string();
        }
    }
}

// ---------- Подсветка и звуки ----------

/// Подсветка кнопок меню и биндов: ховер осветляет фон и включает
/// обводку; кнопка в захвате клавиши подсвечена постоянно. Цвет пишется
/// только при смене, чтобы не дёргать переразметку каждый кадр.
fn update_menu_button_visuals(
    capture: Res<BindingCapture>,
    localization: Res<Localization>,
    mut menu: Query<
        (&MenuButton, &mut BackgroundColor, &Hovered, &mut Outline),
        Without<BindButton>,
    >,
    mut binds: Query<(&mut BackgroundColor, &Hovered, &mut Outline, &BindButton)>,
) {
    let active_language = localization.language();
    for (button, mut bg, hovered, mut outline) in &mut menu {
        let active = match button.0 {
            MenuAction::SetLanguage(index) => localization
                .languages()
                .get(index)
                .is_some_and(|language| language == active_language),
            _ => false,
        };
        apply_highlight(&mut bg, &mut outline, style::SURFACE, hovered.get() || active);
    }
    for (mut bg, hovered, mut outline, bind) in &mut binds {
        let base = if capture.0 == Some(bind.0) {
            style::SURFACE_CAPTURE
        } else {
            style::SURFACE
        };
        apply_highlight(&mut bg, &mut outline, base, hovered.get());
    }
}

/// Применяет подсветку: фон + обводка акцентом на ховере.
fn apply_highlight(
    bg: &mut BackgroundColor,
    outline: &mut Outline,
    base: Color,
    hovered: bool,
) {
    let want_bg = if hovered { style::SURFACE_HOVER } else { base };
    if bg.0 != want_bg {
        bg.0 = want_bg;
    }
    let want_outline = if hovered {
        style::SURFACE_ACTIVE
    } else {
        Color::NONE
    };
    if outline.color != want_outline {
        outline.color = want_outline;
    }
}

/// Звук клика по кнопкам меню, биндов, слайдеров и нижней панели.
///
/// Отдельный обсервер на тот же `Activate`: у обработчика действий уже
/// много параметров, а звук нужен от любой интерактивной кнопки.
fn menu_click_sound(
    trigger: On<Activate>,
    mut commands: Commands,
    time: Res<Time>,
    sounds: Res<UiSounds>,
    mut gate: ResMut<SoundGate>,
    settings: Res<Settings>,
    focus: Res<WindowFocusState>,
    menu: Query<(), With<MenuButton>>,
    binds: Query<(), With<BindButton>>,
    bars: Query<(), With<SliderBar>>,
    panel: Query<(), With<crate::ui::bottom_panel::PanelAction>>,
) {
    if menu.get(trigger.entity).is_err()
        && binds.get(trigger.entity).is_err()
        && bars.get(trigger.entity).is_err()
        && panel.get(trigger.entity).is_err()
    {
        return;
    }
    play_menu_sound(
        &mut commands,
        &sounds.click,
        &mut gate,
        &time,
        &settings,
        &focus,
    );
}

/// Звук выделения: мышь встала на кнопку или слайдер.
///
/// Нюанс движка: `Hovered` — bool-обёртка, которую пикинг INSERT'ит
/// один раз и дальше обновляет на месте. Поэтому фронт `Added<Hovered>`
/// срабатывал бы ровно один раз за жизнь кнопки. Переход ловим сами:
/// множество сущностей под курсором в прошлом кадре лежит в `Local`,
/// новые — это разница. Очередь при быстром обходе режет гейт.
fn menu_select_sound(
    mut commands: Commands,
    time: Res<Time>,
    sounds: Res<UiSounds>,
    mut gate: ResMut<SoundGate>,
    settings: Res<Settings>,
    focus: Res<WindowFocusState>,
    buttons: Query<
        (Entity, &Hovered),
        Or<(
            With<MenuButton>,
            With<BindButton>,
            With<SliderBar>,
            With<crate::ui::bottom_panel::PanelAction>,
        )>,
    >,
    mut prev_hovered: Local<std::collections::HashSet<Entity>>,
    mut hovered_now: Local<Vec<Entity>>,
) {
    hovered_now.clear();
    hovered_now.extend(buttons.iter().filter_map(|(e, h)| h.get().then_some(e)),
    );
    if !hover_just_entered(&hovered_now, &mut prev_hovered) {
        return;
    }
    play_menu_sound(
        &mut commands,
        &sounds.select,
        &mut gate,
        &time,
        &settings,
        &focus,
    );
}

// ---------- Отрисовка ----------

/// Создаёт экран пауз-меню под текущий `view`.
fn spawn_pause_menu(
    commands: &mut Commands,
    view: PauseMenuView,
    settings: &Settings,
    fonts: &MenuFonts,
    localization: &Localization,
) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                bottom: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: Val::Px(14.0),
                ..default()
            },
            BackgroundColor(style::OVERLAY),
            GlobalZIndex(PAUSE_MENU_Z),
            PauseMenuRoot,
            // Оверлей на весь экран: карта позади меню не реагирует на клики.
            BlocksWorldInput,
        ))
        .with_children(|overlay| {
            overlay.spawn((
                Text::new(title_of(view, localization)),
                TextFont {
                    font: fonts.bold.clone().into(),
                    font_size: 26.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));

            overlay
                .spawn((Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(8.0),
                    ..default()
                },))
                .with_children(|content| match view {
                    PauseMenuView::Root => build_root(content, fonts, localization),
                    PauseMenuView::Settings => {
                        build_settings_root(content, fonts, localization)
                    }
                    PauseMenuView::Category(category) => {
                        build_category(content, fonts, settings, category, localization)
                    }
                    PauseMenuView::SaveSlots => {
                        build_slot_picker(content, fonts, true, localization)
                    }
                    PauseMenuView::LoadSlots => {
                        build_slot_picker(content, fonts, false, localization)
                    }
                    PauseMenuView::ConfirmReset => {
                        build_reset_confirmation(content, fonts, localization)
                    }
                });

            overlay.spawn((
                Text::new(hint_of(view, localization)),
                TextFont {
                    font: fonts.medium.clone().into(),
                    font_size: 13.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
            ));
        });
}

/// Заголовок экрана.
fn title_of(view: PauseMenuView, loc: &Localization) -> &str {
    match view {
        PauseMenuView::Root => loc.get("ui.pause_title.text"),
        PauseMenuView::Settings => loc.get("ui.settings_title.text"),
        PauseMenuView::Category(category) => category.name(loc),
        PauseMenuView::SaveSlots => loc.get("ui.save_game_title.text"),
        PauseMenuView::LoadSlots => loc.get("ui.load_game_title.text"),
        PauseMenuView::ConfirmReset => loc.get("ui.reset_title.text"),
    }
}

/// Подсказка по ESC под меню.
fn hint_of(view: PauseMenuView, loc: &Localization) -> &str {
    match view {
        PauseMenuView::Root => loc.get("ui.hint_continue.text"),
        _ => loc.get("ui.hint_back.text"),
    }
}

/// Подпись слота в списке: дата из заголовка файла или «пусто».
pub(crate) fn slot_label(
    slot: u8,
    info: Option<&SaveHeader>,
    loc: &Localization,
) -> String {
    match info {
        Some(info) => {
            let clock = GameClock { tick: info.tick };
            let month = clock.month_name().id();
            let month_key = format!("month.{month}.name");
            let month_name = loc.get(&month_key);
            let time = format!(
                "{:02}:{:02}",
                clock.hour_of_day(),
                clock.minute_of_hour()
            );
            let year = (clock.year() + 1).to_string();
            let day = (clock.day_of_month() + 1).to_string();
            loc.format(
                "ui.slot_full.text",
                &[&slot.to_string(), &year, month_name, &day, &time],
            )
        }
        None => loc.format("ui.slot_empty.text", &[&slot.to_string()]),
    }
}

/// Корень меню: игровые действия.
fn build_root(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    loc: &Localization,
) {
    action_button(parent, fonts, loc.get("ui.continue.text"), MenuAction::Continue, style::TEXT);
    action_button(parent, fonts, loc.get("ui.open_settings.text"), MenuAction::OpenSettings, style::TEXT);
    action_button(parent, fonts, loc.get("ui.save_game.text"), MenuAction::OpenSaveSlots, style::TEXT);
    action_button(parent, fonts, loc.get("ui.load_game.text"), MenuAction::OpenLoadSlots, style::TEXT);
    action_button(parent, fonts, loc.get("ui.quit.text"), MenuAction::Quit, style::RED);
}

/// Экран выбора слота: 4 кнопки с датами, статус и «Назад».
/// Один и тот же список для записи и чтения; действие отличает клик.
fn build_slot_picker(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    save_mode: bool,
    loc: &Localization,
) {
    for slot in 1..=SAVE_SLOTS {
        let label = slot_label(slot, slot_info(slot).as_ref(), loc);
        let action = if save_mode {
            MenuAction::SaveToSlot(slot)
        } else {
            MenuAction::LoadFromSlot(slot)
        };
        slot_button(parent, fonts, &label, action, slot);
    }

    parent.spawn((
        Text::new(" "),
        TextFont {
            font: fonts.medium.clone().into(),
            font_size: 13.0.into(),
            ..default()
        },
        TextColor(style::TEXT_DIM),
        SaveStatusText,
    ));

    action_button(parent, fonts, loc.get("ui.back.text"), MenuAction::BackToRoot, style::TEXT);
}

/// Окно подтверждения сброса настроек: «Назад» (зелёная) и «Подтвердить»
/// (красная).
fn build_reset_confirmation(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    loc: &Localization,
) {
    parent.spawn((
        Text::new(loc.get("ui.reset_question.text")),
        TextFont {
            font: fonts.medium.clone().into(),
            font_size: 16.0.into(),
            ..default()
        },
        TextColor(style::TEXT),
    ));
    action_button(parent, fonts, loc.get("ui.confirm.text"), MenuAction::ConfirmReset, style::RED);
    action_button(parent, fonts, loc.get("ui.back.text"), MenuAction::BackToSettings, style::GREEN);
}

/// Кнопка слота с маркером на подписи: после записи подпись обновляется
/// на месте, без пересборки экрана.
fn slot_button(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    text: &str,
    action: MenuAction,
    slot: u8,
) {
    parent
        .spawn((
            Button,
            Node {
                width: Val::Px(480.0),
                height: Val::Px(40.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(style::SURFACE),
            BorderColor::all(style::BORDER),
            Outline::new(Val::Px(2.0), Val::Px(0.0), Color::NONE),
            MenuButton(action),
        ))
        .with_children(|b| {
            b.spawn((
                Text::new(text.to_string()),
                TextFont {
                    font: fonts.medium.clone().into(),
                    font_size: 16.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                SlotLabel(slot),
            ));
        });
}

/// Кнопка-строка на всю ширину меню. Общая с экранами настроек
/// (settings_window.rs строит ими свои категории).
pub(crate) fn action_button(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    text: &str,
    action: MenuAction,
    color: Color,
) {
    parent
        .spawn((
            Button,
            Node {
                width: Val::Px(480.0),
                height: Val::Px(40.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(style::SURFACE),
            BorderColor::all(style::BORDER),
            // Обводка подсветки: висит всегда с NONE, цвет ставит
            // система подсветки (вне layout — соседей не раздвигает).
            Outline::new(Val::Px(2.0), Val::Px(0.0), Color::NONE),
            MenuButton(action),
        ))
        .with_children(|b| {
            b.spawn((
                Text::new(text.to_string()),
                TextFont {
                    font: fonts.medium.clone().into(),
                    font_size: 17.0.into(),
                    ..default()
                },
                TextColor(color),
            ));
        });
}
