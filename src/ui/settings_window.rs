//! Экраны настроек пауз-меню: список категорий, «Геймплей», «Графика»,
//! «Звуки» (слайдеры громкости), «Управление» (перебиндивание клавиш),
//! сброс. Применяются сразу (без черновика: в ADEM нет тяжёлых пересборок
//! мира на смену настройки), файл перезаписывается при закрытии меню
//! (`pause_menu::close_menu`) и выходе из игры.
//!
//! Экраны встраиваются в общий каркас пауз-меню: навигация (ESC, кнопка
//! «Назад») и звуки остаются в `pause_menu.rs`, здесь — только содержимое
//! категорий, слайдеры и захват клавиш.

use bevy::input::{ButtonState, keyboard::KeyboardInput};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Outline, Pressed, RelativeCursorPosition, ScrollPosition};
use bevy::ui_widgets::Button;

use crate::app::audio::{SoundGate, UiSounds, play_menu_sound};
use crate::app::localization::Localization;
use crate::app::settings::{ControlAction, Settings, SoundBus, keycode_name};
use crate::app::state::WindowFocusState;
use crate::ui::pause_menu::{MenuAction, MenuFonts, PauseMenuRoot, PauseMenuView, action_button, rebuild_menu};
use crate::ui::style;
use crate::ui::widgets::scroll::{ScrollArea, scroll_area_node};

/// Категория настроек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsCategory {
    Gameplay,
    Graphics,
    Sounds,
    Controls,
    Language,
}

impl SettingsCategory {
    /// Ключ локализации подписи и заголовка категории.
    fn name_key(self) -> &'static str {
        match self {
            SettingsCategory::Gameplay => "ui.category_gameplay.text",
            SettingsCategory::Graphics => "ui.category_graphics.text",
            SettingsCategory::Sounds => "ui.category_sounds.text",
            SettingsCategory::Controls => "ui.category_controls.text",
            SettingsCategory::Language => "ui.category_language.text",
        }
    }

    /// Подпись и заголовок категории.
    pub fn name(self, loc: &Localization) -> &str {
        loc.get(self.name_key())
    }

    /// Все категории в порядке меню.
    pub const ALL: [SettingsCategory; 5] = [
        SettingsCategory::Gameplay,
        SettingsCategory::Graphics,
        SettingsCategory::Sounds,
        SettingsCategory::Controls,
        SettingsCategory::Language,
    ];
}

/// Кнопка привязки клавиши в «Управлении».
#[derive(Component, Clone, Copy, Debug)]
#[require(Hovered)]
pub struct BindButton(pub ControlAction);

/// Второй `Text` кнопки бинда — текущая клавиша. Маркер надёжнее
/// счётчика детей: добавление элементов внутрь кнопки не сдвинет текст.
#[derive(Component)]
pub struct BindLabelValue;

/// Кнопка, ожидающая назначение клавиши.
#[derive(Resource, Default, Debug)]
pub struct BindingCapture(pub Option<ControlAction>);

/// Полоса слайдера громкости: клик и перетаскивание меняют значение.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct SliderBar(pub VolumeSlider);

/// Заливка полосы слайдера (ширина — доля значения).
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct SliderFill(pub VolumeSlider);

/// Подпись слайдера: название + текущее значение.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct SliderLabel(pub VolumeSlider);

/// Какой слайдер громкости крутится.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VolumeSlider {
    Master,
    Bus(SoundBus),
    Unfocused,
}

impl VolumeSlider {
    /// Все слайдеры в порядке меню «Звуки».
    pub const ALL: [VolumeSlider; 6] = [
        VolumeSlider::Master,
        VolumeSlider::Bus(SoundBus::Ambient),
        VolumeSlider::Bus(SoundBus::Effect),
        VolumeSlider::Bus(SoundBus::Creature),
        VolumeSlider::Bus(SoundBus::Ui),
        VolumeSlider::Unfocused,
    ];

    /// Название в меню.
    fn name(self, loc: &Localization) -> &str {
        let key = match self {
            VolumeSlider::Master => "ui.volume_master.text",
            VolumeSlider::Bus(SoundBus::Ambient) => "ui.volume_ambient.text",
            VolumeSlider::Bus(SoundBus::Effect) => "ui.volume_effect.text",
            VolumeSlider::Bus(SoundBus::Creature) => "ui.volume_creature.text",
            VolumeSlider::Bus(SoundBus::Ui) => "ui.volume_ui.text",
            VolumeSlider::Unfocused => "ui.volume_unfocused.text",
        };
        loc.get(key)
    }

