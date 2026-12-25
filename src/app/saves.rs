//! Сохранение и загрузка игры в файлы слотов `saves/save_N.adem`.
//!
//! IO живёт здесь (app-слой); сериализация — в `simulation/save.rs`
//! без зависимости от Bevy. UI шлёт запросы-сообщения со слотом, системы
//! ниже выполняют их в фоновом потоке и обновляют экран слотов.
//!
//! Почему в фоне: сериализация и разбор большого мира — такая же тяжёлая
//! работа, как генерация, и на главном потоке она давала те же фризы.
//! Загрузка читает файл в фоне, пока старый мир продолжает жить. Сохранение
//! временно забирает мир и планировщик в поток (копировать их нельзя) и
//! возвращает их вместе с результатом; на это время `GameState::saving`
//! останавливает тики и блокирует второй запрос.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use bevy::prelude::*;

use crate::app::generation::WorldGeneration;
use crate::app::localization::Localization;
use crate::app::settings::Settings;
use crate::app::state::{ClockRes, GameState, SchedulerRes, TickAccumulator};
use crate::simulation::save::{self, SaveHeader, SavedControl, SavedGame};
use crate::simulation::{GameClock, Scheduler, World};
use crate::ui::pause_menu::{
    PauseMenuRoot, PauseMenuView, SaveStatusText, SlotLabel, close_menu, set_status_text,
    slot_label,
};

/// Число слотов сохранения (решение автора: save_1..save_4).
pub const SAVE_SLOTS: u8 = 4;

/// Запрос UI: записать текущую симуляцию в слот (нумерация с 1).
#[derive(Message)]
pub struct SaveGameRequest(pub u8);

/// Запрос UI: загрузить симуляцию из слота (нумерация с 1).
#[derive(Message)]
pub struct LoadGameRequest(pub u8);

/// Результат фонового сохранения: мир и планировщик возвращаются обратно.
type SaveOutcome = (World, Scheduler, u8, Result<(), String>);

/// Результат фоновой загрузки: слот и разобранное сохранение либо ошибка.
type LoadOutcome = (u8, Result<SavedGame, String>);

/// Активные фоновые операции сохранения/загрузки.
#[derive(Resource, Default)]
pub(crate) struct SaveLoadTasks {
    /// `Receiver` не `Sync`, а ресурс Bevy обязан быть `Send + Sync`:
    /// каналы заворачиваются в мьютекс (проверка раз в кадр).
    save: Option<Mutex<Receiver<SaveOutcome>>>,
    load: Option<Mutex<Receiver<LoadOutcome>>>,
}

/// Каталог сохранений: рабочий каталог при `cargo run` (там уже лежит
/// папка `saves`), иначе рядом с exe.
fn saves_dir() -> PathBuf {
    let cwd = PathBuf::from("saves");
    if cwd.is_dir() {
        return cwd;
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("saves")
}

/// Путь к файлу слота (слоты нумеруются с 1).
fn slot_path(slot: u8) -> PathBuf {
    saves_dir().join(format!("save_{slot}.adem"))
}

/// Заголовок слота без чтения тела файла — для подписей кнопок.
/// None — слота нет или файл не читается (в списке он выглядит пустым).
pub fn slot_info(slot: u8) -> Option<SaveHeader> {
    let mut file = fs::File::open(slot_path(slot)).ok()?;
    let mut prefix = [0_u8; 256];
    let len = file.read(&mut prefix).ok()?;
    save::read_header(&prefix[..len]).ok()
}

pub struct SavesPlugin;

impl Plugin for SavesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SaveLoadTasks>()
            .add_message::<SaveGameRequest>()
            .add_message::<LoadGameRequest>()
            .add_systems(
                Update,
                (
                    handle_save_request,
                    handle_load_request,
                    poll_save_task,
                    poll_load_task,
                ),
            );
    }
}

