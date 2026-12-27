//! UI: нижняя панель, FPS-счётчик, модальные меню, инвентарь, станции.

pub mod bottom_panel;
pub mod building_menu;
pub mod construction;
pub mod creative;
pub mod crucible;
pub mod fps;
pub mod generation_menu;
pub mod health;
pub mod hotbar;
pub mod hut_menu;
pub mod icons;
pub mod inspector;
pub mod inventory;
pub mod loading;
pub mod manual_processing;
pub mod menu_bg;
pub mod menus;
pub mod messages;
pub mod mine_menu;
pub mod settings_window;
pub mod pause_menu;
pub mod stations;
pub mod style;
pub mod tooltip;
pub mod widgets;
pub mod window;

use bevy::ecs::system::SystemParam;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::ui_widgets::TextInput;

pub use inventory::CraftBookRes;

/// Ресурс с хэндлом шрифта, чтобы все тексты использовали FiraSans-Medium.
#[derive(Resource)]
pub struct UiFont(pub Handle<Font>);

/// Проверяет, находится ли фокус в текстовом поле ввода.
/// Глобальные хоткеи (пауза, меню) во время набора не должны срабатывать.
pub fn text_input_focused(focus: &InputFocus, inputs: &Query<(), With<TextInput>>) -> bool {
    matches!(focus.get(), Some(entity) if inputs.contains(entity))
}

/// Маркер корневого узла UI, перекрывающего ввод по карте: клики ЛКМ
/// поверх таких панелей не должны ставить тайлы и добывать ресурсы.
#[derive(Component)]
pub struct BlocksWorldInput;

/// Любое активное перетаскивание в UI: предмета, окна или виджета.
/// Мир не должен принимать ввод, пока курсор занят перетаскиванием.
#[derive(SystemParam)]
pub struct UiDragBlockers<'w, 's> {
    inventory: Res<'w, inventory::InventoryUi>,
    station: Res<'w, stations::StationUi>,
    crucible: Res<'w, crucible::CrucibleUi>,
    manual: Res<'w, manual_processing::ManualProcessingUi>,
    creative: Res<'w, creative::CreativeUi>,
    inspector: Res<'w, inspector::InspectorUi>,
    building: Res<'w, inspector::BuildingInspectorUi>,
    _marker: std::marker::PhantomData<&'s ()>,
}

impl UiDragBlockers<'_, '_> {
    /// Идёт ли сейчас перетаскивание в UI.
    pub fn is_dragging(&self) -> bool {
        self.inventory.drag.is_some()
        || self.station.drag.is_some()
        || self.crucible.drag.is_some()
        || self.crucible.window_drag.is_some()
        || self.manual.window_drag.is_some()
        || self.creative.is_dragging()
        || self.inspector.is_dragging()
        || self.building.is_dragging()
    }
}

/// Перезаписывает текст только при изменении. Лишний `format!` + запись
/// в `Text` заставляет bevy заново размечать глифы каждый кадр — подписи,
/// обновляющиеся «на всякий случай», пишут через этот хелпер.
/// (Для прочих компонентов есть штатный `Mut::set_if_neq`.)
pub fn set_text_if_neq(mut text: Mut<'_, Text>, want: &str) {
    if text.as_str() != want {
        **text = want.to_string();
    }
}

/// Накрывает ли курсор (в логических пикселях окна) узел UI. Общее ядро
/// всех хит-тестов UI (`cursor_over_ui`, тултипы, слоты инвентаря):
/// прямоугольники берутся из вычисленной разметки в физических пикселях,
/// позиция курсора переводится в физические — так же, как в пикинге bevy.
pub fn cursor_over_node(
    window: &Window,
    computed: &ComputedNode,
    transform: &UiGlobalTransform,
    cursor: Vec2,
) -> bool {
    let scale = window.scale_factor().max(f32::EPSILON);
    let cursor_phys = cursor * scale;
    computed
        .normalize_point(*transform, cursor_phys)
        .is_some_and(|p| p.x.abs() <= 0.5 && p.y.abs() <= 0.5)
}

/// Ключ локализации пола существа.
pub(crate) fn gender_key(gender: crate::simulation::Gender) -> &'static str {
    use crate::simulation::Gender;
    match gender {
        Gender::Male => "gender.male.name",
        Gender::Female => "gender.female.name",
    }
}

/// Ключ локализации социальной роли.
pub(crate) fn social_role_key(role: crate::simulation::SocialRole) -> &'static str {
    use crate::simulation::SocialRole;
    match role {
        SocialRole::Unassigned => "role.unassigned.name",
        SocialRole::Hunter => "role.hunter.name",
        SocialRole::Gatherer => "role.gatherer.name",
        SocialRole::Builder => "role.builder.name",
        SocialRole::Farmer => "role.farmer.name",
        SocialRole::Cook => "role.cook.name",
    }
}

/// Есть ли курсор над узлом с маркером `BlocksWorldInput`.
/// Скрытые узлы (`Visibility::Hidden`, например панель строительства
/// при выбранной постройке) ввод не перехватывают, как и в штатном
/// пикинге bevy.
pub fn cursor_over_ui(
    window: &Window,
    blockers: &Query<(&ComputedNode, &UiGlobalTransform, &Visibility), With<BlocksWorldInput>>,
) -> bool {
    let Some(cursor) = window.cursor_position() else {
        return false;
    };
    for (computed, transform, visibility) in blockers {
        if *visibility == Visibility::Hidden {
            continue;
        }
        if cursor_over_node(window, computed, transform, cursor) {
            return true;
        }
    }
    false
}

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        // PreStartup: `UiFont` должен существовать до систем Startup,
        // которые его читают. Иконки грузит общий реестр рендера.
        app.add_systems(PreStartup, load_font)
            .add_plugins(widgets::WidgetsPlugin)
            .add_plugins(fps::FpsPlugin)
            .add_plugins(generation_menu::GenerationMenuPlugin)
            .add_plugins(bottom_panel::BottomPanelPlugin)
            .add_plugins(menus::MenusPlugin)
            .add_plugins(pause_menu::PauseMenuPlugin)
            .add_plugins(creative::CreativePlugin)
            .add_plugins(inventory::InventoryPlugin)
            .add_plugins(health::HealthPlugin)
            .add_plugins(hotbar::HotbarPlugin)
            .add_plugins(hut_menu::HutMenuPlugin)
            .add_plugins(mine_menu::MineMenuPlugin)
            .add_plugins(messages::MessagesPlugin)
            .add_plugins(construction::ConstructionPlugin)
            .add_plugins(stations::StationPlugin)
            .add_plugins(crucible::CruciblePlugin)
            .add_plugins(manual_processing::ManualProcessingPlugin)
            .add_plugins(inspector::InspectorPlugin)
            .add_plugins(loading::LoadingPlugin)
            .add_plugins(tooltip::TooltipPlugin)
            .add_systems(
                Update,
                window::clamp_floating_windows
                    .after(inspector::InspectorSystems)
                    .after(creative::CreativeSystems),
            );
    }
}

/// Загружает шрифт из `assets/fonts/FiraSans-Medium.ttf`.
fn load_font(mut commands: Commands, assets: Res<AssetServer>) {
    commands.insert_resource(UiFont(assets.load("fonts/FiraSans-Medium.ttf")));
}