    /// Текущее значение, 0..1.
    fn get(self, s: &Settings) -> f32 {
        match self {
            VolumeSlider::Master => s.volume,
            VolumeSlider::Bus(SoundBus::Ambient) => s.volume_ambient,
            VolumeSlider::Bus(SoundBus::Effect) => s.volume_effect,
            VolumeSlider::Bus(SoundBus::Creature) => s.volume_creature,
            VolumeSlider::Bus(SoundBus::Ui) => s.volume_ui,
            VolumeSlider::Unfocused => s.volume_unfocused,
        }
    }

    /// Записывает значение (уже зажатое в 0..1).
    fn set(self, s: &mut Settings, value: f32) {
        match self {
            VolumeSlider::Master => s.volume = value,
            VolumeSlider::Bus(SoundBus::Ambient) => s.volume_ambient = value,
            VolumeSlider::Bus(SoundBus::Effect) => s.volume_effect = value,
            VolumeSlider::Bus(SoundBus::Creature) => s.volume_creature = value,
            VolumeSlider::Bus(SoundBus::Ui) => s.volume_ui = value,
            VolumeSlider::Unfocused => s.volume_unfocused = value,
        }
    }

    /// Подпись «Название: N%».
    fn label(self, s: &Settings, loc: &Localization) -> String {
        let percent = format!("{:.0}", self.get(s) * 100.0);
        loc.format("ui.slider_label.text", &[self.name(loc), &percent])
    }
}

// ---------- Действия настроек ----------

/// Выполняет действие кнопки настроек (тумблеры, циклы, категории, сброс).
/// Возвращает `false`, если действие не относится к настройкам — вызыватель
/// (`pause_menu::on_menu_button_activate`) обрабатывает свои сам.
/// Тексты тумблеров обновляются на месте, навигация перестраивает экран.
pub(crate) fn apply_settings_action(
    action: MenuAction,
    commands: &mut Commands,
    settings: &mut Settings,
    view: &mut PauseMenuView,
    roots: &Query<Entity, With<PauseMenuRoot>>,
    fonts: &MenuFonts,
    localization: &Localization,
    children: &Children,
    texts: &mut Query<&mut Text>,
) -> bool {
    match action {
        MenuAction::OpenCategory(category) => {
            *view = PauseMenuView::Category(category);
            rebuild_menu(commands, roots, *view, localization, settings, fonts);
        }
        MenuAction::BackToSettings => {
            *view = PauseMenuView::Settings;
            rebuild_menu(commands, roots, *view, localization, settings, fonts);
        }
        MenuAction::ResetSettings => {
            *view = PauseMenuView::ConfirmReset;
            rebuild_menu(commands, roots, *view, localization, settings, fonts);
        }
        MenuAction::TogglePauseOnFocusLoss => {
            settings.pause_on_focus_loss = !settings.pause_on_focus_loss;
            update_first_button_text(
                children,
                texts,
                focus_loss_label(settings, localization),
            );
        }
        MenuAction::ToggleAiButtonOnCapture => {
            settings.ai_button_on_capture = !settings.ai_button_on_capture;
            update_first_button_text(
                children,
                texts,
                ai_button_label(settings, localization),
            );
        }
        MenuAction::CycleFpsLimit => {
            settings.fps_limit = settings.fps_limit.next();
            update_first_button_text(children, texts, fps_label(settings, localization));
        }
        MenuAction::CycleWindowMode => {
            settings.window_mode = settings.window_mode.next();
            update_first_button_text(
                children,
                texts,
                window_mode_label(settings, localization),
            );
        }
        MenuAction::CycleAntialias => {
            settings.antialias = settings.antialias.next();
            update_first_button_text(
                children,
                texts,
                antialias_label(settings, localization),
            );
        }
        MenuAction::ToggleLighting => {
            settings.lighting = !settings.lighting;
            update_first_button_text(children, texts, lighting_label(settings, localization));
        }
        _ => return false,
    }
    true
}

/// Обновляет первый `Text`-потомок кнопки (подпись тумблеров и циклов).
fn update_first_button_text(children: &Children, texts: &mut Query<&mut Text>, text: String) {
    for child in children {
        if let Ok(mut t) = texts.get_mut(*child) {
            **t = text;
            break;
        }
    }
}

