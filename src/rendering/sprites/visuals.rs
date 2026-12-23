//! Границы рисунка текстур существ по альфа-каналу.

use super::*;

/// Непрозрачная область рисунка в текстуре, в долях ширины/высоты
/// (правая и нижняя границы — исключающие). Считается по альфа-каналу
/// один раз на текстуру; из неё выводятся «ноги на землю», зона пикинга
/// курсором и радиус дилатации контура выделения — ручные константы
/// протухали при каждой перерисовке спрайтов.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpriteAlphaBounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl SpriteAlphaBounds {
    /// Сдвиг спрайта вниз, в долях высоты, чтобы нижние пиксели рисунка
    /// стояли на земле: доля прозрачной полосы под рисунком.
    pub fn bottom_offset(self) -> f32 {
        1.0 - self.bottom
    }
}

/// Кэш видимых областей спрайтов существ по альфа-каналу их текстур.
/// Заполняется по мере загрузки ассетов (`update_entity_sprite_visuals`);
/// рендер и пикинг обязаны видеть один и тот же рисунок, поэтому источник
/// один — фактические пиксели текстуры.
#[derive(Resource, Default)]
pub(crate) struct EntitySpriteVisuals {
    map: HashMap<AtlasTexture, Option<SpriteAlphaBounds>>,
    /// Все текстуры существ отсканированы — дальше система бесплатна.
    warm: bool,
}

impl EntitySpriteVisuals {
    /// Границы рисунка текстуры. `None` — текстура ещё не отсканирована
    /// или непрозрачных пикселей в ней нет.
    pub(crate) fn bounds(&self, texture: AtlasTexture) -> Option<SpriteAlphaBounds> {
        self.map.get(&texture).copied().flatten()
    }
    /// Сдвиг «ног на землю» для текстуры; 0.0, пока границы неизвестны.
    pub(crate) fn bottom_offset(&self, texture: AtlasTexture) -> f32 {
        self.bounds(texture).map_or(0.0, SpriteAlphaBounds::bottom_offset)
    }
}

/// Непрозрачные границы рисунка по альфа-каналу (порог 128 — тот же, что
/// у контура выделения). `None` — формат не RGBA8 или рисунка нет.
pub(crate) fn scan_alpha_bounds(image: &Image) -> Option<SpriteAlphaBounds> {
    if image.texture_descriptor.format != TextureFormat::Rgba8UnormSrgb {
        return None;
    }
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = image.data.as_deref()?;
    // Уровень 0: у изображения с мипами `data` длиннее и содержит цепочку
    // уровней, границы считаются только по основному.
    let level_len = width as usize * height as usize * 4;
    if pixels.len() < level_len {
        return None;
    }
    let pixels = &pixels[..level_len];
    let row_len = width as usize * 4;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0, 0);
    // Построчный обход вместо `index % width` и `index / width` на каждый
    // непрозрачный пиксель: границы строки даёт `position`/`rposition`,
    // экстремумы по X обновляются один раз на строку.
    for (y, row) in pixels.chunks_exact(row_len).enumerate() {
        let row = row.as_chunks::<4>().0;
        let Some(first) = row.iter().position(|pixel| pixel[3] >= 128) else {
            continue;
        };
        let last = row
            .iter()
            .rposition(|pixel| pixel[3] >= 128)
            .unwrap_or(first);
        min_x = min_x.min(first as u32);
        max_x = max_x.max(last as u32);
        min_y = min_y.min(y as u32);
        max_y = max_y.max(y as u32);
    }
    (max_x >= min_x).then(|| SpriteAlphaBounds {
        left: min_x as f32 / width as f32,
        top: min_y as f32 / height as f32,
        right: (max_x + 1) as f32 / width as f32,
        bottom: (max_y + 1) as f32 / height as f32,
    })
}

/// Скан видимых областей текстур существ: кэш наполняется по мере загрузки
/// ассетов, после полного прогрева система сводится к раннему выходу.
/// Хэндлы текстур известны на старте, ассеты грузятся асинхронно — недостающие
/// досканиваются на следующих кадрах.
pub(crate) fn update_entity_sprite_visuals(
    atlases: Option<Res<TextureAtlases>>,
    images: Res<Assets<Image>>,
    server: Res<AssetServer>,
    mut visuals: ResMut<EntitySpriteVisuals>,
) {
    if visuals.warm {
        return;
    }
    let Some(atlases) = atlases else {
        return;
    };
    for &texture in atlases.entity_textures() {
        if visuals.map.contains_key(&texture) {
            continue;
        }
        let handle = atlases.source(texture);
        if let Some(image) = images.get(handle) {
            visuals.map.insert(texture, scan_alpha_bounds(image));
        } else if matches!(server.load_state(handle.id()), LoadState::Failed(_)) {
            // Окончательно упавшая PNG заменена в атласе плейсхолдером - фиксируем `None`.
            visuals.map.insert(texture, None);
        }
    }
    visuals.warm = visuals.map.len() == atlases.entity_textures().len();
}
