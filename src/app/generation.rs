//! Фоновая генерация мира: тяжёлые проходы (рельеф, реки, посев цепочек
//! растительности) идут в отдельном потоке, UI и редактор не блокируются.
//!
//! Один активный job: новый запрос отменяет предыдущий (атомарный флаг,
//! который генерация проверяет на каждом проходе) и запускает поток с
//! новыми параметрами. Готовый мир приходит через канал и устанавливается
//! в `GameState` в Update-системе.
//!
//! Старый мир при старте генерации **выгружается**: две карты в ОЗУ
//! (4096² — это десятки МБ каждая) не нужны, а прогресс-бар в центре экрана
//! показывает, что происходит. Замеры времени пишутся в
//! `GenerationTimes` (на диск — только при выходе) и дают оценку остатка.
//!
//! Планировщик растительности строится в том же потоке: посев цепочек на
//! большой карте — второй по стоимости проход после рельефа, и он тоже
//! должен быть отменяемым. Календарные события засеваются здесь же, чтобы
//! установка мира заменяла планировщик целиком и не теряла их.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use bevy::prelude::*;

use crate::app::generation_times::GenerationTimes;
use crate::app::state::{ClockRes, GameState, SchedulerRes, TickAccumulator};
use crate::simulation::climate;
use crate::simulation::generation::generate_world_with_archetype;
use crate::simulation::generation::height::MapArchetype;
use crate::simulation::scheduler::{Scheduler, TaskKind};
use crate::simulation::time::{next_hour_tick, next_season_tick};
use crate::simulation::vegetation;
use crate::simulation::{World, WorldSize};

/// Доля генерации (рельеф, гидрология, объекты) в общем прогрессе: посев
/// цепочек растительности — остальные 15%.
const WORLD_SHARE: f32 = 0.85;

/// Параметры запрошенной генерации: сравнение по ним отсекает повторный
/// Enter с теми же значениями и определяет, что именно строит поток.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct GenerationParams {
    pub size: WorldSize,
    pub seed: u64,
    pub archetype: Option<MapArchetype>,
}

/// Результат фоновой генерации: мир + уже засеянный планировщик.
pub(crate) struct GeneratedWorld {
    pub world: World,
    pub scheduler: Scheduler,
    pub params: GenerationParams,
}

/// Активная фоновая генерация и параметры последнего запроса.
#[derive(Resource, Default)]
pub(crate) struct WorldGeneration {
    job: Option<GenerationJob>,
    pending: Option<PendingGeneration>,
    /// Завершённые/отменённые потоки сохраняются до фактического окончания:
    /// это не позволяет следующему запросу обогнать освобождение памяти
    /// предыдущей генерацией.
    retired: Vec<GenerationJob>,
    /// Запрошенные параметры (включая уже идущую генерацию): UI сравнивает
    /// с ними, чтобы не перезапускать поток на каждый Enter.
    pub(crate) requested: Option<GenerationParams>,
    /// Прогресс активной генерации 0..=1 (для прогресс-бара).
    pub(crate) progress: f32,
    /// Момент запуска активной генерации: ETA и замер времени.
    pub(crate) started: Option<Instant>,
}

#[derive(Clone, Copy)]
struct PendingGeneration {
    params: GenerationParams,
    tick: u64,
}

struct GenerationJob {
    /// `std::sync::mpsc::Receiver` не `Sync`, а ресурс Bevy обязан быть
    /// `Send + Sync`: канал заворачивается в мьютекс (проверка раз в кадр).
    receiver: Mutex<Receiver<GeneratedWorld>>,
    cancel: Arc<AtomicBool>,
    /// Прогресс потока в промилле (0..=1000): `AtomicU32` читается без
    /// блокировок, писать в него может только поток генерации.
    progress: Arc<AtomicU32>,
    params: GenerationParams,
    handle: Option<JoinHandle<()>>,
}

impl WorldGeneration {
    /// Параметры, которые сейчас «в работе»: pending-запрос, иначе
    /// применённый мир. Ввод второго поля (сид/размер) должен комбинироваться
    /// с pending-значением первого, а не с устаревшим применённым.
    pub(crate) fn pending_params(&self, state: &GameState) -> GenerationParams {
        self.requested.unwrap_or(GenerationParams {
            size: state.world_size,
            seed: state.seed,
            archetype: state.world_archetype,
        })
    }

    /// Сколько секунд уже идёт активная генерация.
    pub(crate) fn elapsed_secs(&self) -> f32 {
        self.started.map_or(0.0, |started| started.elapsed().as_secs_f32())
    }