/// Подпись тумблера «Пауза при потере фокуса».
fn focus_loss_label(settings: &Settings, loc: &Localization) -> String {
    let value = if settings.pause_on_focus_loss {
        loc.get("ui.yes.text")
    } else {
        loc.get("ui.no.text")
    };
    loc.format("ui.pause_on_focus_loss.text", &[value])
}

fn ai_button_label(settings: &Settings, loc: &Localization) -> String {
    let value = if settings.ai_button_on_capture {
        loc.get("ui.enabled.text")
    } else {
        loc.get("ui.disabled.text")
    };
    loc.format("ui.ai_button_on_capture.text", &[value])
}

/// Подпись кнопки «Ограничение FPS».
fn fps_label(settings: &Settings, loc: &Localization) -> String {
    loc.format("ui.fps_limit.text", &[settings.fps_limit.name()])
}

/// Подпись кнопки «Режим окна».
fn window_mode_label(settings: &Settings, loc: &Localization) -> String {
    let key = match settings.window_mode {
        crate::app::settings::WindowModeSetting::Windowed => "ui.window_mode_windowed.text",
        crate::app::settings::WindowModeSetting::Borderless => "ui.window_mode_borderless.text",
        crate::app::settings::WindowModeSetting::Exclusive => "ui.window_mode_exclusive.text",
    };
    loc.format("ui.window_mode.text", &[loc.get(key)])
}

/// Подпись кнопки «Сглаживание».
fn antialias_label(settings: &Settings, loc: &Localization) -> String {
    let value = match settings.antialias {
        crate::app::settings::AntiAlias::Off => loc.get("ui.disabled.text"),
        other => other.name(),
    };
    loc.format("ui.antialias.text", &[value])
}

/// Подпись тумблера «Освещение».
fn lighting_label(settings: &Settings, loc: &Localization) -> String {
    let value = if settings.lighting {
        loc.get("ui.enabled.text")
    } else {
        loc.get("ui.disabled.text")
    };
    loc.format("ui.lighting.text", &[value])
}

// ---------- Слайдеры ----------

/// Слайдеры следуют за курсором: клик в точку полосы ставит значение
/// сразу, зажатая ЛКМ тянет дальше. Громкость пишется прямо в настройки:
/// `apply_volumes` слышит смену и двигает играющие источники.
///
/// Координата берётся абсолютной: `ComputedNode::normalize_point`
/// переводит курсор в доли полосы (−0.5 слева, 0.5 справа). Курсор окна —
/// в логических пикселях, а нода — в физических, отсюда множитель
/// `scale_factor` (как в штатном UI-пикинге bevy).
pub(crate) fn update_sliders(
    windows: Query<&Window>,
    mut commands: Commands,
    time: Res<Time>,
    sounds: Res<UiSounds>,
    mut gate: ResMut<SoundGate>,
    mut settings: ResMut<Settings>,
    localization: Res<Localization>,
    focus: Res<WindowFocusState>,
    bars: Query<(Entity, Has<Pressed>, &ComputedNode, &UiGlobalTransform, &SliderBar)>,
    mut texts: Query<&mut Text>,
    labels: Query<(Entity, &SliderLabel)>,
    fills: Query<(Entity, &SliderFill)>,
    mut nodes: Query<&mut Node>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let scale = window.scale_factor().max(f32::EPSILON);
    let cursor_phys = cursor * scale;

    for (_entity, pressed, computed, transform, bar) in &bars {
        // Тяга идёт только с зажатой ЛКМ на полосе.
        if !pressed {
            continue;
        }
        // Мимо полосы (нода без размера на первом кадре) — пропускаем.
        let Some(normalized) = computed.normalize_point(*transform, cursor_phys) else {
            continue;
        };
        let kind = bar.0;
        let value = (normalized.x + 0.5).clamp(0.0, 1.0);
        if refresh_slider_ui(kind, value, &mut settings, &localization, &mut texts, &labels, &fills, &mut nodes) {
            // Значение сдвинулось — короткий блип.
            play_menu_sound(&mut commands, &sounds.slider, &mut gate, &time, &settings, &focus);
        }
    }
}

