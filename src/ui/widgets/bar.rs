//! Виджет полосы характеристики: подпись слева, числовое значение и шкала
//! справа. Маркеры заполнения и текста задаёт вызывающее окно.

use bevy::prelude::*;
use bevy::text::{Justify, TextLayout};

use crate::ui::UiFont;
use crate::ui::style;

/// Форматирует числовую подпись полосы: `текущее / максимум`.
pub(crate) fn format_bar_value(value: f32, max: f32) -> String {
    format!("{value:.0} / {max:.0}")
}

/// Создаёт полосу характеристики в `panel`. Маркеры `F` и `V` ставятся на
/// заливку и текстовое значение, чтобы окно могло обновлять их само.
pub(crate) fn spawn_stat_bar<F: Component, V: Component>(
    panel: &mut ChildSpawnerCommands,
    font: &UiFont,
    label: &str,
    value: f32,
    max: f32,
    color: Color,
    fill_marker: F,
    value_marker: V,
) {
    let ratio = if max > 0.0 {
        (value / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let value_label = format_bar_value(value, max);
    panel
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                Text::new(label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 12.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
                Node {
                    width: Val::Px(92.0),
                    ..default()
                },
            ));
            // Число прижато к правому краю своей колонки, то есть располагается вплотную слева от полоски.
            row.spawn((
                Text::new(value_label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 12.0.into(),
                    ..default()
                },
                TextColor(style::TEXT),
                TextLayout::justify(Justify::Right),
                Node {
                    width: Val::Px(64.0),
                    ..default()
                },
                value_marker,
            ));
            row.spawn((
                Node {
                    flex_grow: 1.0,
                    height: Val::Px(11.0),
                    border_radius: BorderRadius::all(Val::Px(style::BAR_RADIUS)),
                    ..default()
                },
                BackgroundColor(style::BAR_TRACK),
            ))
            .with_children(|bar| {
                bar.spawn((
                    Node {
                        width: Val::Percent(ratio * 100.0),
                        height: Val::Percent(100.0),
                        border_radius: BorderRadius::all(Val::Px(style::BAR_RADIUS)),
                        ..default()
                    },
                    BackgroundColor(color),
                    fill_marker,
                ));
            });
        });
}