    /// Отменяет активную генерацию (поток завершится на ближайшей проверке).
    /// Возвращает `true`, если было что отменять.
    pub(crate) fn cancel(&mut self) -> bool {
        let had_job = !self.retired.is_empty();
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            self.retired.push(job);
        }
        for job in &self.retired {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.pending = None;
        self.requested = None;
        self.progress = 0.0;
        self.started = None;
        had_job || !self.retired.is_empty()
    }
}

fn spawn_generation(params: GenerationParams, tick: u64) -> GenerationJob {
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU32::new(0));
    let thread_cancel = Arc::clone(&cancel);
    let thread_progress = Arc::clone(&progress);
    let (sender, receiver) = channel();
    let size = params.size;
    let seed = params.seed;
    let archetype = params.archetype;
    let handle = std::thread::Builder::new()
        .name(format!("world-gen-{}x{}", size.tiles(), size.tiles()))
        .spawn(move || {
            let cancelled = || thread_cancel.load(Ordering::Relaxed);
            let report = |fraction: f32| {
                let permille = (fraction.clamp(0.0, 1.0) * 1000.0) as u32;
                thread_progress.store(permille, Ordering::Relaxed);
            };
            let Some(world) = generate_world_with_archetype(
                size,
                seed,
                archetype,
                &cancelled,
                &|fraction| report(fraction * WORLD_SHARE),
            ) else {
                return;
            };
            let mut scheduler = Scheduler::starting_at(tick);
            if !vegetation::seed_all_cancellable(&world, &mut scheduler, tick, &cancelled, &|f| {
                report(WORLD_SHARE + (1.0 - WORLD_SHARE) * f)
            }) {
                return;
            }
            scheduler.schedule_at(next_hour_tick(tick), TaskKind::TimeOfDayChanged);
            scheduler.schedule_at(next_season_tick(tick), TaskKind::SeasonChanged);
            report(1.0);
            let _ = sender.send(GeneratedWorld {
                world,
                scheduler,
                params,
            });
        })
        .expect("world generation thread");

    GenerationJob {
        receiver: Mutex::new(receiver),
        cancel,
        progress,
        params,
        handle: Some(handle),
    }
}

/// Запускает генерацию мира в отдельном потоке. Повторный запрос с теми же
/// параметрами игнорируется; параметры, равные уже установленному миру и
/// без активной генерации, тоже не перезапускают карту.
///
/// Старый мир перед стартом выгружается: генерация занимает секунды, и
/// держать две карты в ОЗУ (десятки МБ на больших размерах) незачем.
pub(crate) fn request_world(
    state: &mut GameState,
    generation: &mut WorldGeneration,
    size: WorldSize,
    seed: u64,
    tick: u64,
) {
    request_world_with_archetype(state, generation, size, seed, None, tick);
}

/// Запрос генерации с явным архетипом рельефа (`None` — случайный по seed).
pub(crate) fn request_world_with_archetype(
    state: &mut GameState,
    generation: &mut WorldGeneration,
    size: WorldSize,
    seed: u64,
    archetype: Option<MapArchetype>,
    tick: u64,
) {
    // Пока мир сохранён/загружается в фоне, новый запрос ждёт: иначе
    // результат операции подменит только что запущенную генерацию.
    if state.saving || state.loading {
        return;
    }
    let params = GenerationParams { size, seed, archetype };
    // Возврат к параметрам уже установленного мира отменяет идущую
    // генерацию: пересобирать ту же карту незачем.
    let applied = state.world.is_some()
        && state.world_size == size
        && state.seed == seed
        && state.world_archetype == archetype;
    if applied {
        generation.cancel();
        state.generating = false;
        return;
    }
    if generation.requested == Some(params) {
        return;
    }
    if let Some(job) = generation.job.take() {
        job.cancel.store(true, Ordering::Relaxed);
        generation.retired.push(job);
        generation.pending = Some(PendingGeneration { params, tick });
        generation.requested = Some(params);
        generation.progress = 0.0;
        generation.started = None;
        state.generating = true;
        state.world = None;
        state.set_controlled(None);
        state.dirty_tiles.release();
        return;
    }
    if !generation.retired.is_empty() {
        generation.pending = Some(PendingGeneration { params, tick });
        generation.requested = Some(params);
        generation.progress = 0.0;
        generation.started = None;
        state.generating = true;
        return;
    }
    generation.job = Some(spawn_generation(params, tick));
    generation.requested = Some(params);
    generation.progress = 0.0;
    generation.started = Some(Instant::now());
    state.generating = true;

    // Старый мир выгружается сразу: дальше на экране только прогресс-бар,
    // а рендер сцену снимет сам (см. `render_world`). Захват существа и
    // выбор редактора ссылаются на id прежнего мира — сбрасываются.
    state.world = None;
    state.set_controlled(None);
    state.dirty_tiles.release();
}

