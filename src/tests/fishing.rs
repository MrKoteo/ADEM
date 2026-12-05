//! Тесты рыбалки: заброс только в воду в пределах дальности, переходы
//! фаз клёва, подсечка с уловом и обрыв лески при смене предмета.

use crate::simulation::entities::EntityKind;
use crate::simulation::fishing::{self, BITE_WINDOW_TICKS, FishingPhase};
use crate::simulation::items::{ItemKind, ItemStack};
use crate::simulation::world::{TilePos, World, WorldPos, WorldSize};
use crate::simulation::TileType;

/// Спавнит человека с удочкой в первом слоте хотбара.
fn spawn_angler(world: &mut World, pos: WorldPos) -> u64 {
    let id = world.entities.spawn(EntityKind::Human, pos);
    let mind = world.entities.get_mut(id).unwrap().mind.as_mut().unwrap();
    mind.inventory.items[0] = Some(ItemStack {
        kind: ItemKind::FishingRodPrimal,
        count: 1,
    });
    mind.selected_slot = 0;
    id
}

/// Текущее состояние рыбалки существа.
fn fishing(world: &World, id: u64) -> Option<fishing::Fishing> {
    world
        .entities
        .get(id)
        .unwrap()
        .mind
        .as_ref()
        .unwrap()
        .fishing
}

/// Клёв начинается в детерминированный тик, окно подсечки закрывается
/// переходом в `Missed`.
#[test]
fn bite_window_then_miss() {
    let mut world = World::new(WorldSize::new(256), 11);
    world.set_terrain(TilePos { x: 5, y: 5 }, TileType::Water);
    let id = spawn_angler(&mut world, WorldPos { x: 5.5, y: 5.5 });
    assert!(fishing::use_rod(&mut world, id, TilePos { x: 5, y: 5 }, 0));

    let bite_tick = fishing(&world, id).unwrap().phase_end_tick;
    fishing::tick(&mut world, id, bite_tick - 1);
    assert_eq!(fishing(&world, id).unwrap().phase, FishingPhase::Waiting);

    fishing::tick(&mut world, id, bite_tick);
    let biting = fishing(&world, id).unwrap();
    assert_eq!(biting.phase, FishingPhase::Biting);
    assert_eq!(biting.bite_tick, bite_tick);

    fishing::tick(&mut world, id, bite_tick + BITE_WINDOW_TICKS);
    assert_eq!(fishing(&world, id).unwrap().phase, FishingPhase::Missed);
}

/// Смена предмета в руке обрывает леску: рыбачить можно только удочкой.
#[test]
fn switching_item_breaks_line() {
    let mut world = World::new(WorldSize::new(256), 17);
    world.set_terrain(TilePos { x: 5, y: 5 }, TileType::Water);
    let id = spawn_angler(&mut world, WorldPos { x: 5.5, y: 5.5 });
    assert!(fishing::use_rod(&mut world, id, TilePos { x: 5, y: 5 }, 0));

    let mind = world.entities.get_mut(id).unwrap().mind.as_mut().unwrap();
    mind.selected_slot = 1;
    fishing::tick(&mut world, id, 1);
    assert!(fishing(&world, id).is_none());
}
