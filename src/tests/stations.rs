//! Общие правила станций с сеткой крафта: сетка возвращается один раз и
//! очищается до любых ранних выходов, поэтому возмещение не зацикливается.

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::World as EcsWorld;

use crate::app::state::{CommandQueueRes, GameState};
use crate::simulation::crafts::CraftBook;
use crate::simulation::dirty::DirtyTiles;
use crate::simulation::entities::EntityKind;
use crate::simulation::items::{ItemKind, ItemStack, MAX_STACK, MISC_SLOTS};
use crate::simulation::scheduler::Scheduler;
use crate::simulation::world::{TilePos, World, WorldPos, WorldSize};
use crate::ui::inventory::{CraftingUi, InventoryUi, reset_crafting_on_close};
use crate::ui::stations::StationUi;

#[test]
fn closing_crafting_window_refunds_grid_once() {
    let mut world = World::new(WorldSize::new(64), 7);
    let pos = TilePos { x: 10, y: 10 };
    let actor = world
        .entities
        .spawn(EntityKind::Human, WorldPos::of_tile_center(pos));
    {
        let mind = world
            .entities
            .get_mut(actor)
            .and_then(|entity| entity.mind.as_deref_mut())
            .unwrap();
        for slot in mind.inventory.items.iter_mut().take(MISC_SLOTS) {
            *slot = Some(ItemStack::new(ItemKind::Rock, MAX_STACK));
        }
    }
    let mut state = GameState::default();
    state.set_controlled(Some(actor));
    state.world = Some(world);

    let mut craft = CraftingUi::default();
    craft.slots[0] = Some(ItemStack::new(ItemKind::Stick, 5));

    let mut ecs = EcsWorld::new();
    ecs.insert_resource(state);
    ecs.insert_resource(InventoryUi::default());
    ecs.insert_resource(StationUi::default());
    ecs.insert_resource(craft);
    ecs.insert_resource(CommandQueueRes::default());

    ecs.run_system_once(reset_crafting_on_close).unwrap();
    assert!(ecs
        .resource::<CraftingUi>()
        .slots
        .iter()
        .all(Option::is_none));
    let mut queue = std::mem::take(&mut ecs.resource_mut::<CommandQueueRes>().0);
    let mut dirty = DirtyTiles::default();
    let mut sched = Scheduler::default();
    {
        let mut state = ecs.resource_mut::<GameState>();
        let world = state.world.as_mut().unwrap();
        assert_eq!(
            queue.apply_all(
                world,
                Some(actor),
                &mut dirty,
                &mut sched,
                0,
                &CraftBook::default(),
            ),
            1
        );
        assert_eq!(world.item_entities.len(), 1);
        assert_eq!(world.item_entities.items[0].stack.kind, ItemKind::Stick);
        assert_eq!(world.item_entities.items[0].stack.count, 5);
    }

    // Повторный кадр с закрытым окном не создаёт новых возвратов.
    ecs.run_system_once(reset_crafting_on_close).unwrap();
    let mut again = std::mem::take(&mut ecs.resource_mut::<CommandQueueRes>().0);
    let mut state = ecs.resource_mut::<GameState>();
    let world = state.world.as_mut().unwrap();
    assert_eq!(
        again.apply_all(
            world,
            Some(actor),
            &mut dirty,
            &mut sched,
            1,
            &CraftBook::default(),
        ),
        0,
        "повторное возмещение не запускается"
    );
    assert_eq!(world.item_entities.len(), 1);
}
