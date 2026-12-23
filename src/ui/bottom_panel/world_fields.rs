//! Поля мира справа на панели: размер мира и сид. Pending-текст живёт
//! в виджете до Enter; Escape откатывает ввод, без фокуса поле показывает
//! применённое значение. Применение перегенерирует мир целиком.

use std::fmt::Write as _;

use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, TextCursorStyle, TextEdit, TextLayout};
use bevy::ui_widgets::TextInput;

use crate::app::generation::{WorldGeneration, request_world};
use crate::app::state::{ClockRes, GameState};
use crate::simulation::world::WorldSize;
use crate::ui::UiFont;
use crate::ui::style;

use super::{column_node, row_node};

/// Маркер поля ввода размера мира.
#[derive(Component)]
pub(crate) struct WorldSizeInput;

/// Маркер поля ввода сида мира.
#[derive(Component)]
pub(crate) struct WorldSeedInput;

/// Ссылка на текст подписи сида мира.
#[derive(Component)]
pub(crate) struct WorldSeedLabel;

/// Ссылка на текст подписи размера мира (показывает применённое значение).
#[derive(Component)]
pub(crate) struct WorldSizeLabel;

/// Десятичный текст применённого значения поля: пересобирается только при
/// смене значения, поэтому сравнение с содержимым поля не аллоцирует.
#[derive(Default)]
pub(super) struct CommittedText {
    value: Option<u64>,
    text: String,
}

impl CommittedText {
    fn get(&mut self, value: u64) -> &str {
        if self.value != Some(value) {
            self.value = Some(value);
            self.text.clear();
            let _ = write!(&mut self.text, "{value}");
        }
        &self.text
    }
}

