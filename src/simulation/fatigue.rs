//! Усталость существа: долг от действий, восстановление в покое и во сне.
//!
//! Действия и движение копят усталость (0..FATIGUE_MAX). В покое и во сне
//! усталость восстанавливается; каждое восстановленное очко списывает
//! сытость через `Hunger::spend`.

use super::hunger::Activity;
use super::time::{GAME_SECS_PER_TICK, SECS_PER_HOUR};

/// Максимум шкалы усталости: 0 — бодрость, 100 — изнеможение.
pub const FATIGUE_MAX: f32 = 100.0;

/// Минимальная усталость, при которой можно лечь спать.
pub const SLEEP_MIN_FATIGUE: f32 = 10.0;

/// Усталость, при которой сон прекращается: существо отдохнуло.
pub const SLEEP_WAKE_FATIGUE: f32 = 5.0;

/// Сытость, ниже которой сон прерывается голодом.
pub const SLEEP_WAKE_HUNGER: f32 = 20.0;

/// Максимальная длительность одного сна — восемь игровых часов.
pub const SLEEP_MAX_TICKS: u64 = 8 * SECS_PER_HOUR / GAME_SECS_PER_TICK as u64;

/// Восстановление усталости в покое за тик (базовая скорость).
const REST_RECOVERY_PER_TICK: f32 = 0.004;

/// Во сколько раз сон ускоряет восстановление усталости.
const SLEEP_RECOVERY_MULTIPLIER: f32 = 2.5;

/// Сколько сытости тратит восстановленное единицы усталости.
const HUNGER_PER_FATIGUE: f32 = 0.25;

/// Долг усталости за тик ходьбы.
const WALK_DEBT_PER_TICK: f32 = 0.0035;

/// Долг усталости за тик плавания.
const SWIM_DEBT_PER_TICK: f32 = 0.0055;

/// Долг усталости за одно результативное рабочее действие при нагрузке 1.0.
pub const WORK_FATIGUE: f32 = 0.2;

/// Спектр тяжести работы: 1.0 — обычное усилие; значения меньше — легче,
/// больше — тяжелее. Итоговая нагрузка делится на эффективность инструмента.
pub const WORK_LOAD_VERY_LIGHT: f32 = 0.35;
pub const WORK_LOAD_LIGHT: f32 = 0.6;
pub const WORK_LOAD_NORMAL: f32 = 1.0;
pub const WORK_LOAD_HEAVY: f32 = 1.5;
pub const WORK_LOAD_VERY_HEAVY: f32 = 2.5;

/// Усталость одного существа. Копия — показатель простой.
#[derive(Clone, Copy, Debug)]
pub struct Fatigue {
    /// Текущая усталость, всегда в [0, FATIGUE_MAX].
    value: f32,
}

impl Default for Fatigue {
    fn default() -> Self {
        Self::new()
    }
}

/// Равенство — только по значению (как у `Hunger`).
impl PartialEq for Fatigue {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Fatigue {
    /// Новая шкала: существо бодро.
    pub fn new() -> Self {
        Self { value: 0.0 }
    }
    /// Усталость с заданным значением.
    pub fn with_value(value: f32) -> Self {
        Self { value: value.clamp(0.0, FATIGUE_MAX) }
    }
    /// Текущая усталость.
    pub fn value(&self) -> f32 {
        self.value
    }
    /// Добавляет долг усталости; предел — `FATIGUE_MAX`.
    pub fn add(&mut self, amount: f32) {
        if amount > 0.0 {
            self.value = (self.value + amount).min(FATIGUE_MAX);
        }
    }
    /// Хватит ли усталости, чтобы уснуть.
    pub fn can_sleep(&self) -> bool {
        self.value > SLEEP_MIN_FATIGUE
    }
    /// Тик усталости и восстановления. Возвращает сытость, которую нужно
    /// списать за восстановление; действия только копят долг.
    pub fn tick(&mut self, activity: Activity, sleeping: bool) -> f32 {
        match activity {
            Activity::Walking => {
                self.add(WALK_DEBT_PER_TICK);
                0.0
            }
            Activity::Swimming => {
                self.add(SWIM_DEBT_PER_TICK);
                0.0
            }
            Activity::Idle => {
                let multiplier = if sleeping { SLEEP_RECOVERY_MULTIPLIER } else { 1.0 };
                let before = self.value;
                self.value = (self.value - REST_RECOVERY_PER_TICK * multiplier).max(0.0);
                (before - self.value) * HUNGER_PER_FATIGUE
            }
        }
    }
    /// Условия пробуждения.
    pub fn sleep_finished(&self, hunger: f32, sleep_ticks: u64) -> bool {
        sleep_ticks >= SLEEP_MAX_TICKS  ||  hunger < SLEEP_WAKE_HUNGER  ||  self.value < SLEEP_WAKE_FATIGUE
    }
}
