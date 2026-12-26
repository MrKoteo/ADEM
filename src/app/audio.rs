//! Звук: четыре шины (окружение, эффекты, существа, интерфейс) с
//! независимой громкостью плюс биомный эмбиент и звуки UI.
//!
//! Особенность bevy: изменения в `PlaybackSettings` НЕ влияют на уже
//! играющий звук. Громкость по ходу воспроизведения меняется только
//! через `AudioSink`, который Bevy добавляет на сущность, когда звук
//! начинает играть. Поэтому ползунки и громкость неактивного окна
//! применяются системой `apply_volumes` ко всем играющим источникам, а
//! свежие получают громкость при спавне.
//! Эмбиентом владеет `ambient_system`: у него своя громкость с кроссфейдом,
//! поэтому общие системы громкости шину окружения не трогают.

use bevy::audio::{AudioPlayer, AudioSink, AudioSinkPlayback, PlaybackMode, Volume};
use bevy::camera::Camera2d;
use bevy::prelude::*;

use crate::app::camera::viewport_center_tile;
use crate::app::settings::{Settings, SoundBus, volume_for_focus};
use crate::app::state::{ClockRes, GameState, WindowFocusState};
use crate::rendering::TerrainRender;
use crate::simulation::time::is_deep_night;
use crate::simulation::{TilePos, TileType, World};

/// Активно ли окно: вне фокуса и в свёрнутом/перекрытом окне звук
/// приглушается общим множителем «Громкость неактивного окна».
fn window_active(focus: &WindowFocusState) -> bool {
    focus.focused && !focus.occluded
}

/// Какая шина у играющего звука.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bus(pub SoundBus);

/// Биом, у которого есть собственный эмбиент.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AmbientBiome {
    Mountains,
    Forest,
}

/// Трек эмбиента: биом плюс время суток (у леса дневной и ночной).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AmbientTrack {
    Mountains,
    ForestDay,
    ForestNight,
}

impl AmbientBiome {
    fn track(self, night: bool) -> AmbientTrack {
        match (self, night) {
            (AmbientBiome::Mountains, _) => AmbientTrack::Mountains,
            (AmbientBiome::Forest, true) => AmbientTrack::ForestNight,
            (AmbientBiome::Forest, false) => AmbientTrack::ForestDay,
        }
    }
}

/// Радиус пробы биома вокруг камеры в тайлах: квадрат 5×5.
const BIOME_SAMPLE_RADIUS: i32 = 2;
/// Минимальная доля биома в пробе (2/5), при которой включается его звук:
/// отдельные рощи и горные пики в степи эмбиент не запускают.
const BIOME_MIN_NUM: u32 = 2;
const BIOME_MIN_DEN: u32 = 5;
/// Как часто пересчитывать биом под камерой, секунд. 25 тайлов на 4 Гц
/// достаточно: камера не пересекает биом мгновенно.
const BIOME_SAMPLE_INTERVAL: f32 = 0.25;
/// Сколько новый трек должен продержаться, прежде чем переключиться:
/// защита от дребезга на границе биомов.
const SWITCH_DEBOUNCE_SECS: f64 = 1.0;
/// Длительность кроссфейда между треками, секунд.
const CROSSFADE_SECS: f32 = 1.5;

/// Играющий голос эмбиента.
struct AmbientVoice {
    entity: Entity,
    track: AmbientTrack,
    /// Текущая громкость 0..1 — множитель к громкости шины окружения.
    gain: f32,
    /// Нужно ли применить громкость к `AudioSink`. В установившемся режиме
    /// sink не трогаем, чтобы не писать громкость каждый кадр.
    volume_dirty: bool,
}

/// Контроллер биомного эмбиента: горы — ветер, лес — день/ночь.
///
/// Трек выбирается по камере: проба 5×5 тайлов вокруг её центра, затем
/// дебаунс и кроссфейд. Вне гор и леса и на LOD > 0 — тишина.
#[derive(Resource)]
pub struct AmbientController {
    mountains: Handle<AudioSource>,
    forest_day: Handle<AudioSource>,
    forest_night: Handle<AudioSource>,
    /// Играющий трек, громкость которого растёт.
    active: Option<AmbientVoice>,
    /// Уходящий трек, громкость которого падает.
    fading: Option<AmbientVoice>,
    /// Кандидат на смену и время (elapsed, сек), когда он появился.
    candidate: Option<AmbientTrack>,
    candidate_since: f64,
    /// Таймер пробы биома: 5×5 тайлов не сканируем каждый кадр.
    sample_timer: Timer,
}

