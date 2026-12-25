//! Палитра Dark Material UI (alpha 0.9) и мелкие фабрики узлов.

use bevy::prelude::*;

// ##################################################

pub const RED: Color = Color::srgba(0.96, 0.24, 0.24, 1.0);

/// Положительный статус в списках (например, «внутри» у жителя шалаша).
pub const GREEN: Color = Color::srgba(0.45, 0.85, 0.36, 0.95);

pub const YELLOW: Color = Color::srgba(0.96, 0.84, 0.32, 1.0);

pub const PURPLE: Color = Color::srgba(0.50, 0.25, 1.0, 1.0);

// ##################################################

/// Фон панелей.
pub const BACKGROUND: Color = Color::srgba(0.13, 0.13, 0.13, 0.90);

/// Поверхность кнопки (обычная).
pub const SURFACE: Color = Color::srgba(0.20, 0.20, 0.20, 0.90);

/// Поверхность кнопки при наведении.
pub const SURFACE_HOVER: Color = Color::srgba(0.30, 0.30, 0.30, 0.90);

/// Активная кнопка (например, выбранная скорость).
pub const SURFACE_ACTIVE: Color = Color::srgba(0.4, 0.6, 0.8, 0.90);

/// Приглушённая (недоступная в текущем режиме) кнопка.
pub const SURFACE_DISABLED: Color = Color::srgba(0.16, 0.16, 0.16, 0.60);

/// Оверлей модального окна.
pub const OVERLAY: Color = Color::srgba(0.0, 0.0, 0.0, 0.75);

/// Кнопка, ожидающая назначения клавиши (захват бинда).
pub const SURFACE_CAPTURE: Color = Color::srgba(0.42, 0.45, 0.52, 0.90);

/// Основной цвет текста.
pub const TEXT: Color = Color::srgba(0.92, 0.92, 0.92, 0.90);

/// Приглушённый текст.
pub const TEXT_DIM: Color = Color::srgba(0.70, 0.70, 0.70, 0.90);

/// Разделительная линия.
pub const BORDER: Color = Color::srgba(0.38, 0.38, 0.38, 0.90);

/// Урон в расширенном тултипе предмета.
pub const STAT_DAMAGE: Color = Color::srgba(0.95, 0.38, 0.34, 0.95);

/// Питательность еды в расширенном тултипе предмета.
pub const STAT_FOOD: Color = Color::srgba(0.45, 0.85, 0.36, 0.95);

/// Скорость атаки в расширенном тултипе предмета.
pub const STAT_ATTACK_SPEED: Color = Color::srgba(0.38, 0.84, 0.88, 0.95);

/// Рейтинг брони в расширенном тултипе предмета.
pub const STAT_ARMOR: Color = Color::srgba(0.68, 0.76, 0.92, 0.95);

/// Подпись о возможности посадки предмета.
pub const PLANTABLE: Color = Color::srgb_u8(0xAA, 0xFF, 0x00);

// -----------------------------------------------------------------------------
// Floating windows — Dark Material
// -----------------------------------------------------------------------------

/// Фон плавающего окна.
/// Чуть менее прозрачный, чем обычные панели:
/// перекрывающиеся окна должны оставаться читаемыми.
pub const WINDOW_BACKGROUND: Color = Color::srgba(0.115, 0.115, 0.135, 0.975);

/// Обводка неактивного окна.
pub const WINDOW_BORDER: Color = Color::srgba(0.38, 0.38, 0.42, 0.60);

/// Обводка активного окна.
pub const WINDOW_BORDER_ACTIVE: Color = Color::srgba(0.53, 0.72, 0.98, 0.85);

/// Поверхность интерактивного элемента.
pub const WINDOW_SURFACE: Color = Color::srgba(0.19, 0.19, 0.22, 1.0);

/// Поверхность при наведении.
pub const WINDOW_SURFACE_HOVER: Color = Color::srgba(0.27, 0.28, 0.33, 1.0);

/// Фон слота.
pub const SLOT_BACKGROUND: Color = Color::srgba(0.16, 0.16, 0.19, 1.0);

/// Фон слота при наведении.
pub const SLOT_HOVER: Color = Color::srgba(0.24, 0.27, 0.33, 1.0);

/// Рамка слота при наведении.
pub const SLOT_BORDER_HOVER: Color = Color::srgba(0.52, 0.72, 1.0, 0.95);

/// Фон кнопки закрытия при наведении.
pub const CLOSE_HOVER: Color = Color::srgba(0.90, 0.24, 0.27, 0.85);

/// Фон полосы характеристики.
pub const BAR_TRACK: Color = Color::srgba(0.22, 0.22, 0.26, 1.0);

pub const BAR_HP: Color = Color::srgb_u8(0xEF, 0x53, 0x50);
pub const BAR_HUNGER: Color = Color::srgb_u8(0xFF, 0xA7, 0x26);
pub const BAR_ARMOR: Color = Color::srgb_u8(0x90, 0xCA, 0xF9);

/// Тень плавающего окна.
pub const WINDOW_SHADOW: Color = Color::srgba(0.0, 0.0, 0.0, 0.42);

// Геометрия.

pub const WINDOW_RADIUS: f32 = 18.0;
pub const WINDOW_PADDING: f32 = 16.0;

pub const BUTTON_RADIUS: f32 = 10.0;
pub const SLOT_RADIUS: f32 = 10.0;
pub const BAR_RADIUS: f32 = 6.0;

pub const WINDOW_GAP: f32 = 10.0;
pub const WINDOW_TITLE_HEIGHT: f32 = 36.0;
