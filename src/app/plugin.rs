//! Главный плагин проекта: собирает вместе камеру, рендер, UI и генерирует мир.

use bevy::anti_alias::fxaa::Fxaa;
use bevy::anti_alias::smaa::Smaa;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::render::view::Msaa;
use bevy::ui_widgets::TextInput;
use bevy::window::{MonitorSelection, PresentMode, VideoModeSelection, WindowEvent, WindowMode};
use bevy::winit::{UpdateMode, WinitSettings};
use std::time::Duration;

use crate::app::audio::AudioPlugin;
use crate::app::camera::{CameraPlugin, OverlayCamera, WorldCamera};
use crate::app::generation::{
    WorldGeneration, poll_world_generation, release_old_world_scheduler,
    start_initial_generation,
};
use crate::app::generation_times::{GenerationTimes, times_path};
use crate::app::input::InputPlugin;
use crate::app::localization::{Localization, load_localization};
use crate::app::saves::SavesPlugin;
use crate::app::settings::{
    AntiAlias, ControlAction, Settings, WindowModeSetting, settings_path,
};
use crate::app::state::{
    ClockRes, CommandQueueRes, EditorSelection, FocusPause, GameMode, GameState, MenuKind,
    PlayerNotices, SchedulerRes, SimSpeed, SimTick, TickAccumulator, TickTiming, WindowFocusState,
};
use crate::app::window_icon::set_window_icon;
use crate::rendering::RenderingPlugin;
use crate::simulation::climate;
use crate::simulation::combat;
use crate::simulation::containers;
use crate::simulation::crops;
use crate::simulation::fishing;
use crate::simulation::scheduler::{Task, TaskKind};
use crate::simulation::time::{TICKS_PER_SEC, next_hour_tick, next_season_tick, start_tick};
use crate::simulation::vegetation;
use crate::ui::CraftBookRes;
use crate::ui::pause_menu::BindingCapture;
use crate::ui::{UiPlugin, text_input_focused};

pub struct AdemPlugin;

impl Plugin for AdemPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GameState>()
            .init_resource::<ClockRes>()
            .init_resource::<SchedulerRes>()
            .init_resource::<TickAccumulator>()
            .init_resource::<TickTiming>()
            .init_resource::<WindowFocusState>()
            .init_resource::<FocusPause>()
            .init_resource::<CommandQueueRes>()
            .init_resource::<PlayerNotices>()
            .init_resource::<EditorSelection>()
            .init_resource::<Localization>()
            .init_resource::<WorldGeneration>()
            .insert_resource(GenerationTimes::load(&times_path()))
            .add_plugins(CameraPlugin)
            .add_plugins(RenderingPlugin)
            .add_plugins(UiPlugin)
            .add_plugins(InputPlugin)
            .add_plugins(AudioPlugin)
            .add_plugins(SavesPlugin)
            .add_systems(PreStartup, load_localization)
            .add_systems(Startup, (seed_calendar, set_window_icon))
            .add_systems(PostStartup, start_initial_generation)
            .add_systems(
                Update,
                (
                    poll_world_generation.before(SimTick),
                    // После приёма мира: в кадре установки `generating` уже
                    // false и чужой планировщик не должен затираться.
                    release_old_world_scheduler
                        .after(poll_world_generation)
                        .before(SimTick),
                    handle_global_keys,
                    tick_world.in_set(SimTick),
                    // Ввод ставит команды в очередь — применение строго после
                    // всего набора систем ввода.
                    apply_commands.after(crate::app::input::InputSystems),
                    track_window_state,
                    auto_pause_on_focus_loss
                        .after(track_window_state),
                    toggle_borderless_f11,
                    apply_window_mode
                        .after(toggle_borderless_f11),
                    apply_present_mode,
                    apply_antialias,
                    apply_window_update_mode,
                ),
            )
            .add_systems(Last, save_settings_on_exit);
    }
}

/// Календарные события мира засеваются при старте; их перезапускает
/// tick_world после каждого срабатывания. Мир начинается утром в 8:00:
/// часы сразу стоят на стартовом тике, календарные события планируются
/// от него же. Стартовая генерация карты идёт в фоновом потоке
/// (`start_initial_generation`), планировщик нового мира приходит вместе
/// с ней.
fn seed_calendar(mut clock: ResMut<ClockRes>, mut sched: ResMut<SchedulerRes>) {
    clock.0.tick = start_tick();
    sched.0.schedule_at(next_hour_tick(clock.0.tick), TaskKind::TimeOfDayChanged);
    sched.0.schedule_at(next_season_tick(clock.0.tick), TaskKind::SeasonChanged);
}