/// Применяет значение слайдера и обновляет его подпись и заливку.
/// Пишет только при реальном сдвиге, иначе тяга дёргала бы переразметку
/// текста каждый кадр. Возвращает, сдвинулось ли значение (нужно звуку).
fn refresh_slider_ui(
    kind: VolumeSlider,
    value: f32,
    settings: &mut Settings,
    localization: &Localization,
    texts: &mut Query<&mut Text>,
    labels: &Query<(Entity, &SliderLabel)>,
    fills: &Query<(Entity, &SliderFill)>,
    nodes: &mut Query<&mut Node>,
) -> bool {
    let before = kind.get(settings);
    if (value - before).abs() <= f32::EPSILON {
        return false;
    }
    kind.set(settings, value);

    let text = kind.label(settings, localization);
    for (label_entity, label) in labels {
        if label.0 == kind
            && let Ok(mut t) = texts.get_mut(label_entity)
            && t.as_str() != text
        {
            **t = text.clone();
        }
    }
    let width = Val::Percent(value * 100.0);
    for (fill_entity, fill) in fills {
        if fill.0 == kind
            && let Ok(mut node) = nodes.get_mut(fill_entity)
            && node.width != width
        {
            node.width = width;
        }
    }
    true
}

// ---------- Захват клавиш для биндов ----------

/// Захват клавиши для бинда: первое нажатие (не повтор) назначается
/// действию, ESC отменяет. Работает только пока захват активен.
///
/// События вычитываются всегда (даже без активного захвата): иначе
/// зажатая до клика клавиша назначилась бы сама в следующем кадре.
/// Клавиши вне перебиндиваемого набора (F-ряд и т.п.) игнорируются:
/// кнопка остаётся в захвате, запись не «пачкается» неизвестным именем.
pub(crate) fn capture_keybind(
    mut events: MessageReader<KeyboardInput>,
    mut capture: ResMut<BindingCapture>,
    mut settings: ResMut<Settings>,
    mut binds: Query<(&BindButton, &Children, &mut BackgroundColor)>,
    mut texts: Query<&mut Text, With<BindLabelValue>>,
) {
    let mut pressed: Option<KeyCode> = None;
    for event in events.read() {
        if event.state == ButtonState::Pressed && !event.repeat {
            pressed = Some(event.key_code);
            break;
        }
    }
    let Some(action) = capture.0 else { return };
    let Some(code) = pressed else { return };
    if code == KeyCode::Escape {
        // Отмена — не выход: handle_escape при захвате молчит.
        capture.0 = None;
        return;
    }
    let name = keycode_name(code);
    if name == "?" {
        return;
    }
    settings.controls.set(action, code);
    capture.0 = None;
    // Клавиша на кнопке — Text с маркером BindLabelValue.
    for (button, children, mut bg) in &mut binds {
        if button.0 != action {
            continue;
        }
        bg.0 = style::SURFACE;
        for child in children {
            if let Ok(mut t) = texts.get_mut(*child)
                && t.as_str() != name
            {
                **t = name.to_string();
            }
        }
    }
}

// ---------- Отрисовка ----------

/// Корень настроек: категории, сброс, назад.
pub(crate) fn build_settings_root(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    loc: &Localization,
) {
    for category in SettingsCategory::ALL {
        action_button(parent, fonts, category.name(loc), MenuAction::OpenCategory(category), style::TEXT);
    }
    action_button(parent, fonts, loc.get("ui.reset_settings.text"), MenuAction::ResetSettings, style::RED);
    action_button(parent, fonts, loc.get("ui.back.text"), MenuAction::BackToRoot, style::TEXT);
}

/// Содержимое категории настроек.
pub(crate) fn build_category(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    settings: &Settings,
    category: SettingsCategory,
    loc: &Localization,
) {
    match category {
        SettingsCategory::Gameplay => {
            action_button(parent, fonts, &focus_loss_label(settings, loc), MenuAction::TogglePauseOnFocusLoss, style::TEXT);
            action_button(parent, fonts, &ai_button_label(settings, loc), MenuAction::ToggleAiButtonOnCapture, style::TEXT);
        }
        SettingsCategory::Graphics => {
            action_button(parent, fonts, &fps_label(settings, loc), MenuAction::CycleFpsLimit, style::TEXT);
            action_button(parent, fonts, &window_mode_label(settings, loc), MenuAction::CycleWindowMode, style::TEXT);
            action_button(parent, fonts, &antialias_label(settings, loc), MenuAction::CycleAntialias, style::TEXT);
            action_button(parent, fonts, &lighting_label(settings, loc), MenuAction::ToggleLighting, style::TEXT);
        }
        SettingsCategory::Sounds => {
            for kind in VolumeSlider::ALL {
                spawn_slider_row(parent, fonts, kind, settings, loc);
            }
        }
        SettingsCategory::Controls => {
            for action in ControlAction::ALL {
                spawn_bind_button(parent, fonts, action, settings, loc);
            }
        }
        SettingsCategory::Language => {
            let languages = loc.languages();
            let content_height = languages.len() as f32 * 40.0 + languages.len().saturating_sub(1) as f32 * 8.0;
            let height = content_height.clamp(40.0, 320.0);
            parent
                .spawn((
                    Node {
                        width: Val::Px(480.0),
                        height: Val::Px(height),
                        row_gap: Val::Px(8.0),
                        ..scroll_area_node()
                    },
                    ScrollPosition::default(),
                    RelativeCursorPosition::default(),
                    ScrollArea::default(),
                ))
                .with_children(|scroll| {
                    for index in 0..languages.len() {
                        action_button(
                            scroll,
                            fonts,
                            loc.language_name(index),
                            MenuAction::SetLanguage(index),
                            style::TEXT,
                        );
                    }
                });
        }
    }
    action_button(parent, fonts, loc.get("ui.back.text"), MenuAction::BackToSettings, style::TEXT);
}