impl AmbientController {
    fn handle(&self, track: AmbientTrack) -> Handle<AudioSource> {
        match track {
            AmbientTrack::Mountains => self.mountains.clone(),
            AmbientTrack::ForestDay => self.forest_day.clone(),
            AmbientTrack::ForestNight => self.forest_night.clone(),
        }
    }
}

/// Загружает три трека эмбиента: горы и лес (день/ночь).
///
/// Остальные файлы каталога (`sounds/ambient`) не используются: у них нет
/// биома, к которому их можно однозначно привязать.
pub fn setup_ambient(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(AmbientController {
        mountains: asset_server.load("sounds/ambient/горы_ветер_1.mp3"),
        forest_day: asset_server.load("sounds/ambient/лиственный_лес_1.mp3"),
        forest_night: asset_server.load("sounds/ambient/ночь_лес_амбиент_2.mp3"),
        active: None,
        fading: None,
        candidate: None,
        candidate_since: 0.0,
        sample_timer: Timer::from_seconds(BIOME_SAMPLE_INTERVAL, TimerMode::Repeating),
    });
}

/// Ведёт биомный эмбиент: выбирает трек по камере, дебаунсит смену и
/// плавно переводит громкость между старым и новым голосом. На крупных
/// LOD камера логически далеко от мира — биомный эмбиент выключен.
pub fn ambient_system(
    time: Res<Time>,
    mut commands: Commands,
    settings: Res<Settings>,
    state: Res<GameState>,
    clock: Res<ClockRes>,
    cameras: Query<(&Camera, &Transform), With<Camera2d>>,
    focus: Res<WindowFocusState>,
    terrain: Res<TerrainRender>,
    mut ambient: ResMut<AmbientController>,
    mut sinks: Query<&mut AudioSink>,
    mut last_amplitude: Local<Option<f32>>,
) {
    let now = time.elapsed_secs_f64();
    let sampled = ambient.sample_timer.tick(time.delta()).just_finished();

    if terrain.lod > 0 {
        // Не сканируем мир и не запускаем новые треки: активный голос
        // уходит в обычное затухание кроссфейда.
        if ambient.candidate.is_some() {
            ambient.candidate = None;
            ambient.candidate_since = now;
        }
        if ambient.active.is_some() {
            switch_ambient(&mut ambient, &mut commands, None);
        }
    } else if sampled {
        let target = state.world.as_ref().and_then(|world| {
            // Биом в тайле под центром камеры с учётом высоты рельефа.
            let (camera, transform) = cameras.single().ok()?;
            let center = viewport_center_tile(camera, transform, world)?;
            let biome = sample_biome(world, center)?;
            // Время суток для эмбиента считается по часам мира, независимо
            // от визуального освещения.
            let night = is_deep_night(clock.0.time_of_day_fraction() * 24.0);
            Some(biome.track(night))
        });

        if ambient.candidate != target {
            ambient.candidate = target;
            ambient.candidate_since = now;
        }
        let current = ambient.active.as_ref().map(|voice| voice.track);
        // Из тишины запускаем сразу, без секунды ожидания.
        let silent = current.is_none() && ambient.fading.is_none();
        let stable = silent || now - ambient.candidate_since >= SWITCH_DEBOUNCE_SECS;
        if target != current && stable {
            switch_ambient(&mut ambient, &mut commands, target);
            ambient.candidate_since = now;
        }
    }

    // Кроссфейд: новый голос нарастает, уходящий гаснет и удаляется.
    let fade = time.delta_secs() / CROSSFADE_SECS;
    if let Some(active) = ambient.active.as_mut() && active.gain < 1.0 {
        active.gain = (active.gain + fade).min(1.0);
        active.volume_dirty = true;
    }
    let mut fading_done = false;
    if let Some(fading) = ambient.fading.as_mut() {
        fading.gain = (fading.gain - fade).max(0.0);
        fading.volume_dirty = true;
        fading_done = fading.gain <= 0.0;
    }
    if fading_done && let Some(fading) = ambient.fading.take() {
        commands.entity(fading.entity).despawn();
    }

    // Громкость пишем только когда она меняется: после спавна, во время
    // кроссфейда или при сдвиге ползунка/смене фокуса окна.
    let amplitude = settings.amplitude_for_focus(SoundBus::Ambient, window_active(&focus));
    if *last_amplitude != Some(amplitude) {
        *last_amplitude = Some(amplitude);
        if let Some(active) = ambient.active.as_mut() {
            active.volume_dirty = true;
        }
        if let Some(fading) = ambient.fading.as_mut() {
            fading.volume_dirty = true;
        }
    }
    let base = Volume::Linear(amplitude);
    if let Some(active) = ambient.active.as_mut() {
        apply_voice_volume(active, &mut sinks, base);
    }
    if let Some(fading) = ambient.fading.as_mut() {
        apply_voice_volume(fading, &mut sinks, base);
    }
}

