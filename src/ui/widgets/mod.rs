//! Общие UI-виджеты: слоты предметов, полосы характеристик и прокручиваемые
//! области. Инспектор и другие окна используют их как готовые элементы, а
//! собственные системы виджетов обслуживают наведение и колесо мыши.

pub(crate) mod bar;
pub(crate) mod scroll;
pub(crate) mod slot;
#[cfg(test)]
pub(crate) mod text_input;

use bevy::prelude::*;

/// Занято ли колесо мыши прокручиваемым виджетом в этом кадре. Камера и
/// хотбар проверяют флаг, чтобы колесо не меняло зум/слот при наведении
/// на прокручиваемую область.
#[derive(Resource, Default)]
pub struct WheelOwnedByUi(pub bool);

pub struct WidgetsPlugin;

impl Plugin for WidgetsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WheelOwnedByUi>().add_systems(
            Update,
            (
                scroll::scroll_widgets
                    .before(crate::app::camera::zoom_system)
                    .before(crate::ui::hotbar::handle_hotbar_wheel),
                slot::update_slot_visuals,
            ),
        );
    }
}