/// Нижняя граница FPS, на которую рассчитан догоняющий лимит тиков.
/// При падении FPS ниже неё симуляция всё же замедляется (иначе аккумулятор
/// рос бы бесконечно), но любое окно от 5 FPS идёт в реальном темпе —
/// в том числе неактивное (10 FPS в фоне, см. `apply_window_update_mode`).
const MIN_SIM_FPS: f32 = 5.0;

/// Максимум тиков за один кадр для данной скорости: столько тиков нужно,
/// чтобы выдержать множитель даже на `MIN_SIM_FPS` кадрах в секунду
/// (x1 → 4, x100 → 400). Решение автора: симуляция не замедляется вместе
/// с FPS (прежний фиксированный лимит 8 тиков тормозил мир на низком FPS).
pub(crate) fn max_ticks_for_frame(speed: SimSpeed) -> u32 {
    (speed.multiplier() * TICKS_PER_SEC as f32 / MIN_SIM_FPS)
        .ceil()
        .max(1.0) as u32
}

/// Чистая логика фикс-степа: сколько тиков исполнить и остаток аккумулятора.
/// При исчерпании бюджета (только ниже `MIN_SIM_FPS`) остаток отбрасывается.
pub(crate) fn step_ticks(
    acc_seconds: f32,
    speed: f32,
    delta_secs: f32,
    max_ticks: u32,
) -> (u32, f32) {
    let mut acc = acc_seconds + delta_secs * speed;
    let step = 1.0 / TICKS_PER_SEC as f32;
    let mut ticks = 0;
    while acc >= step && ticks < max_ticks {
        acc -= step;
        ticks += 1;
    }
    if ticks == max_ticks && acc >= step {
        acc = 0.0;
    }
    (ticks, acc)
}

