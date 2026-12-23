//! Обновление слотов, жителей, индикаторов и подсветки окон построек.

use crate::ui::{gender_key, social_role_key};

use super::*;

/// Перерисовка слотов всех открытых контейнеров через общий хелпер инспектора.
pub(crate) fn refresh_building_inspector(
    mut commands: Commands,
    state: Res<GameState>,
    icons: Res<UiIcons>,
    slots: Query<(&BuildingInspectorSlot, &Children)>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut Text, With<ItemSlotCount>>,
    mut scratch: Local<String>,
) {
    let Some(world) = state.world.as_ref() else {
        return;
    };
    // Пустой слот — прозрачная 1×1 текстура из `ImageNode::default()`.
    let empty_icon = ImageNode::default().image;
    // Слоты одного окна идут подряд: контейнер ищем один раз на окно.
    let mut cached_pos: Option<TilePos> = None;
    let mut cached_container = None;
    for (slot, children) in &slots {
        if cached_pos != Some(slot.pos) {
            cached_pos = Some(slot.pos);
            cached_container = containers::container_at(world, slot.pos);
        }
        let stack = cached_container.and_then(|container| container.get(slot.index));
        paint_item_slot(
            &mut commands,
            children,
            &mut images,
            &mut texts,
            &icons,
            stack,
            &empty_icon,
            &mut scratch,
        );
    }
}

/// Перерисовка списков жителей шалашей. Берёт заявленные места из мира,
/// показывает id/пол/возраст/роль и цветной статус; свободное место — «пусто».
/// Пишет текст и цвет только при реальном изменении.
pub(crate) fn refresh_hut_residents(
    state: Res<GameState>,
    localization: Res<Localization>,
    mut rows: Query<(&HutResidentText, &mut Text, &mut TextColor)>,
    mut scratch: Local<String>,
) {
    if rows.is_empty() {
        return;
    }
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let mut cached_pos: Option<TilePos> = None;
    let mut residents = [0_u64; HUT_CAPACITY];
    for (row, mut text, mut color) in &mut rows {
        if cached_pos != Some(row.pos) {
            cached_pos = Some(row.pos);
            residents = world.hut_residents(row.pos);
        }
        let id = residents[row.slot];
        let (want_text, want_color) = if row.status {
            if id == 0 {
                ("", style::TEXT_DIM)
            } else {
                let inside = world.entities.get(id).is_some_and(|entity| {
                    entity.state == EntityState::Lying && entity.pos.tile() == row.pos
                });
                if inside {
                    (localization.get("ui.inside.text"), style::GREEN)
                } else {
                    (localization.get("ui.outside.text"), style::RED)
                }
            }
        } else if id == 0 {
            (localization.get("ui.empty.text"), style::TEXT_DIM)
        } else {
            scratch.clear();
            if let Some(entity) = world.entities.get(id) {
                let role = entity.mind.as_ref().map_or_else(
                    || localization.get("ui.none.text").to_string(),
                    |mind| localization.get(social_role_key(mind.social_role)).to_string(),
                );
                let text = localization.format(
                    "ui.hut_resident_info.text",
                    &[
                        &id.to_string(),
                        localization.get(gender_key(entity.gender)),
                        &entity.age_years().to_string(),
                        &role,
                    ],
                );
                scratch.push_str(&text);
            } else {
                let text = localization.format(
                    "ui.hut_resident_only.text",
                    &[&id.to_string()],
                );
                scratch.push_str(&text);
            }
            (scratch.as_str(), style::TEXT)
        };
        if text.as_str() != want_text {
            text.0.clear();
            text.0.push_str(want_text);
        }
        if color.0 != want_color {
            color.0 = want_color;
        }
    }
}

/// Индикаторы печей (пламя/прогресс) во всех окнах построек.
pub(crate) fn refresh_building_indicators(
    state: Res<GameState>,
    clock: Res<ClockRes>,
    mut flames: Query<(&mut BackgroundColor, &BuildingFurnaceFlame)>,
    mut arrows: Query<(&mut Node, &BuildingFurnaceArrowFill)>,
) {
    if flames.is_empty() && arrows.is_empty() {
        return;
    }
    let Some(world) = state.world.as_ref() else {
        return;
    };
    let mut cached_pos: Option<TilePos> = None;
    let mut cached = None;
    for (mut background, marker) in &mut flames {
        if cached_pos != Some(marker.pos) {
            cached_pos = Some(marker.pos);
            cached = world
                .object_at(marker.pos)
                .and_then(|object| indicator_state(object.kind, marker.pos, &state, &clock));
        }
        let want = cached.map_or(Color::NONE, |(flame, _)| flame);
        if background.0 != want {
            background.0 = want;
        }
    }
    let mut cached_pos: Option<TilePos> = None;
    let mut cached = None;
    for (mut node, marker) in &mut arrows {
        if cached_pos != Some(marker.pos) {
            cached_pos = Some(marker.pos);
            cached = world
                .object_at(marker.pos)
                .and_then(|object| indicator_state(object.kind, marker.pos, &state, &clock));
        }
        let want = Val::Percent(cached.map_or(0.0, |(_, progress)| progress * 100.0));
        if node.width != want {
            node.width = want;
        }
    }
}

/// Рамка окон построек: активная у верхнего окна, пока поверх не открыты
/// окна инспектора существ (они лежат выше по z).
pub(crate) fn update_building_window_visual(
    ui: Res<BuildingInspectorUi>,
    inspector: Res<InspectorUi>,
    mut roots: Query<(Entity, &mut BorderColor), With<BuildingInspectorRoot>>,
) {
    let active = ui.active_root();
    let above = inspector.is_open();
    for (entity, mut border) in &mut roots {
        let want = BorderColor::all(if !above && Some(entity) == active {
            style::WINDOW_BORDER_ACTIVE
        } else {
            style::WINDOW_BORDER
        });
        if *border != want {
            *border = want;
        }
    }
}

/// Клик по кнопке «×» закрывает окно своей постройки.
pub(crate) fn on_close_activated(
    activate: On<Activate>,
    buttons: Query<&WindowCloseButton>,
    mut ui: ResMut<BuildingInspectorUi>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    ui.close_root(button.root);
}