/// Спавнит столбец полей «Мир» и «Сид» (вызывает `spawn_bottom_panel`).
pub(crate) fn spawn_world_fields(
    panel: &mut ChildSpawnerCommands,
    state: &GameState,
    font: &UiFont,
) {
    panel.spawn(column_node()).with_children(|col| {
        col.spawn(row_node()).with_children(|size| {
            size.spawn((
                Text::new(format!("Мир: {}", state.world_size.label())),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 14.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                WorldSizeLabel,
            ));

            let mut editable = EditableText::new(state.world_size.tiles().to_string());
            editable.max_characters = Some(5);
            size.spawn((
                Node {
                    width: Val::Px(76.0),
                    padding: UiRect::all(Val::Px(7.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(style::SURFACE),
                BorderColor::from(style::BORDER),
                editable,
                EditableTextFilter::new(|c| c.is_ascii_digit()),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                TabIndex(0),
                TextInput,
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 14.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                WorldSizeInput,
            ));
        });

        col.spawn(row_node()).with_children(|seed_row| {
            seed_row.spawn((
                Text::new(format!("Сид: {}", state.seed)),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 14.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                WorldSeedLabel,
            ));

            let mut editable = EditableText::new(state.seed.to_string());
            editable.max_characters = Some(20);
            seed_row.spawn((
                Node {
                    width: Val::Px(120.0),
                    padding: UiRect::all(Val::Px(7.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(style::SURFACE),
                BorderColor::from(style::BORDER),
                editable,
                EditableTextFilter::new(|c| c.is_ascii_digit()),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                TabIndex(0),
                TextInput,
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 14.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                WorldSeedInput,
            ));
        });
    });
}

/// Поле ввода размера мира: pending-текст живёт в виджете до применения.
///
/// Enter — применить (значение зажимается в лимиты мира и округляется до
/// кратности чанку, мир перегенерируется в фоновом потоке). Escape — отменить
/// ввод и вернуть применённое значение. Без фокуса поле всегда показывает
/// применённый размер; во время генерации подпись добавляет «→ размер
/// (генерация…)».
pub(crate) fn handle_world_size_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<GameState>,
    mut generation: ResMut<WorldGeneration>,
    clock: Res<ClockRes>,
    focus: Res<InputFocus>,
    mut inputs: Query<(Entity, &mut EditableText), With<WorldSizeInput>>,
    mut size_label: Query<&mut Text, With<WorldSizeLabel>>,
    mut label_key: Local<Option<(WorldSize, Option<WorldSize>)>>,
    mut label_text: Local<String>,
    mut committed: Local<CommittedText>,
) {
    // Подпись отражает применённый размер; во время генерации добавляется
    // индикатор, чтобы было видно, что запрос ещё строится в фоне.
    let requested = generation.requested;
    let key = (state.world_size, requested.map(|request| request.size));
    if *label_key != Some(key) {
        *label_key = Some(key);
        let text = &mut *label_text;
        text.clear();
        let side = state.world_size.tiles();
        let _ = write!(text, "Мир: {side}×{side}");
        if let Some(request) = requested {
            let side = request.size.tiles();
            let _ = write!(text, " → {side}×{side} (генерация…)");
        }
        for t in &mut size_label {
            crate::ui::set_text_if_neq(t, text);
        }
    }

    let Ok((entity, editable)) = inputs.single_mut() else {
        return;
    };
    let committed = committed.get(state.world_size.tiles().into());
    handle_world_field(
        &keys,
        &focus,
        entity,
        editable,
        committed,
        |text| text.parse::<u32>().ok(),
        |side| {
            let size = WorldSize::new(side);
            // Запрос уходит в фоновый поток; повторный Enter с теми же
            // параметрами не перезапускает карту, смена — отменяет уже
            // идущую генерацию. Сид берётся из pending:
            // если уже строится другой размер, ввод размера не должен
            // откатывать его на применённый старый сид.
            let seed = generation.pending_params(&state).seed;
            request_world(&mut state, &mut generation, size, seed, clock.0.tick);
            size.tiles().to_string()
        },
    );
}

/// Поле ввода сида мира: применяется по Enter.
pub(crate) fn handle_world_seed_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<GameState>,
    mut generation: ResMut<WorldGeneration>,
    clock: Res<ClockRes>,
    focus: Res<InputFocus>,
    mut inputs: Query<(Entity, &mut EditableText), With<WorldSeedInput>>,
    mut seed_label: Query<&mut Text, With<WorldSeedLabel>>,
    mut label_key: Local<Option<(u64, Option<u64>)>>,
    mut label_text: Local<String>,
    mut committed: Local<CommittedText>,
) {
    let requested = generation.requested;
    let key = (state.seed, requested.map(|request| request.seed));
    if *label_key != Some(key) {
        *label_key = Some(key);
        let text = &mut *label_text;
        text.clear();
        let _ = write!(text, "Сид: {}", state.seed);
        if let Some(request) = requested {
            let _ = write!(text, " → {}", request.seed);
        }
        for t in &mut seed_label {
            crate::ui::set_text_if_neq(t, text);
        }
    }

    let Ok((entity, editable)) = inputs.single_mut() else {
        return;
    };
    let committed = committed.get(state.seed);
    handle_world_field(
        &keys,
        &focus,
        entity,
        editable,
        committed,
        |text| text.parse::<u64>().ok(),
        |seed| {
            let size = generation.pending_params(&state).size;
            request_world(&mut state, &mut generation, size, seed, clock.0.tick);
            seed.to_string()
        },
    );
}

/// Общий каркас полей ввода «размер мира»/«сид»: pending-текст живёт в
/// виджете до Enter, Escape откатывает, без фокуса поле показывает
/// применённое значение. Разные у полей только тип значения (`parse`) и
/// `apply`, который применяет его и возвращает новый текст для поля.
///
/// `EditableText` берётся как `Mut`, чтобы чтение буфера и сравнение без
/// сброса не помечали компонент изменённым каждый кадр.
fn handle_world_field<T>(
    keys: &ButtonInput<KeyCode>,
    focus: &InputFocus,
    entity: Entity,
    mut editable: Mut<'_, EditableText>,
    committed: &str,
    parse: fn(&str) -> Option<T>,
    apply: impl FnOnce(T) -> String,
) {
    if focus.get() != Some(entity) {
        // Отменённый/неприменённый ввод не сохраняем.
        if editable.value() != committed {
            reset_editable(&mut editable, committed);
        }
        return;
    }

    if keys.just_pressed(KeyCode::Enter) {
        let value = editable.value().to_string();
        match parse(value.trim()) {
            // Пустое поле или превышение разрядности откатывает ввод.
            Some(value) => {
                let applied = apply(value);
                reset_editable(&mut editable, &applied);
            }
            None => reset_editable(&mut editable, committed),
        }
    } else if keys.just_pressed(KeyCode::Escape) {
        reset_editable(&mut editable, committed);
    }
}

/// Сбрасывает текстовое поле на значение: pending-правки стираются,
/// курсор — в конец.
pub(crate) fn reset_editable(editable: &mut EditableText, value: &str) {
    editable.pending_edits.clear();
    editable.pending_paste = None;
    editable.editor_mut().set_text(value);
    // Курсор в конец — то же, что делает EditableText::new.
    editable.queue_edit(TextEdit::TextEnd(false));
}