/// Фикс-степ тик мира: продвигает часы, исполняет задачи планировщика
/// и двигает игрока, если он в мире.
///
/// Задачи растительности меняют тайлы мира: их позиции уходят в
/// `state.dirty_tiles` (dirty-флаги), по которым рендер перестраивает
/// terrain-блоки. Без отметки изменения были бы видны только после
/// ручной правки карты (командами).
fn tick_world(
    time: Res<Time>,
    mut state: ResMut<GameState>,
    input: Res<crate::app::input::PlayerInput>,
    mut acc: ResMut<TickAccumulator>,
    mut clock: ResMut<ClockRes>,
    mut sched: ResMut<SchedulerRes>,
    mut timing: ResMut<TickTiming>,
    book: Res<CraftBookRes>,
    mut fired: Local<Vec<(u64, Task)>>,
    mut last_ai_driven: Local<bool>,
) {
    // На паузе тики не генерируются и аккумулятор не растёт:
    // стоит и захваченное существо — оно часть мира. Пока идёт фоновая
    // генерация, мир тоже стоит: старый остаётся на экране до подмены новым.
    if state.paused || state.generating || state.saving || state.world.is_none() {
        return;
    }
    let (ticks, rest) = step_ticks(
        acc.seconds,
        state.speed.multiplier(),
        time.delta_secs(),
        max_ticks_for_frame(state.speed),
    );
    acc.seconds = rest;
    if ticks == 0 {
        return;
    }
    let started = std::time::Instant::now();

    // Буфер переиспользуется между кадрами
    fired.clear();

    // Захваченное существо могло погибнуть в мире (бой) или быть убрано
    // редактором — контроль теряется сразу.
    if state.controlled.is_some() && state.controlled_entity().is_none() {
        state.set_controlled(None);
    }

    // Захваченное существо движется и голодает по общим правилам мира
    // (`World::tick_entities`): app передаёт только направление ввода.
    // Подбор воткнутых рядом копий и сброс FSM при смене режима ИИ —
    // внешние действия кадра. Смерть от голода обрабатывает мир, а контроль
    // сбрасывается ниже, когда существа больше нет.
    let ai_driven = state.controlled_ai;
    let manual_actor = if state.mode == GameMode::Player && !ai_driven {
        state.controlled
    } else {
        None
    };
    if state.mode == GameMode::Player
        && let Some(actor) = state.controlled
        && let Some(world) = state.world.as_mut()
    {
        if ai_driven != *last_ai_driven  && let Some(entity) = world.entities.get_mut(actor) {
            entity.reset_fsm_motion();
        }
        combat::pickup_stuck_spears(world, actor);
    }
    *last_ai_driven = state.mode == GameMode::Player && state.controlled.is_some() && ai_driven;

    // Dirty-флаги изымаются до мутации мира: события растительности
    // дописывают позиции изменённых тайлов (с каналом причины), рендер
    // «расходует» их за кадр.
    let mut dirty = std::mem::take(&mut state.dirty_tiles);
    let player_controlled = if ai_driven {
        None
    } else {
        state.controlled
    };
    let input_dir = input.dir;
    let Some(world) = state.world.as_mut() else {
        state.dirty_tiles = dirty;
        return;
    };
    for _ in 0..ticks {
        clock.0.tick_once();
        let tick = clock.0.tick;
        sched.0.run_tick(tick, |task| fired.push((tick, task)));

        let controlled = manual_actor.map(|actor| crate::simulation::ControlledTick {
            actor,
            dir: input_dir,
        });
        world.tick_entities(tick, controlled);
        if let Some(actor) = player_controlled {
            fishing::tick(world, actor, tick);
        }
        world.tick_projectiles(tick);
        world.tick_item_entities(tick);
        for (due, entity, knowledge) in world.ai_scratch.study_requests.drain(..) {
            sched.0.schedule_at(
                due,
                TaskKind::Study { entity, knowledge },
            );
        }
    }
    // Температура окружения.
    world.ambient_temperature_c = climate::ambient_temperature_c(clock.0.tick);

    // Периодические календарные события перезапускаются на следующую границу.
    // События растительности применяют правило и сами планируют продолжение.
    for (fired_tick, task) in &fired {
        match &task.kind {
            TaskKind::TimeOfDayChanged => {
                sched.0.schedule_at(next_hour_tick(clock.0.tick), TaskKind::TimeOfDayChanged);
            }
            TaskKind::SeasonChanged => {
                sched.0.schedule_at(next_season_tick(clock.0.tick), TaskKind::SeasonChanged);
            }
            kind @ (TaskKind::GrassSpread { .. }
            | TaskKind::BushGrowth { .. }
            | TaskKind::WaterErosion { .. }) => {
                vegetation::apply_task(kind, world, &mut sched.0, *fired_tick, &mut dirty);
            }
            TaskKind::CropGrowth { chunk, local_index } => {
                crops::apply_growth(world, &mut sched.0, *fired_tick, &mut dirty, *chunk, *local_index);
            }
            TaskKind::FarmlandRevert { chunk, local_index } => {
                crops::apply_farmland_revert(world, &mut sched.0, *fired_tick, &mut dirty, *chunk, *local_index);
            }
            TaskKind::StationTick { chunk, local_index } => {
                containers::apply_station_tick(world, &mut sched.0, *fired_tick, &mut dirty, &book.0, *chunk, *local_index);
            }
            TaskKind::Study { entity, knowledge } => {
                world.complete_study(*entity, *knowledge);
            }
            _ => {}
        }
    }
    for pos in world.render_dirty.drain(..) {
        dirty.decor(pos.unpack());
    }
    let controlled_lost = manual_actor.is_some_and(|actor| world.entities.get(actor).is_none());
    // Возвращаем dirty-тайлы в состояние до мутаций `state`: рендер
    // изымает их из `GameState` в следующей системе кадра.
    state.dirty_tiles = dirty;
    if controlled_lost {
        state.set_controlled(None);
    }

    // Время тика для UI: среднее по исполненным тикам кадра, сглаженное по кадрам.
    let ms_per_tick = started.elapsed().as_secs_f32() * 1000.0 / ticks as f32;
    timing.avg_ms = if timing.avg_ms <= 0.0 {
        ms_per_tick
    } else {
        timing.avg_ms * 0.9 + ms_per_tick * 0.1
    };
}

/// Применяет команды контроллеров (UI, «бог», игрок) к миру.
///
/// Команды применяются каждый кадр в порядке FIFO — редактор работает и на
/// паузе. Изменённые тайлы уходят в `dirty_tiles` с каналом причины, по ним
/// рендер пересобирает меш блока или только его декор; вокруг них
/// перезапускаются цепочки растительности.
pub(crate) fn apply_commands(
    mut queue: ResMut<CommandQueueRes>,
    mut state: ResMut<GameState>,
    mut notices: ResMut<PlayerNotices>,
    clock: Res<ClockRes>,
    mut sched: ResMut<SchedulerRes>,
    book: Res<CraftBookRes>,
) {
    if state.world.is_none() {
        queue.0.clear();
        notices.0.clear();
        return;
    }
    if !queue.0.is_empty() {
        let actor = state.controlled;
        let GameState {
            world,
            dirty_tiles,
            ..
        } = &mut *state;
        let Some(world) = world.as_mut() else {
            return;
        };
        queue.0.apply_all(
            world,
            actor,
            dirty_tiles,
            &mut sched.0,
            clock.0.tick,
            &book.0,
        );
        for pos in world.render_dirty.drain(..) {
            dirty_tiles.decor(pos.unpack());
        }
    }
    if let Some(world) = state.world.as_mut() {
        notices.0.append(&mut world.notices);
    }
}