/// Строка слайдера: подпись слева, полоса справа с заливкой.
fn spawn_slider_row(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    kind: VolumeSlider,
    settings: &Settings,
    loc: &Localization,
) {
    parent
        .spawn((Node {
            width: Val::Px(480.0),
            height: Val::Px(30.0),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            column_gap: Val::Px(12.0),
            ..default()
        },))
        .with_children(|row| {
            row.spawn((
                Text::new(kind.label(settings, loc)),
                TextFont {
                    font: fonts.medium.clone().into(),
                    font_size: 15.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                SliderLabel(kind),
            ));
            row.spawn((
                Button,
                Node {
                    width: Val::Px(220.0),
                    height: Val::Px(18.0),
                    border_radius: BorderRadius::all(Val::Px(5.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.08, 0.08, 0.08, 0.9)),
                BorderColor::all(style::BORDER),
                SliderBar(kind),
            ))
            .with_children(|bar| {
                bar.spawn((
                    Node {
                        width: Val::Percent(kind.get(settings) * 100.0),
                        height: Val::Percent(100.0),
                        border_radius: BorderRadius::all(Val::Px(5.0)),
                        ..default()
                    },
                    BackgroundColor(style::SURFACE_ACTIVE),
                    SliderFill(kind),
                ));
            });
        });
}

/// Ключ локализации подписи действия управления.
fn control_action_key(action: ControlAction) -> &'static str {
    match action {
        ControlAction::Pause => "ui.control_pause.text",
        ControlAction::TechMenu => "ui.control_tech_menu.text",
        ControlAction::SocialMenu => "ui.control_social_menu.text",
        ControlAction::CreativeMenu => "ui.control_creative_menu.text",
        ControlAction::Inventory => "ui.control_inventory.text",
        ControlAction::EditorBack => "ui.control_editor_back.text",
        ControlAction::ThrowItem => "ui.control_throw_item.text",
        ControlAction::ConstructionMenu => "ui.control_construction_menu.text",
        ControlAction::MoveUp => "ui.control_move_up.text",
        ControlAction::MoveDown => "ui.control_move_down.text",
        ControlAction::MoveLeft => "ui.control_move_left.text",
        ControlAction::MoveRight => "ui.control_move_right.text",
        ControlAction::DropItem => "ui.control_drop_item.text",
    }
}

/// Кнопка бинда: действие + текущая клавиша.
fn spawn_bind_button(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    action: ControlAction,
    settings: &Settings,
    loc: &Localization,
) {
    parent
        .spawn((
            Button,
            Node {
                width: Val::Px(480.0),
                height: Val::Px(40.0),
                padding: UiRect::horizontal(Val::Px(16.0)),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(style::SURFACE),
            BorderColor::all(style::BORDER),
            Outline::new(Val::Px(2.0), Val::Px(0.0), Color::NONE),
            BindButton(action),
        ))
        .with_children(|b| {
            b.spawn((
                Text::new(loc.get(control_action_key(action))),
                TextFont {
                    font: fonts.medium.clone().into(),
                    font_size: 16.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
            ));
            b.spawn((
                Text::new(keycode_name(settings.controls.key(action)).to_string()),
                TextFont {
                    font: fonts.medium.clone().into(),
                    font_size: 16.0.into(),
                    ..default()
                },
                TextColor(style::SURFACE_ACTIVE),
                BindLabelValue,
            ));
        });
}