/// Забирает готовый мир из фонового потока и устанавливает его в игру.
/// Пока job активен, тики симуляции стоят; после установки мир оживает.
pub(crate) fn poll_world_generation(
    mut generation: ResMut<WorldGeneration>,
    mut state: ResMut<GameState>,
    mut scheduler: ResMut<SchedulerRes>,
    mut acc: ResMut<TickAccumulator>,
    clock: Res<ClockRes>,
    mut times: ResMut<GenerationTimes>,
) {
    // Заводить следующие потоки можно только после фактического завершения
    // всех отменённых потоков и их ручек.
    generation.retired.retain_mut(|job| {
        let finished = job
            .handle
            .as_ref()
            .is_some_and(|handle| handle.is_finished());
        if !finished {
            return true;
        }
        if let Some(handle) = job.handle.take() {
            let _ = handle.join();
        }
        // Ожидающийся мир отменённого job уничтожается здесь же.
        let _ = job
            .receiver
            .lock()
            .expect("generation receiver mutex")
            .try_recv();
        false
    });

    if let Some(job) = generation.job.take() {
        let finished = job
            .handle
            .as_ref()
            .is_some_and(|handle| handle.is_finished());
        if !finished {
            let progress = job.progress.load(Ordering::Relaxed) as f32 / 1000.0;
            if generation.progress != progress {
                generation.progress = progress;
            }
            generation.job = Some(job);
        } else {
            let params = job.params;
            let cancelled = job.cancel.load(Ordering::Relaxed);
            let mut job = job;
            if let Some(handle) = job.handle.take() {
                let _ = handle.join();
            }
            let received = job
                .receiver
                .lock()
                .expect("generation receiver mutex")
                .try_recv();
            match received {
                Ok(generated) if !cancelled
                    && generation.pending.is_none() && generation.requested == Some(params) =>
                {
                    let mut world = generated.world;
                    world.ambient_temperature_c = climate::ambient_temperature_c(clock.0.tick);
                    world.load_static_data();
                    state.world = Some(world);
                    state.world_size = generated.params.size;
                    state.seed = generated.params.seed;
                    state.world_archetype = generated.params.archetype;
                    scheduler.0 = generated.scheduler;
                    acc.seconds = 0.0;
                    state.mark_world_replaced();
                    generation.requested = None;
                    generation.progress = 1.0;
                    if let Some(started) = generation.started.take() {
                        times.record(
                            generated.params.size.tiles(),
                            started.elapsed().as_secs_f32(),
                        );
                    }
                }
                Ok(_) => {}
                Err(TryRecvError::Disconnected) => {
                    if !cancelled {
                        generation.requested = None;
                        generation.progress = 0.0;
                        generation.started = None;
                        state.generating = false;
                        warn!("Фоновая генерация завершилась без результата");
                    }
                }
                Err(TryRecvError::Empty) => {
                    warn!("Фоновая генерация завершилась до отправки результата");
                }
            }
        }
    }
    if generation.job.is_none()
        && generation.retired.is_empty()
        && let Some(next) = generation.pending.take()
    {
        generation.job = Some(spawn_generation(next.params, next.tick));
        generation.requested = Some(next.params);
        generation.progress = 0.0;
        generation.started = Some(Instant::now());
        state.generating = true;
    }
}

/// Пока идёт генерация, старый мир уже выгружен: его планировщик (цепочки
/// растительности, культуры, станции) тоже освобождается — иначе десятки
/// тысяч задач висят в памяти до установки нового мира.
pub(crate) fn release_old_world_scheduler(
    state: Res<GameState>,
    mut scheduler: ResMut<SchedulerRes>,
    mut released: Local<bool>,
) {
    let generating = state.generating && !state.saving;
    if !generating {
        *released = false;
        return;
    }
    if !*released {
        *released = true;
        scheduler.0 = Scheduler::default();
    }
}

/// Стартовая генерация: вместо блокирующего PostStartup — фоновая задача.
pub(crate) fn start_initial_generation(
    mut state: ResMut<GameState>,
    mut generation: ResMut<WorldGeneration>,
    clock: Res<ClockRes>,
) {
    let size = state.world_size;
    let seed = state.seed;
    request_world(&mut state, &mut generation, size, seed, clock.0.tick);
}

#[cfg(test)]
#[path = "../tests/generation_app.rs"]
mod tests;