/// Глобальные горячие клавиши: пауза — по бинду из настроек.
///
/// ESC обрабатывается в `pause_menu::handle_escape` как единая цепочка
/// для всех модальных меню. Пока фокус в текстовом поле, идёт захват
/// бинда или открыт пауз-меню (игра уже на паузе), хоткей не срабатывает.
fn handle_global_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<GameState>,
    settings: Res<Settings>,
    capture: Res<BindingCapture>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
) {
    let typing = text_input_focused(&focus, &text_inputs);
    let pause_key = settings.controls.key(ControlAction::Pause);
    if keys.just_pressed(pause_key)
        && !typing
        && capture.0.is_none()
        && !matches!(
            state.active_menu,
            Some(MenuKind::Pause | MenuKind::Generation)
        )
    {
        state.paused = !state.paused;
    }
}

// --- Окно: фокус, пауза, режимы, FPS-лимит ---

/// Отслеживает фокус и перекрытие окна из событий winit.
fn track_window_state(mut events: MessageReader<WindowEvent>, mut focus: ResMut<WindowFocusState>) {
    for ev in events.read() {
        match ev {
            WindowEvent::WindowFocused(e) => focus.focused = e.focused,
            WindowEvent::WindowOccluded(e) => focus.occluded = e.occluded,
            _ => {}
        }
    }
}

/// Ставит игру на паузу при потере фокуса (настройка «Геймплей»).
///
/// При возврате фокуса пауза снимается только если её поставил именно
/// этот механизм (`FocusPause`): пауза из меню/пробела остаётся.
fn auto_pause_on_focus_loss(
    focus: Res<WindowFocusState>,
    settings: Res<Settings>,
    mut state: ResMut<GameState>,
    mut focus_pause: ResMut<FocusPause>,
    mut prev_focused: Local<bool>,
) {
    if focus.focused == *prev_focused {
        return;
    }
    *prev_focused = focus.focused;
    if focus.focused {
        if focus_pause.active && state.active_menu != Some(MenuKind::Pause) {
            state.paused = false;
        }
        focus_pause.active = false;
    } else if settings.pause_on_focus_loss && !state.paused {
        state.paused = true;
        focus_pause.active = true;
    }
}

/// Применяет режим окна из настроек.
///
/// Идемпотентно: пишем только при расхождении, поэтому систему можно
/// держать включённой всегда (включая стартовый кадр — начальный режим
/// из settings.json применится сам).
fn apply_window_mode(settings: Res<Settings>, mut windows: Query<&mut Window>) {
    let want = match settings.window_mode {
        WindowModeSetting::Windowed => WindowMode::Windowed,
        WindowModeSetting::Borderless => {
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        }
        WindowModeSetting::Exclusive => {
            WindowMode::Fullscreen(MonitorSelection::Current, VideoModeSelection::Current)
        }
    };
    for mut window in &mut windows {
        if window.mode != want {
            window.mode = want;
        }
    }
}

/// Применяет режим сглаживания к обеим камерам сцены.
///
/// Идемпотентно: пишем только при расхождении, поэтому систему можно
/// держать включённой всегда — настройка из settings.json применится
/// на первом кадре. Режимы взаимоисключающие: FXAA и SMAA — постпроцесс-
/// компоненты на камере, MSAA — счётчик сэмплов; постпроцесс требует
/// выключенного MSAA. Смена `Msaa` перестраивает цель рендера на кадр.
fn apply_antialias(
    settings: Res<Settings>,
    mut commands: Commands,
    cameras: Query<
        (Entity, Option<&Msaa>, Has<Fxaa>, Has<Smaa>),
        Or<(With<WorldCamera>, With<OverlayCamera>)>,
    >,
) {
    let (want_msaa, want_fxaa, want_smaa) = match settings.antialias {
        AntiAlias::Off => (Msaa::Off, false, false),
        AntiAlias::Fxaa => (Msaa::Off, true, false),
        AntiAlias::Msaa => (Msaa::Sample4, false, false),
        AntiAlias::Smaa => (Msaa::Off, false, true),
    };
    for (entity, msaa, has_fxaa, has_smaa) in &cameras {
        if msaa != Some(&want_msaa) {
            commands.entity(entity).insert(want_msaa);
        }
        if has_fxaa != want_fxaa {
            if want_fxaa {
                commands.entity(entity).insert(Fxaa::default());
            } else {
                commands.entity(entity).remove::<Fxaa>();
            }
        }
        if has_smaa != want_smaa {
            if want_smaa {
                commands.entity(entity).insert(Smaa::default());
            } else {
                commands.entity(entity).remove::<Smaa>();
            }
        }
    }
}