/// Начинает переход на `target`: текущий голос уходит в затухание, новый
/// (если есть) спавнится с нулевой громкостью. Предыдущий затухающий голос
/// удаляется сразу — больше двух голосов одновременно не держим.
fn switch_ambient(
    ambient: &mut AmbientController,
    commands: &mut Commands,
    target: Option<AmbientTrack>,
) {
    if let Some(old_fading) = ambient.fading.take() {
        commands.entity(old_fading.entity).despawn();
    }
    if let Some(mut active) = ambient.active.take() {
        active.volume_dirty = true;
        ambient.fading = Some(active);
    }
    let Some(track) = target else {
        return;
    };
    let handle = ambient.handle(track);
    let entity = commands
        .spawn((
            AudioPlayer::new(handle),
            PlaybackSettings {
                mode: PlaybackMode::Loop,
                volume: Volume::Linear(0.0),
                ..default()
            },
            Bus(SoundBus::Ambient),
        ))
        .id();
    ambient.active = Some(AmbientVoice {
        entity,
        track,
        gain: 0.0,
        volume_dirty: true,
    });
}

/// Пишет громкость голоса в его `AudioSink`, если она изменилась и звук уже
/// начал играть (sink появляется асинхронно после загрузки ассета).
fn apply_voice_volume(voice: &mut AmbientVoice, sinks: &mut Query<&mut AudioSink>, base: Volume) {
    if !voice.volume_dirty {
        return;
    }
    let Ok(mut sink) = sinks.get_mut(voice.entity) else {
        return;
    };
    sink.set_volume(base.scale_to_factor(voice.gain));
    voice.volume_dirty = false;
}

/// Биом под точкой камеры: считает горы и лес в квадрате 5×5 тайлов.
/// `None` — рядом нет выраженного биома (тишина).
pub(crate) fn sample_biome(world: &World, center: TilePos) -> Option<AmbientBiome> {
    let side = world.size.tiles() as i32;
    let mut mountains = 0;
    let mut forest = 0;
    let mut sampled = 0;
    for dy in -BIOME_SAMPLE_RADIUS..=BIOME_SAMPLE_RADIUS {
        for dx in -BIOME_SAMPLE_RADIUS..=BIOME_SAMPLE_RADIUS {
            let x = center.x + dx;
            let y = center.y + dy;
            if x < 0 || y < 0 || x >= side || y >= side {
                continue;
            }
            sampled += 1;
            match world.terrain_kind(TilePos { x, y }) {
                TileType::Mountain => mountains += 1,
                TileType::ForestGrass | TileType::Moss => forest += 1,
                _ => {}
            }
        }
    }
    classify_biome(mountains, forest, sampled)
}

/// Правило биома по счётчикам пробы: побеждает только заметно
/// преобладающий биом (не меньше 2/5 тайлов).
/// Ничья и недостаточная доля биома возвращают `None`.
/// После debounce контроллер плавно переходит к тишине.
pub(crate) fn classify_biome(
    mountains: u32,
    forest: u32,
    sampled: u32,
) -> Option<AmbientBiome> {
    if sampled == 0 || mountains == forest {
        return None;
    }
    let (winner, count) = if mountains > forest {
        (AmbientBiome::Mountains, mountains)
    } else {
        (AmbientBiome::Forest, forest)
    };
    (count * BIOME_MIN_DEN >= sampled * BIOME_MIN_NUM).then_some(winner)
}

/// Применяет громкость к уже играющим звукам через `AudioSink`.
///
/// `PlaybackSettings` после старта воспроизведения не действует, поэтому
/// единственный способ изменить громкость «на лету» — AudioSink.
/// Обход всех плееров нужен только при изменении настроек: пока ползунок
/// не трогали, система выходит сразу. Шину окружения ведёт `ambient_system`:
/// у неё громкость складывается с кроссфейдом.
pub fn apply_volumes(
    settings: Res<Settings>,
    focus: Res<WindowFocusState>,
    mut sinks: Query<(&mut AudioSink, &Bus), With<AudioPlayer>>,
    mut previous: Local<Option<[f32; 3]>>,
) {
    if !settings.is_changed() && !focus.is_changed() {
        return;
    }
    let active = window_active(&focus);
    let volumes = [
        settings.amplitude_for_focus(SoundBus::Effect, active),
        settings.amplitude_for_focus(SoundBus::Creature, active),
        settings.amplitude_for_focus(SoundBus::Ui, active),
    ];
    let old = *previous;
    if old == Some(volumes) {
        return;
    }
    *previous = Some(volumes);
    for (mut sink, bus) in &mut sinks {
        let index = match bus.0 {
            SoundBus::Effect => 0,
            SoundBus::Creature => 1,
            SoundBus::Ui => 2,
            SoundBus::Ambient => continue,
        };
        if old.is_some_and(|old| old[index] == volumes[index]) {
            continue;
        }
        sink.set_volume(Volume::Linear(volumes[index]));
    }
}

