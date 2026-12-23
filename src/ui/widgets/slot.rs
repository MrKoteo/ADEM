//! Виджет слота предмета: рамка, иконка, необязательная подпись, счётчик
//! стека и подсветка наведения. Используется окнами инспекторов.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use crate::simulation::items::ItemStack;
use crate::ui::UiFont;
use crate::ui::bottom_panel::{FitDone, FitIcon};
use crate::ui::icons::UiIcons;
use crate::ui::inventory::{ICON_BOX, SLOT_SIZE};
use crate::ui::style;

/// Маркер текста-счётчика внутри слота.
#[derive(Component)]
pub(crate) struct ItemSlotCount;

/// Маркер слота для подсветки наведения.
#[derive(Component)]
pub(crate) struct ItemSlotVisual;

/// Создаёт слот предмета с маркером `M` (владелец слота) внутри `row`.
pub(crate) fn spawn_item_slot<M: Component>(
    row: &mut ChildSpawnerCommands,
    font: &UiFont,
    marker: M,
    scale: f32,
    label: &str,
) {
    let size = SLOT_SIZE * scale;
    row.spawn((
        Button,
        Node {
            width: Val::Px(size),
            height: Val::Px(size),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(style::SLOT_RADIUS)),
            ..default()
        },
        BackgroundColor(style::SLOT_BACKGROUND),
        BorderColor::all(style::BORDER),
        Hovered::default(),
        ItemSlotVisual,
        marker,
    ))
    .with_children(|slot| {
        if !label.is_empty() {
            slot.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(3.0),
                    top: Val::Px(1.0),
                    ..default()
                },
                Text::new(label),
                TextFont {
                    font: font.0.clone().into(),
                    font_size: 10.0.into(),
                    ..default()
                },
                TextColor(style::TEXT_DIM),
            ));
        }
        slot.spawn((ImageNode::default(), Node::default()))
            .insert(FitIcon {
                box_px: ICON_BOX * scale,
            });
        slot.spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(3.0),
                bottom: Val::Px(2.0),
                ..default()
            },
            Text::new(String::new()),
            TextFont {
                font: font.0.clone().into(),
                font_size: 11.0.into(),
                ..default()
            },
            TextColor(style::TEXT),
            ItemSlotCount,
        ));
    });
}

/// Обновляет иконку и счётчик содержимого слота: пишет только при реальном
/// изменении, чтобы не дёргать разметку и лишние клоны хендлов.
pub(crate) fn paint_item_slot(
    commands: &mut Commands,
    children: &Children,
    images: &mut Query<&mut ImageNode>,
    texts: &mut Query<&mut Text, With<ItemSlotCount>>,
    icons: &UiIcons,
    stack: Option<ItemStack>,
    empty_icon: &Handle<Image>,
    scratch: &mut String,
) {
    for child in children.iter() {
        if let Ok(mut image) = images.get_mut(child) {
            let want_icon = stack
                .map(|stack| icons.item(stack.kind))
                .unwrap_or(empty_icon);
            if &image.image != want_icon {
                image.image = want_icon.clone();
                commands.entity(child).remove::<FitDone>();
            }
        }
        if let Ok(mut text) = texts.get_mut(child) {
            scratch.clear();
            if let Some(stack) = stack.filter(|stack| stack.count > 1) {
                use std::fmt::Write as _;
                let _ = write!(scratch, "{}", stack.count);
            }
            if text.as_str() != scratch.as_str() {
                text.0.clear();
                text.0.push_str(scratch);
            }
        }
    }
}

/// Подсветка наведения на слотах предметов.
pub(crate) fn update_slot_visuals(
    mut slots: Query<(&Hovered, &mut BackgroundColor, &mut BorderColor), With<ItemSlotVisual>>,
) {
    for (hovered, mut background, mut border) in &mut slots {
        let hovered = hovered.get();
        let want_bg = if hovered {
            style::SLOT_HOVER
        } else {
            style::SLOT_BACKGROUND
        };
        if background.0 != want_bg {
            background.0 = want_bg;
        }
        let want_border = BorderColor::all(if hovered {
            style::SLOT_BORDER_HOVER
        } else {
            style::BORDER
        });
        if *border != want_border {
            *border = want_border;
        }
    }
}