/// Кладёт сохранение текущей симуляции в слот **в фоновом потоке**.
/// Мир и планировщик временно переезжают в поток и возвращаются вместе с
/// результатом: копировать большой мир дороже самой записи, а держать
/// `&World` на главном потоке нельзя (симуляция его мутирует).
fn handle_save_request(
    mut requests: MessageReader<SaveGameRequest>,
    mut state: ResMut<GameState>,
    clock: Res<ClockRes>,
    mut sched: ResMut<SchedulerRes>,
    mut tasks: ResMut<SaveLoadTasks>,
    localization: Res<Localization>,
    status: Query<Entity, With<SaveStatusText>>,
    mut texts: Query<&mut Text, Without<SlotLabel>>,
) {
    for request in requests.read() {
        let slot = request.0.clamp(1, SAVE_SLOTS);
        if state.generating || state.loading {
            set_status_text(
                &status,
                &mut texts,
                localization.get("ui.save_busy.text"),
            );
            continue;
        }
        if state.saving {
            set_status_text(
                &status,
                &mut texts,
                localization.get("ui.save_already.text"),
            );
            continue;
        }
        let Some(world) = state.world.take() else {
            set_status_text(
                &status,
                &mut texts,
                localization.get("ui.save_no_world.text"),
            );
            continue;
        };
        let controlled = state
            .controlled
            .filter(|&id| world.entities.get(id).is_some());
        let control = SavedControl {
            controlled,
            controlled_ai: controlled.is_some() && state.controlled_ai,
        };
        let scheduler = std::mem::take(&mut sched.0);
        let clock = clock.0;
        state.saving = true;
        set_status_text(&status, &mut texts, localization.get("ui.saving.text"));

        let (sender, receiver) = channel();
        std::thread::Builder::new()
            .name("save-game".to_string())
            .spawn(move || {
                let bytes = save::save_game_with_control(
                    &world,
                    &clock,
                    &scheduler,
                    crate::app::GAME_VERSION,
                    control,
                );
                let dir = saves_dir();
                let path = dir.join(format!("save_{slot}.adem"));
                let result = fs::create_dir_all(&dir)
                    .and_then(|_| fs::write(&path, &bytes))
                    .map_err(|e| e.to_string());
                let _ = sender.send((world, scheduler, slot, result));
            })
            .expect("save thread");
        tasks.save = Some(Mutex::new(receiver));
    }
}

/// Загружает симуляцию из слота: чтение и разбор файла идут в фоне,
/// старый мир продолжает жить до готовности нового.
fn handle_load_request(
    mut requests: MessageReader<LoadGameRequest>,
    mut state: ResMut<GameState>,
    mut generation: ResMut<WorldGeneration>,
    mut tasks: ResMut<SaveLoadTasks>,
    localization: Res<Localization>,
    status: Query<Entity, With<SaveStatusText>>,
    mut texts: Query<&mut Text, Without<SlotLabel>>,
) {
    for request in requests.read() {
        let slot = request.0.clamp(1, SAVE_SLOTS);
        if state.saving || state.loading {
            set_status_text(
                &status,
                &mut texts,
                localization.get("ui.save_busy.text"),
            );
            continue;
        }
        // Загрузка отменяет фоновую генерацию: иначе её результат придёт
        // позже и подменит загруженный мир.
        generation.cancel();
        state.generating = false;
        state.loading = true;
        set_status_text(&status, &mut texts, localization.get("ui.loading.text"));

        let (sender, receiver) = channel();
        let slot_text = slot.to_string();
        let unavailable_template = localization.get("ui.load_slot_unavailable.text").to_string();
        let error_template = localization.get("ui.load_slot_error.text").to_string();
        std::thread::Builder::new()
            .name("load-game".to_string())
            .spawn(move || {
                let result = fs::read(slot_path(slot))
                    .map_err(|e| {
                        Localization::format_template(
                            &unavailable_template,
                            &[&slot_text, &e.to_string()],
                        )
                    })
                    .and_then(|bytes| {
                        save::load_game(&bytes).map_err(|e| {
                            Localization::format_template(
                                &error_template,
                                &[&slot_text, &e.to_string()],
                            )
                        })
                    });
                let _ = sender.send((slot, result));
            })
            .expect("load thread");
        tasks.load = Some(Mutex::new(receiver));
    }
}

