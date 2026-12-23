//! Оценка времени генерации мира по прошлым замерам.
//!
//! Генерация на большой карте занимает секунды, и прогресс-бару нужно
//! показать, сколько осталось. Время растёт нелинейно с размером карты,
//! поэтому замеры хранятся и усредняются отдельно по каждой стороне мира:
//! для каждого размера держатся последние `MAX_SAMPLES_PER_SIDE` замеров,
//! а оценка — среднее время именно для запрошенного размера.
//!
//! Файл `generation_times.json` читается один раз при старте и пишется
//! **только при выходе** — никаких записей на диск во время игры.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

/// Сколько последних замеров храним для каждого размера мира.
const MAX_SAMPLES_PER_SIDE: usize = 3;

const TIMES_PATH: &str = "generation_times.json";

/// Один замер: сторона карты в тайлах и полное время генерации (с посевом
/// растительности) в секундах.
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
struct Sample {
    side: u32,
    secs: f32,
}

/// Таблица замеров времени генерации (ресурс). Пишется на диск при выходе
/// из игры (`Drop` ресурса — Last-система `AppExit` не гарантирует кадра
/// после закрытия окна), читается один раз при старте.
#[derive(Resource, Default)]
pub struct GenerationTimes {
    samples: Vec<Sample>,
    path: PathBuf,
    dirty: bool,
}

impl GenerationTimes {
    /// Читает таблицу с диска. Битый файл — пустая таблица (оценки просто
    /// не будет, прогресс-бар покажет проценты без «осталось»).
    pub fn load(path: &Path) -> Self {
        let samples = fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<Sample>>(&text).ok())
            .unwrap_or_default();
        // Старый файл может содержать больше лимита записей на размер:
        // оставляем последние в пределах лимита, сохраняя порядок.
        let mut per_side = HashMap::new();
        let mut kept = Vec::new();
        for sample in samples.into_iter().rev().filter(|sample| {
            sample.side > 0 && sample.secs.is_finite() && sample.secs > 0.0
        }) {
            let count: &mut usize = per_side.entry(sample.side).or_insert(0);
            if *count >= MAX_SAMPLES_PER_SIDE {
                continue;
            }
            *count += 1;
            kept.push(sample);
        }
        kept.reverse();
        Self {
            samples: kept,
            path: path.to_path_buf(),
            dirty: false,
        }
    }

    /// Пишет таблицу на диск. Ошибка не фатальна.
    pub fn save(&self, path: &Path) {
        if let Ok(json) = serde_json::to_string_pretty(&self.samples) {
            let _ = fs::write(path, json);
        }
    }

    /// Добавляет замер полного времени генерации карты `side`. Для каждого
    /// размера хранится не больше `MAX_SAMPLES_PER_SIDE` последних замеров.
    pub fn record(&mut self, side: u32, secs: f32) {
        if side == 0 || !secs.is_finite() || secs <= 0.0 {
            return;
        }
        if let Some(first) = self
            .samples
            .iter()
            .position(|sample| sample.side == side)
        {
            let count = self
                .samples
                .iter()
                .filter(|sample| sample.side == side)
                .count();
            if count >= MAX_SAMPLES_PER_SIDE {
                self.samples.remove(first);
            }
        }
        self.samples.push(Sample { side, secs });
        self.dirty = true;
    }

    /// Ожидаемое время генерации карты `side`, секунды — среднее по
    /// замерам именно для этого размера. `None` — замеров такого размера
    /// ещё нет.
    pub fn estimate_secs(&self, side: u32) -> Option<f32> {
        if side == 0 {
            return None;
        }
        let mut sum = 0.0_f64;
        let mut count = 0_u32;
        for sample in &self.samples {
            if sample.side == side {
                sum += sample.secs as f64;
                count += 1;
            }
        }
        (count > 0).then_some((sum / count as f64) as f32)
    }

    /// Число замеров (для тестов и отладки).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.samples.len()
    }
}

impl Drop for GenerationTimes {
    /// Запись на диск только при выходе: ресурс уничтожается вместе с App.
    fn drop(&mut self) {
        if self.dirty && !self.path.as_os_str().is_empty() {
            self.save(&self.path);
        }
    }
}

/// Путь к generation_times.json — рядом с settings.json: замеры не должны
/// разъезжаться с настройками при разных способах запуска (cargo run из
/// корня проекта или exe напрямую).
pub fn times_path() -> PathBuf {
    let settings = crate::app::settings::settings_path();
    match settings.parent() {
        Some(directory) => directory.join(TIMES_PATH),
        None => PathBuf::from(TIMES_PATH),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Оценка берёт среднее только по замерам своего размера и не зависит
    /// от замеров других размеров.
    #[test]
    fn estimate_uses_average_for_same_side() {
        let mut times = GenerationTimes::default();
        times.record(1024, 2.0);
        times.record(256, 0.2);
        times.record(1024, 4.0);
        let estimate = times.estimate_secs(1024).expect("замеры 1024 есть");
        assert!((estimate - 3.0).abs() < 0.01, "оценка {estimate}");
        let small = times.estimate_secs(256).expect("замер 256 есть");
        assert!((small - 0.2).abs() < 0.01, "оценка {small}");
        assert!(times.estimate_secs(512).is_none());
    }

    /// Для каждого размера хранятся последние замеры в пределах лимита (FIFO).
    #[test]
    fn keeps_latest_samples_per_side() {
        let mut times = GenerationTimes::default();
        for secs in [1.0, 2.0, 3.0, 4.0] {
            times.record(512, secs);
        }
        assert_eq!(times.len(), 3);
        let estimate = times.estimate_secs(512).expect("замеры 512 есть");
        assert!((estimate - 3.0).abs() < 0.01, "среднее последних трёх: {estimate}");

        times.record(256, 0.5);
        assert_eq!(times.len(), 4);
        let small = times.estimate_secs(256).expect("замер 256 есть");
        assert!((small - 0.5).abs() < 0.01, "оценка {small}");
    }

    /// Битые (отрицательные/нулевые) замеры не принимаются.
    #[test]
    fn invalid_samples_are_ignored() {
        let mut times = GenerationTimes::default();
        times.record(0, 1.0);
        times.record(256, 0.0);
        times.record(256, f32::NAN);
        assert_eq!(times.len(), 0);
        assert!(times.estimate_secs(256).is_none());
    }

    /// Старый файл с лишними записями одного размера читается и
    /// обрезается до лимита последних замеров на размер.
    #[test]
    fn load_keeps_latest_per_side() {
        let path = std::env::temp_dir().join("adem_generation_times_load_test.json");
        let raw = vec![
            Sample { side: 256, secs: 1.0 },
            Sample { side: 256, secs: 2.0 },
            Sample { side: 256, secs: 3.0 },
            Sample { side: 256, secs: 4.0 },
            Sample { side: 512, secs: 5.0 },
            Sample { side: 0, secs: 9.0 },
        ];
        fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let times = GenerationTimes::load(&path);
        let _ = fs::remove_file(&path);

        assert_eq!(times.len(), 4);
        let small = times.estimate_secs(256).expect("замеры 256 есть");
        assert!((small - 3.0).abs() < 0.01, "оценка {small}");
        let medium = times.estimate_secs(512).expect("замер 512 есть");
        assert!((medium - 5.0).abs() < 0.01, "оценка {medium}");
    }
}
