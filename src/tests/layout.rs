//! Диагностический отчёт о размерах структур и заполненности слоёв.
//! Запуск: `cargo test --bin ADEM layout_report -- --ignored --nocapture`.

use std::collections::HashMap;
use std::mem::{align_of, size_of};

use crate::simulation::chunk::{Chunk, ChunkExtras, ResourceLayers, SparseLayer, TerrainTiles};
use crate::simulation::containers::Container;
use crate::simulation::crops::Crop;
use crate::simulation::entities::{HumanMind, SimEntity};
use crate::simulation::heightmap::Heightmap;
use crate::simulation::items::ItemStack;
use crate::simulation::objects::{BuildingKind, ObjectKind, ObjectStage, WorldObject};
use crate::simulation::scheduler::{Task, TaskKind};
use crate::simulation::world::{
    ChunkPos, PackedTilePos, TilePos, World, WorldPos, WorldSize,
};

#[test]
#[ignore]
fn layout_report() {
    macro_rules! layout {
        ($ty:ty) => {
            println!(
                "{:<40} size {:>4} B | align {}",
                stringify!($ty),
                size_of::<$ty>(),
                align_of::<$ty>()
            );
        };
    }

    layout!(Chunk);
    layout!(ChunkExtras);
    layout!(TerrainTiles);
    layout!(Heightmap);
    layout!(SparseLayer<WorldObject>);
    layout!(ResourceLayers);
    layout!(HashMap<u8, WorldObject>);
    layout!(TilePos);
    layout!(PackedTilePos);
    layout!(Option<PackedTilePos>);
    layout!(ChunkPos);
    layout!(WorldPos);
    layout!(ObjectKind);
    layout!(BuildingKind);
    layout!(ObjectStage);
    layout!(WorldObject);
    layout!((u8, WorldObject));
    layout!((u8, u16));
    layout!(ItemStack);
    layout!(Crop);
    layout!(Container);
    layout!(HumanMind);
    layout!(SimEntity);
    layout!(Option<Box<HumanMind>>);
    layout!(Task);
    layout!(TaskKind);
    layout!(World);

    let start = std::time::Instant::now();
    let world = crate::simulation::generation::generate_world(WorldSize::new(1024), 12345);
    println!(
        "generated 1024x1024 in {:?}, memory_bytes={}",
        start.elapsed(),
        world.memory_bytes()
    );

    let mut objects = [0usize; 257];
    let mut resources = [0usize; 257];
    let mut nonempty_extras = 0usize;
    let mut terrain_full = 0usize;
    let mut height_full = 0usize;
    for chunk in &world.chunks {
        objects[chunk.objects.len()] += 1;
        let count = chunk.resources().map_or(0, |layers| {
            crate::simulation::ResourceKind::LAYERED
                .iter()
                .filter_map(|kind| layers.layer(*kind))
                .map(SparseLayer::len)
                .sum::<usize>()
        });
        resources[count] += 1;
        terrain_full += usize::from(matches!(chunk.terrain, TerrainTiles::Full(_)));
        height_full += usize::from(matches!(chunk.heights, Heightmap::Full(_)));
        nonempty_extras += usize::from(chunk.extras().is_some());
    }
    println!(
        "chunks={} terrain_full={} heights_full={} extras_some={}",
        world.chunks.len(),
        terrain_full,
        height_full,
        nonempty_extras
    );
    for (n, count) in objects.iter().enumerate().filter(|(_, c)| **c > 0) {
        if n == 0 || n <= 8 || n % 16 == 0 {
            println!("objects[{n}] = {count}");
        }
    }
    for (n, count) in resources.iter().enumerate().filter(|(_, c)| **c > 0) {
        if n == 0 || n <= 8 || n % 16 == 0 {
            println!("resources[{n}] = {count}");
        }
    }
    let _ = nonempty_extras;
}
