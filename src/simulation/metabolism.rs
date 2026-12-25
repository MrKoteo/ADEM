//! Метаболизм существа: скорость расхода сытости.
//!
//! Базовая скорость задаётся на существо, а `factor` — итоговый множитель
//! факторов, влияющих на существо. Расход делится на постоянный (по
//! активности за тик) и разовый за рабочее действие; оба масштабируются
//! фактором.

use super::hunger::Activity;

/// Базовый расход сытости за тик в покое, единиц за тик.
pub const BASE_METABOLISM_RATE: f32 = 0.00075;

/// Множитель метаболизма при ходьбе.
const WALKING_MULTIPLIER: f32 = 2.5;

/// Множитель метаболизма при плавании.
const SWIMMING_MULTIPLIER: f32 = 4.0;

/// Множитель метаболизма во сне.
const SLEEPING_MULTIPLIER: f32 = 0.9;

/// Разовый расход сытости по умолчанию (фактор 1.0) за одно рабочее действие.
const WORK_COST: f32 = 0.05;

/// Метаболизм существа.
#[derive(Clone, Copy, Debug)]
pub struct Metabolism {
    /// Базовая скорость расхода сытости за тик в покое.
    base_rate: f32,
    /// Итоговый множитель факторов, влияющих на существо; 1.0 — базовая норма.
    factor: f32,
}

impl Default for Metabolism {
    fn default() -> Self {
        Self::new(BASE_METABOLISM_RATE)
    }
}

/// Равенство — по параметрам (как у `Hunger` и `Fatigue`).
impl PartialEq for Metabolism {
    fn eq(&self, other: &Self) -> bool {
        self.base_rate == other.base_rate && self.factor == other.factor
    }
}

impl Metabolism {
    /// Новый метаболизм с заданной базовой скоростью и единичным фактором.
    pub fn new(base_rate: f32) -> Self {
        Self {
            base_rate: sanitize(base_rate, BASE_METABOLISM_RATE),
            factor: 1.0,
        }
    }

    /// Базовая скорость расхода сытости за тик в покое.
    pub fn base_rate(&self) -> f32 {
        self.base_rate
    }

    /// Текущий множитель факторов.
    pub fn factor(&self) -> f32 {
        self.factor
    }

    /// Меняет итоговый множитель факторов; отрицательный и NaN отсекаются.
    pub fn set_factor(&mut self, factor: f32) {
        if factor.is_finite() {
            self.factor = factor.max(0.0);
        }
    }

    /// Расход сытости за тик при данной активности и состоянии сна.
    pub fn drain_per_tick(&self, activity: Activity, sleeping: bool) -> f32 {
        let activity_multiplier = match activity {
            Activity::Idle if sleeping => SLEEPING_MULTIPLIER,
            Activity::Idle => 1.0,
            Activity::Walking => WALKING_MULTIPLIER,
            Activity::Swimming => SWIMMING_MULTIPLIER,
        };
        self.base_rate * self.factor * activity_multiplier
    }

    /// Разовый расход сытости за одно результативное рабочее действие.
    pub fn work_cost(&self) -> f32 {
        WORK_COST * self.factor
    }
}

/// Конечное неотрицательное значение или запасной вариант.
fn sanitize(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        fallback
    }
}