/// Ставит громкость при старте звука — на случай, если звук начнёт
/// играть между тиками `apply_volumes`. Эмбиент получает громкость от
/// `ambient_system` (нулевой старт и кроссфейд), поэтому здесь пропускается.
pub fn set_initial_volume(
    mut players: Query<(&mut PlaybackSettings, &Bus), Added<AudioPlayer>>,
    settings: Res<Settings>,
    focus: Res<WindowFocusState>,
) {
    let active = window_active(&focus);
    for (mut playback, bus) in &mut players {
        if bus.0 == SoundBus::Ambient {
            continue;
        }
        playback.volume = volume_for_focus(&settings, bus.0, active);
    }
}

/// Хендлы коротких звуков интерфейса. Грузятся на старте, чтобы клик
/// звучал сразу.
#[derive(Resource, Debug, Clone)]
pub struct UiSounds {
    pub click: Handle<AudioSource>,
    pub select: Handle<AudioSource>,
    pub slider: Handle<AudioSource>,
}

/// Загружает звуки UI из assets/sounds/menu.
pub fn load_ui_sounds(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(UiSounds {
        click: asset_server.load("sounds/menu/click_btn.wav"),
        select: asset_server.load("sounds/menu/select_btn.wav"),
        slider: asset_server.load("sounds/menu/slider_change.wav"),
    });
}

/// Гейт от звуковой каши: метки времени (elapsed, секунды), до которых
/// новая порция звуков категории блокируется. Пока играет звук меню,
/// следующий звук меню не запускается; честный трекинг сущностей дороже,
/// кулдаун по длине типового сэмпла даёт тот же эффект.
#[derive(Resource, Debug, Clone, Default)]
pub struct SoundGate {
    menu_ready_at: f64,
}

/// Кулдаун меню: частые события (тяга слайдера, ховер) режутся,
/// редкие клики проходят всегда (кулдаун короче интервала кликов).
pub const MENU_SOUND_COOLDOWN: f64 = 0.075;

/// Короткий звук интерфейса без гейта (клик по кнопке).
pub fn play_ui_sound(
    commands: &mut Commands,
    handle: Handle<AudioSource>,
    settings: &Settings,
    focus: &WindowFocusState,
) {
    commands.spawn((
        AudioPlayer::new(handle),
        PlaybackSettings {
            volume: volume_for_focus(settings, SoundBus::Ui, window_active(focus)),
            ..PlaybackSettings::DESPAWN
        },
        Bus(SoundBus::Ui),
    ));
}

/// Звук меню с гейтом: вернул true — сыграло, false — заблокировано.
pub fn play_menu_sound(
    commands: &mut Commands,
    handle: &Handle<AudioSource>,
    gate: &mut SoundGate,
    time: &Time,
    settings: &Settings,
    focus: &WindowFocusState,
) -> bool {
    let now = time.elapsed_secs_f64();
    if now < gate.menu_ready_at {
        return false;
    }
    gate.menu_ready_at = now + MENU_SOUND_COOLDOWN;
    play_ui_sound(
        commands,
        handle.clone(),
        settings,
        focus,
    );
    true
}

/// Вход курсора на кнопки для звука выделения.
///
/// Нюанс движка: `Hovered` — bool-обёртка, которую пикинг INSERT'ит
/// один раз и дальше обновляет на месте, поэтому фронт `Added<Hovered>`
/// срабатывал бы ровно раз за жизнь кнопки. Переход ловим сравнением
/// с прошлым кадром: true, если хотя бы одна сущность из `hovered_now`
/// не была под курсором раньше. Множество сдвигается на текущий кадр
/// всегда (звать каждый кадр, даже если результат не нужен — иначе
/// прошлое «протухнет» и следующий ховер даст ложный фронт).
/// `clear` сохраняет capacity — аллокаций в установившемся режиме нет.
pub fn hover_just_entered(
    hovered_now: &[Entity],
    prev_hovered: &mut std::collections::HashSet<Entity>,
) -> bool {
    let entered = hovered_now
        .iter()
        .any(|entity| !prev_hovered.contains(entity));
    prev_hovered.clear();
    prev_hovered.extend(hovered_now.iter().copied());
    entered
}

pub struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SoundGate>()
            .add_systems(Startup, (load_ui_sounds, setup_ambient))
            .add_systems(Update, (ambient_system, apply_volumes, set_initial_volume));
    }
}
