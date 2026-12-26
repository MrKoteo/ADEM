//! FPS-счётчик, игровая дата и температура в левом верхнем углу,
//! обновляются раз в 0.5 секунды. F3 переключает
//! расширенный режим: добавляются время тика и метрики рендера
//! (ARCHITECTURE 10), чтобы не занимать экран в обычной игре.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;

use crate::app::camera::viewport_center_tile;
use crate::app::localization::Localization;
use crate::app::state::{ClockRes, GameState, SchedulerRes, TickTiming};
use crate::rendering::RenderMetrics;
use crate::rendering::isometric::HEIGHT_WORLD_UNIT;
use crate::simulation::heightmap::SEA_LEVEL;
use crate::simulation::moon;
use crate::simulation::world::TILE_SIZE;
use crate::ui::{style, text_input_focused};
use crate::ui::UiFont;

pub struct FpsPlugin;

impl Plugin for FpsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(FpsCounter::new())
            .add_systems(Startup, spawn_fps_text)
            .add_systems(Update, update_fps);
    }
}

#[derive(Resource)]
struct FpsCounter {
    frames: u32,
    timer: Timer,
    current_fps: f32,
    /// Кэш оценки ОЗУ мира и планировщика (дорогой обход чанков — не чаще раза в секунду).
    memory_bytes: Option<u64>,
    memory_age: f32,
}

impl FpsCounter {
    fn new() -> Self {
        Self {
            frames: 0,
            timer: Timer::from_seconds(0.5, TimerMode::Repeating),
            current_fps: 0.0,
            memory_bytes: None,
            memory_age: 0.0,
        }
    }
}

#[derive(Component)]
struct FpsText;

/// Создаёт текстовый узел FPS в верхнем левом углу.
fn spawn_fps_text(
    mut commands: Commands,
    font: Res<UiFont>,
    localization: Res<Localization>,
) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(8.0),
            left: Val::Px(8.0),
            padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(style::BACKGROUND),
        children![(
            Text::new(localization.format("ui.fps_line.text", &["--"])),
            TextFont {
                font: font.0.clone().into(),
                font_size: 14.0.into(),
                ..default()
            },
            TextColor(style::TEXT),
            FpsText,
        )],
    ));
}

