//! Тесты генерации рудных жил и слоёв ресурсов.

use crate::simulation::generation::generate_world;
use crate::simulation::tile::ResourceKind;
use crate::simulation::world::{World, WorldSize};

fn layer_amounts(world: &World, kind: ResourceKind) -> Vec<u16> {
    let mut amounts = Vec::new();
    for chunk in &world.chunks {
        let Some(layers) = chunk.resources() else {
            continue;
        };
        let Some(layer) = layers.layer(kind) else {
            continue;
        };
        amounts.extend(layer.values().copied());
    }
    amounts
}

#[test]
fn generation_places_copper_and_tin_veins_with_falloff() {
    let world = generate_world(WorldSize::new(512), 42);
    for kind in [ResourceKind::Copper, ResourceKind::Tin] {
        let amounts = layer_amounts(&world, kind);
        assert!(!amounts.is_empty(), "жилы {kind:?} не сгенерированы");
        let max = *amounts.iter().max().unwrap();
        let min = *amounts.iter().min().unwrap();
        assert!(max > 5_243, "ядро жилы {kind:?} должно превышать порог 4%");
        assert!(max > min, "у жилы {kind:?} должен быть спад к краям");
        assert!(amounts.iter().all(|&amount| amount > 0));
    }
}

#[test]
fn different_ore_veins_layer_and_sum_saturating() {
    let mut world = World::new(WorldSize::new(256), 1);
    let pos = crate::simulation::TilePos { x: 10, y: 10 };
    world.set_resource(pos, ResourceKind::Copper, 40_000);
    world.set_resource(pos, ResourceKind::Tin, 30_000);
    assert_eq!(world.resource_amount(pos, ResourceKind::Copper), 40_000);
    assert_eq!(world.resource_amount(pos, ResourceKind::Tin), 30_000);

    assert_eq!(world.add_resource(pos, ResourceKind::Copper, 30_000), u16::MAX);
    assert_eq!(world.add_resource(pos, ResourceKind::Tin, 40_000), u16::MAX);
}

#[test]
fn ore_generation_is_deterministic() {
    let a = generate_world(WorldSize::new(256), 7);
    let b = generate_world(WorldSize::new(256), 7);
    assert_eq!(a.chunks, b.chunks);
    assert_eq!(layer_amounts(&a, ResourceKind::Copper), layer_amounts(&b, ResourceKind::Copper));
    assert_eq!(layer_amounts(&a, ResourceKind::Tin), layer_amounts(&b, ResourceKind::Tin));
}