/// Числовой лимит FPS снимает VSync, «VSync» возвращает его.
/// Иначе на 60-герцовом мониторе лимит 120 никогда не достигался бы,
/// а счётчик FPS показывал бы не то, что реально рисуется.
fn apply_present_mode(settings: Res<Settings>, mut windows: Query<&mut Window>) {
    let want = if settings.fps_limit.target_fps().is_some() {
        PresentMode::AutoNoVsync
    } else {
        PresentMode::AutoVsync
    };
    for mut window in &mut windows {
        if window.present_mode != want {
            window.present_mode = want;
        }
    }
}

/// Режим цикла winit: числовой кап или VSync, плюс 10 FPS в фоне.
///
/// Неактивное (в фоне) и свёрнутое окно теряет фокус — действует
/// `unfocused_mode`: не чаще кадра раз в 100 мс (10 FPS).
///
/// В `Reactive` все реакции на события выключены намеренно: иначе
/// движение мыши и служебные события окна будят цикл чаще таймера,
/// и лимит 15 FPS превращается в 60–150. События при этом не теряются —
/// они копятся и обрабатываются на ближайшем кадре.
///
/// Для неактивного окна нельзя брать `reactive_low_power`: он игнорирует
/// только device-события, но всё ещё просыпается от window-событий.
/// Курсор, наведённый на неактивное окно, генерирует `CursorMoved`,
/// цикл крутится на 120–180 FPS и жарит железо.
fn apply_window_update_mode(settings: Res<Settings>, mut winit: ResMut<WinitSettings>) {
    // 10 FPS: неактивное/свёрнутое окно не рендерит чаще, чем раз в 100 мс.
    let background = UpdateMode::Reactive {
        wait: Duration::from_millis(100),
        react_to_device_events: false,
        react_to_user_events: false,
        react_to_window_events: false,
    };
    let focused = match settings.fps_limit.target_fps() {
        Some(fps) => UpdateMode::Reactive {
            wait: Duration::from_secs_f64(1.0 / fps as f64),
            react_to_device_events: false,
            react_to_user_events: false,
            react_to_window_events: false,
        },
        None => UpdateMode::Continuous,
    };
    // Пишем только при расхождении: лишняя мутация ресурса заставляет
    // winit перечитывать настройки и сбрасывать расписание каждый кадр.
    if winit.focused_mode != focused {
        winit.focused_mode = focused;
    }
    if winit.unfocused_mode != background {
        winit.unfocused_mode = background;
    }
}

/// F11 — переключение в безрамочный полноэкранный и обратно в оконный.
///
/// Режим пишется прямо в настройки: `apply_window_mode` применит его,
/// а файл обновится при закрытии меню/выходе. F11 не входит в
/// перебиндиваемые клавиши, но во время захвата бинда не срабатывает,
/// чтобы случайное нажатие не переключало окно.
fn toggle_borderless_f11(keyboard: Res<ButtonInput<KeyCode>>, mut settings: ResMut<Settings>, capture: Res<BindingCapture>) {
    if !keyboard.just_pressed(KeyCode::F11) || capture.0.is_some() {
        return;
    }
    settings.window_mode = match settings.window_mode {
        WindowModeSetting::Borderless => WindowModeSetting::Windowed,
        _ => WindowModeSetting::Borderless,
    };
}

/// Настройки пишутся на диск один раз — при выходе из игры. Пока игра
/// работает, файл перезаписывает закрытие пауз-меню (см. pause_menu).
fn save_settings_on_exit(mut events: MessageReader<AppExit>, settings: Res<Settings>) {
    if events.read().next().is_some() {
        settings.save(&settings_path());
    }
}