/// Применяет результат фонового сохранения: возвращает мир и планировщик,
/// обновляет статус и подпись слота.
fn poll_save_task(
    mut tasks: ResMut<SaveLoadTasks>,
    mut state: ResMut<GameState>,
    mut sched: ResMut<SchedulerRes>,
    mut generation: ResMut<WorldGeneration>,
    clock: Res<ClockRes>,
    localization: Res<Localization>,
    status: Query<Entity, With<SaveStatusText>>,
    mut texts: Query<&mut Text, Without<SlotLabel>>,
    mut slot_labels: Query<(&SlotLabel, &mut Text)>,
) {
    let received = {
        let Some(receiver) = tasks.save.as_ref() else {
            return;
        };
        receiver
            .lock()
            .expect("save receiver mutex")
            .try_recv()
    };
    match received {
        Ok((world, scheduler, slot, result)) => {
            tasks.save = None;
            state.world = Some(world);
            sched.0 = scheduler;
            state.saving = false;
            match result {
                Ok(()) => {
                    set_status_text(
                        &status,
                        &mut texts,
                        &localization.format("ui.saved_slot.text", &[&slot.to_string()]),
                    );
                    let info = slot_info(slot);
                    for (label, mut text) in &mut slot_labels {
                        if label.0 == slot {
                            **text = slot_label(slot, info.as_ref(), &localization);
                        }
                    }
                }
                Err(e) => {
                    set_status_text(
                        &status,
                        &mut texts,
                        &localization.format("ui.save_error.text", &[&e]),
                    );
                }
            }
        }
        Err(TryRecvError::Empty) => {}
        Err(TryRecvError::Disconnected) => {
            // Поток завершился без результата (паника): мир потерян.
            // Пересоздаём его по текущим параметрам, чтобы игра не осталась
            // без мира; сообщаем об ошибке.
            tasks.save = None;
            state.saving = false;
            warn!("Фоновое сохранение завершилось без результата");
            set_status_text(
                &status,
                &mut texts,
                localization.get("ui.save_failed_recreate.text"),
            );
            let size = state.world_size;
            let seed = state.seed;
            crate::app::generation::request_world(
                &mut state,
                &mut generation,
                size,
                seed,
                clock.0.tick,
            );
        }
    }
}

/// Применяет результат фоновой загрузки: подменяет мир, часы и планировщик,
/// закрывает меню и снимает паузу.
fn poll_load_task(
    mut commands: Commands,
    mut tasks: ResMut<SaveLoadTasks>,
    mut state: ResMut<GameState>,
    mut clock: ResMut<ClockRes>,
    mut sched: ResMut<SchedulerRes>,
    mut acc: ResMut<TickAccumulator>,
    settings: Res<Settings>,
    localization: Res<Localization>,
    status: Query<Entity, With<SaveStatusText>>,
    mut texts: Query<&mut Text, Without<SlotLabel>>,
    roots: Query<Entity, With<PauseMenuRoot>>,
    mut view: ResMut<PauseMenuView>,
) {
    let received = {
        let Some(receiver) = tasks.load.as_ref() else {
            return;
        };
        receiver
            .lock()
            .expect("load receiver mutex")
            .try_recv()
    };
    match received {
        Ok((_slot, Ok(loaded))) => {
            tasks.load = None;
            let size = loaded.world.size;
            let mut world = loaded.world;
            world.load_static_data();
            state.world = Some(world);
            state.world_size = size;
            state.seed = loaded.seed;
            state.world_archetype = None;
            clock.0 = GameClock { tick: loaded.tick };
            sched.0 = loaded.scheduler;
            // Аккумулятор старого мира не переносится: тики начинаются с файла.
            acc.seconds = 0.0;
            // Новая эпоха мира: камера один раз центрируется на загруженной
            // карте, рендер сбрасывает блоки и спрайты.
            state.mark_world_replaced();
            if let Some(id) = loaded.control.controlled
                && state
                    .world
                    .as_ref()
                    .is_some_and(|world| world.entities.get(id).is_some())
            {
                state.set_controlled(Some(id));
                state.controlled_ai = loaded.control.controlled_ai;
            }
            close_menu(&mut commands, &roots, &mut state, &mut view, &settings);
        }
        Ok((_slot, Err(message))) => {
            tasks.load = None;
            state.loading = false;
            set_status_text(
                &status,
                &mut texts,
                &localization.format("ui.load_error.text", &[&message]),
            );
        }
        Err(TryRecvError::Empty) => {}
        Err(TryRecvError::Disconnected) => {
            tasks.load = None;
            state.loading = false;
            set_status_text(
                &status,
                &mut texts,
                localization.get("ui.load_failed.text"),
            );
        }
    }
}
