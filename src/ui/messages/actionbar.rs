//! Actionbar: строка сообщений над хотбаром с последовательным показом,
//! паузой показа и плавным затуханием. Работает по реальному времени и
//! продолжает обновляться на паузе симуляции.

use std::collections::VecDeque;

use bevy::prelude::*;

use crate::app::state::GameState;
use crate::ui::style;
use crate::ui::{UiFont, set_text_if_neq};

/// Длительность показа сообщения до начала затухания, секунды.
pub const ACTIONBAR_SHOW_SECS: f32 = 2.0;
/// Длительность плавного исчезновения, секунды.
pub const ACTIONBAR_FADE_SECS: f32 = 0.5;
/// Максимальное число ожидающих сообщений в очереди.
pub const ACTIONBAR_MAX_QUEUE: usize = 5;

struct ActiveMessage {
    text: String,
    elapsed: f32,
}

/// Очередь и текущее сообщение actionbar.
#[derive(Resource, Default)]
pub struct ActionbarUi {
    queue: VecDeque<String>,
    current: Option<ActiveMessage>,
    last_world_epoch: Option<u64>,
}

impl ActionbarUi {
    /// Ставит сообщение в очередь; при переполнении вытесняется самое старое.
    pub fn push(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        while self.queue.len() >= ACTIONBAR_MAX_QUEUE {
            self.queue.pop_front();
        }
        self.queue.push_back(text);
    }

    /// Сбрасывает очередь и текущее сообщение.
    pub fn clear(&mut self) {
        self.queue.clear();
        self.current = None;
    }

    /// Продвигает таймер на `delta_secs` реального времени.
    pub fn tick(&mut self, delta_secs: f32) {
        if self.current.is_none() {
            self.current = self.queue.pop_front().map(|text| ActiveMessage {
                text,
                elapsed: 0.0,
            });
        }
        let Some(current) = self.current.as_mut() else {
            return;
        };
        current.elapsed += delta_secs.max(0.0);
        if current.elapsed >= ACTIONBAR_SHOW_SECS + ACTIONBAR_FADE_SECS {
            self.current = self.queue.pop_front().map(|text| ActiveMessage {
                text,
                elapsed: 0.0,
            });
        }
    }

    /// Текст и прозрачность для отображения.
    pub fn visible(&self) -> Option<(&str, f32)> {
        let current = self.current.as_ref()?;
        let alpha = if current.elapsed <= ACTIONBAR_SHOW_SECS {
            1.0
        } else {
            let remaining =
                (ACTIONBAR_SHOW_SECS + ACTIONBAR_FADE_SECS - current.elapsed).max(0.0);
            remaining / ACTIONBAR_FADE_SECS
        }
        .clamp(0.0, 1.0);
        Some((&current.text, alpha))
    }
}

pub struct ActionbarPlugin;

impl Plugin for ActionbarPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActionbarUi>()
            .add_systems(Startup, spawn_actionbar)
            .add_systems(Update, update_actionbar);
    }
}

#[derive(Component)]
pub(crate) struct ActionbarText;

fn spawn_actionbar(mut commands: Commands, font: Res<UiFont>) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(0.0),
                right: Val::Percent(0.0),
                bottom: Val::Percent(3.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                padding: UiRect::bottom(Val::Px(72.0)),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(""),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 16.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                Pickable::IGNORE,
                ActionbarText,
            ));
        });
}

pub(crate) fn update_actionbar(
    time: Res<Time>,
    state: Res<GameState>,
    mut actionbar: ResMut<ActionbarUi>,
    mut texts: Query<(&mut Text, &mut TextColor), With<ActionbarText>>,
) {
    if actionbar.last_world_epoch != Some(state.world_epoch) {
        actionbar.last_world_epoch = Some(state.world_epoch);
        actionbar.clear();
    }
    actionbar.tick(time.delta_secs());
    let (want_text, want_alpha) = actionbar.visible().unwrap_or(("", 0.0));
    let base = style::TEXT.to_srgba();
    let want_color = Color::srgba(base.red, base.green, base.blue, base.alpha * want_alpha);
    for (text, mut color) in &mut texts {
        set_text_if_neq(text, want_text);
        if color.0 != want_color {
            color.0 = want_color;
        }
    }
}