/// Считает кадры и раз в 0.5 с обновляет текст. Обычный режим: FPS, дата,
/// температура. Расширенный (F3): плюс время тика и метрики рендера —
/// dirty-события по каналам, перестройки блоков, время сборки мешей,
/// видимые блоки и спрайты.
fn update_fps(
    time: Res<Time>,
    mut fps: ResMut<FpsCounter>,
    clock: Res<ClockRes>,
    timing: Res<TickTiming>,
    state: Res<GameState>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    sched: Res<SchedulerRes>,
    localization: Res<Localization>,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<bevy::ui_widgets::TextInput>>,
    mut metrics: ResMut<RenderMetrics>,
    mut extended: Local<bool>,
    mut text: Query<&mut Text, With<FpsText>>,
) {
    // F3 переключает режим; в текстовых полях не срабатывает (как хоткеи).
    if keys.just_pressed(KeyCode::F3) && !text_input_focused(&focus, &text_inputs) {
        *extended = !*extended;
        fps.memory_bytes = None;
        fps.memory_age = 0.0;
    }
    // Рендер не обходит детей блоков, пока расширенная панель закрыта.
    metrics.extended = *extended;

    fps.frames = fps.frames.saturating_add(1);
    if fps.timer.tick(time.delta()).just_finished() {
        let secs = fps.timer.duration().as_secs_f32();
        fps.current_fps = fps.frames as f32 / secs;
        fps.frames = 0;

        let clock = &clock.0;
        // Тайл под центром камеры с учётом высоты рельефа: луч через центр
        // экрана пересекает видимую поверхность, а не плоскость под ней.
        let center_tile = state.world.as_ref().and_then(|world| {
            let (camera, transform) = cameras.single().ok()?;
            viewport_center_tile(camera, transform, world)
        });
        // Температура в этом тайле
        let temperature = state
            .world
            .as_ref()
            .and_then(|world| {
                let tile = center_tile?;
                Some(format!("{:.1} °C", world.local_temperature_c(tile)))
            })
            .unwrap_or_else(|| "--".to_string());

        let month_id = clock.month_name().id();
        let month_key = format!("month.{month_id}.name");
        let month_name = localization.get(&month_key);
        let moon_key = format!("moon_phase.{}.name", moon::phase(clock.tick));
        let moon_phase = localization.get(&moon_key);
        let time = format!(
            "{:02}:{:02}",
            clock.hour_of_day(),
            clock.minute_of_hour()
        );
        // Календарные величины отображаются с единицы: в симуляции они с нуля.
        // Месяц показывается названием (12 месяцев, год начинается с марта).
        let fps_value = format!("{:.1}", fps.current_fps);
        let mut panel = format!(
            "{}\n{}\n{}\n{}",
            localization.format("ui.fps_line.text", &[&fps_value]),
            localization.format(
                "ui.fps_date.text",
                &[
                    &(clock.year() + 1).to_string(),
                    month_name,
                    &(clock.day_of_month() + 1).to_string(),
                    &time,
                ],
            ),
            localization.format("ui.fps_temperature.text", &[&temperature]),
            localization.format("ui.fps_moon.text", &[moon_phase]),
        );
        if *extended {
            // Время тика показываем только после первого исполненного тика.
            if timing.avg_ms > 0.0 {
                panel.push('\n');
                panel.push_str(&localization.format(
                    "ui.fps_tick.text",
                    &[&format!("{:.2}", timing.avg_ms)],
                ));
            }
            // Оценка ОЗУ (мир + планировщик) и бюджет на тайл — основной показатель
            // больших карт. Пересчёт дорогой (обход всех чанков), поэтому кэшируем
            // и обновляем не чаще раза в секунду.
            if let Some(world) = state.world.as_ref() {
                let height = match center_tile {
                    Some(tile) => {
                        let height = world.height_or(tile, SEA_LEVEL);
                        let height_tiles = height as f32 * HEIGHT_WORLD_UNIT / TILE_SIZE;
                        format!("{height} ({height_tiles:.2} тайла)")
                    }
                    None => "--".to_string(),
                };
                panel.push('\n');
                panel.push_str(&localization.format("ui.fps_height.text", &[&height]));
                fps.memory_age += secs;
                if fps.memory_bytes.is_none() || fps.memory_age >= 1.0 {
                    fps.memory_bytes = Some(world.memory_bytes() + sched.0.memory_bytes());
                    fps.memory_age = 0.0;
                }
                let bytes = fps.memory_bytes.unwrap_or(0) as f32;
                let tiles = (world.size.tiles() as u64).max(1).pow(2) as f32;
                panel.push('\n');
                panel.push_str(&localization.format(
                    "ui.fps_memory.text",
                    &[
                        &format!("{:.1}", bytes / (1024.0 * 1024.0)),
                        &format!("{:.2}", bytes / tiles),
                    ],
                ));
            }
            // Накопители рендера пересчитываются в «за секунду» (панель ходит каждые 0.5 с).
            panel.push('\n');
            panel.push_str(&localization.format(
                "ui.fps_render.text",
                &[
                    &metrics.visible_blocks.to_string(),
                    &metrics.block_sprites.to_string(),
                    &((metrics.terrain_events as f32 / secs).round() as u32).to_string(),
                    &((metrics.decor_events as f32 / secs).round() as u32).to_string(),
                    &((metrics.rebuilds as f32 / secs).round() as u32).to_string(),
                    &format!("{:.1}", metrics.mesh_build_ms / secs),
                ],
            ));
        }
        for mut t in &mut text {
            **t = panel.clone();
        }
        // Накопители сбрасываются каждый период независимо от режима:
        // иначе при включении F3 накопленное с прошлого раза соврёт.
        metrics.terrain_events = 0;
        metrics.decor_events = 0;
        metrics.rebuilds = 0;
        metrics.mesh_build_ms = 0.0;
    }
}
