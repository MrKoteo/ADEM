//! Тесты биомного эмбиента: выбор биома по пробе тайлов вокруг камеры.
//! Звук не проверяем — только чистые правила выбора трека.

use crate::app::audio::{AmbientBiome, classify_biome, sample_biome};
use crate::simulation::tile::TileType;
use crate::simulation::world::{TilePos, World, WorldSize};

/// Биом включается только при заметном преобладании (не меньше 2/5 пробы):
/// отдельная роща в степи и ничья на границе звук не переключают.
#[test]
fn biome_needs_dominant_share() {
    assert_eq!(classify_biome(0, 0, 25), None);
    assert_eq!(classify_biome(25, 0, 25), Some(AmbientBiome::Mountains));
    assert_eq!(classify_biome(0, 25, 25), Some(AmbientBiome::Forest));
    // Ровно 40% — уже достаточно; 36% — нет.
    assert_eq!(classify_biome(10, 0, 25), Some(AmbientBiome::Mountains));
    assert_eq!(classify_biome(0, 10, 25), Some(AmbientBiome::Forest));
    assert_eq!(classify_biome(9, 0, 25), None);
    // Ничья — неоднозначная зона, держим прежний звук.
    assert_eq!(classify_biome(10, 10, 25), None);
    // Побеждает тот, кого больше.
    assert_eq!(classify_biome(12, 10, 25), Some(AmbientBiome::Mountains));
    assert_eq!(classify_biome(10, 12, 25), Some(AmbientBiome::Forest));
    // Пустая проба (центр вне мира) — тишина.
    assert_eq!(classify_biome(0, 0, 0), None);
}

/// Проба 5×5 читает реальные тайлы мира: горы и лес (ForestGrass/Moss).
#[test]
fn sample_biome_reads_tiles_around_center() {
    let mut world = World::new(WorldSize::new(256), 1);
    let center = TilePos { x: 20, y: 20 };
    for dy in -2..=2 {
        for dx in -2..=2 {
            world.set_terrain(TilePos { x: center.x + dx, y: center.y + dy }, TileType::Mountain);
        }
    }
    assert_eq!(sample_biome(&world, center), Some(AmbientBiome::Mountains));

    for dy in -2..=2 {
        for dx in -2..=2 {
            let pos = TilePos { x: center.x + dx, y: center.y + dy };
            // Мох — тоже лес: он появляется пятнами внутри лесного биома.
            let kind = if (dx + dy) % 2 == 0 {
                TileType::ForestGrass
            } else {
                TileType::Moss
            };
            world.set_terrain(pos, kind);
        }
    }
    assert_eq!(sample_biome(&world, center), Some(AmbientBiome::Forest));

    // Проба за границей мира не паникует и даёт тишину.
    assert_eq!(sample_biome(&world, TilePos { x: -100, y: -100 }), None);
}
