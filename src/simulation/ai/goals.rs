//! Исполнение целей ИИ: еда, сон, склад, готовка, стройка, охота.

use super::*;
use super::items::*;

impl World {
    pub(super) fn tick_deposit_goal(&mut self, id: u64, tile: crate::simulation::world::TilePos, _tick: u64) {
        let center = WorldPos::of_tile_center(tile);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) > crate::simulation::actions::INTERACT_REACH * crate::simulation::actions::INTERACT_REACH {
            if entity.state != EntityState::Walking {
                self.walk_to(id, center, 20 * TICKS_PER_SEC as u64);
            }
            return;
        }
        let valid = self
            .object_at(tile)
            .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Storage));
        if !valid {
            self.set_goal(id, None);
            return;
        }

        let mut taken: Vec<ItemStack> = Vec::new();
        if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
            for slot in &mut m.inventory.items[..MISC_SLOTS] {
                if let Some(stack) = *slot && should_deposit(stack.kind) {
                    taken.push(stack);
                    *slot = None;
                }
            }
        }

        let mut leftover = Vec::new();
        if let Some(container) = containers::container_at_mut(self, tile) {
            for stack in taken {
                let left = store_stack(container, stack);
                if left > 0 {
                    leftover.push(ItemStack {
                        count: left,
                        ..stack
                    });
                }
            }
        }
        if !leftover.is_empty() && let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
            for stack in leftover {
                let _ = m.inventory.add_stack(stack);
            }
        }
        self.set_goal(id, None);
    }

    pub(super) fn tick_take_food_goal(&mut self, id: u64, tile: crate::simulation::world::TilePos, _tick: u64) {
        let center = WorldPos::of_tile_center(tile);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) > crate::simulation::actions::INTERACT_REACH * crate::simulation::actions::INTERACT_REACH {
            if entity.state != EntityState::Walking {
                self.walk_to(id, center, 20 * TICKS_PER_SEC as u64);
            }
            return;
        }
        let valid = self
            .object_at(tile)
            .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Storage));
        if !valid {
            self.set_goal(id, None);
            return;
        }

        let is_cook = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .is_some_and(|m| m.social_role == SocialRole::Cook);
        let fire = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.known_campfire)
            .map(PackedTilePos::unpack);

        // Повар берёт сырое мясо, остальные — готовую еду. Если нужного
        // нет, берём то, что есть.
        let accept: fn(ItemKind) -> bool = if is_cook { is_raw_meat } else { is_cooked_meat };
        let need = if is_cook { 2 } else { FOOD_TAKE_COUNT };
        let mut taken: Vec<ItemStack> = Vec::new();
        let mut total = 0;
        if let Some(container) = containers::container_at_mut(self, tile) {
            for slot in 0..container.slots.len() {
                if total >= need {
                    break;
                }
                let Some(stack) = container.get(slot) else {
                    continue;
                };
                if !accept(stack.kind) {
                    continue;
                }
                let Some(stack) = container.take(slot) else {
                    continue;
                };
                total += stack.count;
                taken.push(stack);
            }
            if taken.is_empty() && is_cook {
                // Повар согласен на готовую еду, если сырья нет.
                for slot in 0..container.slots.len() {
                    if total >= need {
                        break;
                    }
                    let Some(stack) = container.get(slot) else {
                        continue;
                    };
                    if !is_cooked_meat(stack.kind) {
                        continue;
                    }
                    let Some(stack) = container.take(slot) else {
                        continue;
                    };
                    total += stack.count;
                    taken.push(stack);
                }
            }
        }

        if taken.is_empty() {
            self.set_goal(id, None);
            return;
        }

        let mut gave_raw = false;
        let mut overflow: Vec<ItemStack> = Vec::new();
        if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
            for stack in taken {
                gave_raw |= is_raw_meat(stack.kind);
                let left = m.inventory.add_stack(stack);
                if left > 0 {
                    overflow.push(ItemStack {
                        count: left,
                        ..stack
                    });
                }
            }
        }
        // Не теряем еду, если инвентарь полон: возвращаем остаток на склад.
        if !overflow.is_empty() && let Some(container) = containers::container_at_mut(self, tile) {
            for stack in overflow {
                let left = store_stack(container, stack);
                if left > 0 {
                    let _ = left;
                }
            }
        }
        if gave_raw && let Some(fire) = fire {
            self.set_goal(id, Some(HumanGoal::Cook(fire)));
        } else {
            self.set_goal(id, None);
        }
    }

    pub(super) fn tick_cook_goal(&mut self, id: u64, tile: crate::simulation::world::TilePos, tick: u64) {
        let center = WorldPos::of_tile_center(tile);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) > crate::simulation::actions::INTERACT_REACH * crate::simulation::actions::INTERACT_REACH {
            if entity.state != EntityState::Walking {
                self.walk_to(id, center, 20 * TICKS_PER_SEC as u64);
            }
            return;
        }
        let fire_exists = self
            .object_at(tile)
            .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Campfire));
        if !fire_exists {
            self.set_goal(id, None);
            return;
        }

        // Уже готовится: ждём и забираем результат.
        let cooking = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.cooking.map(|stack| (stack, m.cook_finish_tick)));
        if let Some((stack, finish)) = cooking {
            if tick >= finish  &&  let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.cooking = None;
                m.cook_finish_tick = 0;
                let _ = m.inventory.add_stack(stack);
            }
            return;
        }

        let Some(raw) = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| first_item(&m.inventory, is_raw_meat))
        else {
            self.set_goal(id, None);
            return;
        };
        let Some(recipe) = self.craft_book.cooking_recipe(CrafterKind::Campfire, raw, None) else {
            self.set_goal(id, None);
            return;
        };
        let result = recipe.result;
        let known = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .map_or(KnowledgeSet::new(), |m| m.knowledge);
        if !recipe.knowledge_satisfied(&known, &self.knowledge)
            || !self
                .entities
                .get(id)
                .and_then(|e| e.mind.as_ref())
                .is_some_and(|m| m.inventory.can_fit_stack(result))
        {
            self.set_goal(id, None);
            return;
        }
        let cooked = self
            .entities
            .get_mut(id)
            .and_then(|e| e.mind.as_mut())
            .is_some_and(|m| {
                if !m.inventory.take_items(raw, 1) {
                    return false;
                }
                m.cooking = Some(result);
                m.cook_finish_tick = tick + containers::CAMPFIRE_COOK_TICKS;
                true
            });
        if !cooked {
            self.set_goal(id, None);
        }
    }

    pub(super) fn tick_build_goal(
        &mut self,
        id: u64,
        tile: crate::simulation::world::TilePos,
        kind: BuildingKind,
        _tick: u64,
    ) {
        let center = WorldPos::of_tile_center(tile);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) > crate::simulation::actions::INTERACT_REACH * crate::simulation::actions::INTERACT_REACH {
            if entity.state != EntityState::Walking {
                self.walk_to(id, center, 20 * TICKS_PER_SEC as u64);
            }
            return;
        }
        if !commands::buildable_at(self, tile) {
            self.set_goal(id, None);
            return;
        }
        if kind == BuildingKind::Campfire
            && let Some(existing) = self.nearest_building(tile, BuildingKind::Campfire, SETTLEMENT_SEARCH_TILES)
        {
            // Пока строитель шёл, кто-то уже поставил костёр. Второй
            // костёр в том же поселении не нужен.
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.known_campfire = Some(PackedTilePos::from_tile(existing));
            }
            self.set_goal(id, None);
            return;
        }
        if kind == BuildingKind::Storage
            && let Some(existing) = self.nearest_building(tile, BuildingKind::Storage, SETTLEMENT_SEARCH_TILES)
        {
            // Аналогично складу: одного на поселение достаточно, иначе
            // добыча расползётся по нескольким контейнерам.
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.known_storage = Some(PackedTilePos::from_tile(existing));
            }
            if let Some(settlement) = self.ensure_settlement(id)
                && let Some(settlement) = self.settlements.get_mut(settlement)
            {
                settlement.storage = Some(existing);
            }
            self.set_goal(id, None);
            return;
        }
        if crate::simulation::actions::build(self, id, tile, kind) {
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                match kind {
                    BuildingKind::Campfire => {
                        m.known_campfire = Some(PackedTilePos::from_tile(tile))
                    }
                    BuildingKind::Storage => {
                        m.known_storage = Some(PackedTilePos::from_tile(tile))
                    }
                    _ => {}
                }
            }
            match kind {
                BuildingKind::Campfire => {
                    self.ensure_settlement(id);
                }
                BuildingKind::Storage => {
                    let settlement = self.ensure_settlement(id);
                    self.remember_storage(id, settlement, tile);
                }
                _ => {}
            }
        }
        self.set_goal(id, None);
    }

    pub(super) fn tick_farm_goal(&mut self, id: u64, tile: crate::simulation::world::TilePos, tick: u64) {
        let center = WorldPos::of_tile_center(tile);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) > crate::simulation::actions::INTERACT_REACH * crate::simulation::actions::INTERACT_REACH {
            if entity.state != EntityState::Walking {
                self.walk_to(id, center, 20 * TICKS_PER_SEC as u64);
            }
            return;
        }

        // Спелый урожай собираем.
        if self.crop_at(tile).is_some_and(|crop| crop.is_mature()) {
            let _ = crate::simulation::actions::harvest_crop_at(self, id, tile, tick);
            self.set_goal(id, None);
            return;
        }

        // Грядку засеваем: траву мотыгой сначала в землю, затем землю в пашню.
        let terrain = self.terrain_kind(tile);
        if matches!(
            terrain,
            TileType::Grass | TileType::ForestGrass | TileType::Moss | TileType::Dirt
        ) {
            if !select_item_with_class_in_world(self, id, ToolClass::Hoe) {
                self.set_goal(id, None);
                return;
            }
            let _ = crate::simulation::actions::interact(self, id, tile, tick);
            if self.terrain_kind(tile) == TileType::Dirt {
                let _ = crate::simulation::actions::interact(self, id, tile, tick);
            }
        }
        if self.terrain_kind(tile) == TileType::Farmland
            && self.crop_at(tile).is_none()
            && select_seed_in_world(self, id)
        {
            let _ = crate::simulation::actions::sow(self, id, tile);
        }
        self.set_goal(id, None);
    }

    /// Цель «костёр»: дойти и стоять рядом до утра; погасший/убранный
    /// костёр гасит цель и забывается.
    pub(super) fn tick_campfire_goal(&mut self, id: u64, fire: crate::simulation::world::TilePos, tick: u64) {
        // Костёр исчез (сгорел дотла, убран редактором) — цель недостижима.
        let fire_exists = self
            .object_at(fire)
            .is_some_and(|o| o.kind == ObjectKind::Building(crate::simulation::objects::BuildingKind::Campfire));
        if !fire_exists {
            self.set_goal(id, None);
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut())
                && m.known_campfire.is_some_and(|p| p.unpack() == fire)
            {
                m.known_campfire = None;
            }
            return;
        }
        let center = WorldPos::of_tile_center(fire);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        let near = entity.pos.dist_squared(center) <= CAMPFIRE_ARRIVE_TILES * CAMPFIRE_ARRIVE_TILES;
        if near {
            let (pos, standing) = (entity.pos, entity.state == EntityState::Standing);
            // Стоит у огня до утра: длинное стояние (ИИ обновит утром).
            if !standing {
                let Some(entity) = self.entities.get_mut(id) else {
                    return;
                };
                entity.state = EntityState::Standing;
                entity.state_ticks = 0;
                entity.state_duration = TICKS_PER_SEC as u64;
                entity.target = entity.pos;
                entity.stuck_ticks = 0;
            }
            // Стоя у костра, смотрит на огонь, а не куда пришлось.
            if let Some(facing) = crate::simulation::entities::screen_facing(center.x - pos.x, center.y - pos.y)
                && let Some(entity) = self.entities.get_mut(id)
            {
                entity.facing = facing;
            }
            return;
        }
        // Ещё в пути: поддерживаем ходьбу (FSM мог закончить состояние).
        if entity.state != EntityState::Walking {
            let ticks_left = ticks_until_morning(tick);
            self.walk_to(id, center, ticks_left.max(TICKS_PER_SEC as u64));
        }
    }

    /// Цель "дом"
    pub(super) fn tick_hut_goal(&mut self, id: u64, hut: crate::simulation::world::TilePos, tick: u64) {
        let hut_exists = self
            .object_at(hut)
            .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Hut));
        if !hut_exists {
            self.set_goal(id, None);
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut())
                && m.known_hut.is_some_and(|p| p.unpack() == hut)
            {
                m.known_hut = None;
            }
            return;
        }
        if !self.hut_is_resident(hut, id) && !self.claim_hut(hut, id) {
            self.set_goal(id, None);
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut())
                && m.known_hut.is_some_and(|p| p.unpack() == hut)
            {
                m.known_hut = None;
            }
            return;
        }
        let center = WorldPos::of_tile_center(hut);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) <= HUT_ARRIVE_TILES * HUT_ARRIVE_TILES {
            let resting_awake = entity.state == EntityState::Lying
                && (!entity.sleeping)
                && entity.fatigue.value() > crate::simulation::fatigue::SLEEP_WAKE_FATIGUE
                && entity.hunger.value() >= crate::simulation::fatigue::SLEEP_WAKE_HUNGER;
            if entity.state != EntityState::Lying || resting_awake {
                // Вход и сон до утра.
                crate::simulation::actions::ai_sleep_in_hut(
                    self,
                    id,
                    hut,
                    ticks_until_morning(tick).max(1),
                );
            }
            return;
        }
        if entity.state != EntityState::Walking {
            let ticks_left = ticks_until_morning(tick);
            self.walk_to(id, center, ticks_left.max(TICKS_PER_SEC as u64));
        }
    }

    /// Цель «еда»: дойти до тайла и собрать (яблоня или зрелая культура).
    pub(super) fn tick_food_goal(&mut self, id: u64, tile: crate::simulation::world::TilePos, tick: u64) {
        let center = WorldPos::of_tile_center(tile);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) <= crate::simulation::actions::INTERACT_REACH * crate::simulation::actions::INTERACT_REACH {
            // На месте: сначала плоды, затем культура (порядок не важен —
            // на тайле есть что-то одно). Успех или пусто — цель исполнена,
            // голод сам решит, нужна ли следующая.
            let _ = crate::simulation::actions::harvest_fruit(self, id, tile);
            let _ = crate::simulation::actions::harvest_crop_at(self, id, tile, tick);
            // Собранная/исчезнувшая еда из памяти тоже уходит.
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut())
                && m.known_food.is_some_and(|p| p.unpack() == tile)
            {
                m.known_food = None;
            }
            self.set_goal(id, None);
            return;
        }
        if entity.state != EntityState::Walking {
            self.walk_to(id, center, 20 * TICKS_PER_SEC as u64);
        }
    }

    /// Цель «сбор»: дойти до куста и облупить его (палки в инвентарь,
    /// куст исчезает — он отрастает цепочкой BushGrowth). Куст уже не
    /// куст — цель исполнена или отменена.
    pub(super) fn tick_gather_goal(&mut self, id: u64, tile: crate::simulation::world::TilePos, tick: u64) {
        let center = WorldPos::of_tile_center(tile);
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(center) <= crate::simulation::actions::INTERACT_REACH * crate::simulation::actions::INTERACT_REACH {
            let object = self.object_at(tile).map(|o| o.kind);
            match object {
                Some(kind) if kind.is_bush() => {
                    let _ = crate::simulation::actions::interact(self, id, tile, tick);
                }
                Some(ObjectKind::Rock) => {
                    // Камень можно добыть палкой/камнем или киркой.
                    if !select_item_kind_in_world(self, id, ItemKind::Stick) {
                        let _ = select_item_kind_in_world(self, id, ItemKind::Rock);
                    }
                    let _ = crate::simulation::actions::interact(self, id, tile, tick);
                }
                None if matches!(
                    self.terrain_kind(tile),
                    TileType::Grass | TileType::ForestGrass
                ) => {
                    // Для травы нужен пустой слот, нож или уже собранная
                    // трава; после камня в руке может остаться палка.
                    deselect_item_in_world(self, id);
                    let _ = crate::simulation::actions::interact(self, id, tile, tick);
                }
                _ => {}
            }
            self.set_goal(id, None);
            return;
        }
        if entity.state != EntityState::Walking {
            self.walk_to(id, center, 20 * TICKS_PER_SEC as u64);
        }
    }

    /// Цель «охота»: догнать животное и бить, пока не падёт. Мясо падает
    /// на землю и подбирается автоподбором.
    pub(super) fn tick_hunt_goal(&mut self, id: u64, victim: u64, tick: u64) {
        let Some(victim_pos) = self.entities.get(victim).map(|e| e.pos) else {
            // Жертва мертва или убрана — охота окончена.
            self.set_goal(id, None);
            return;
        };
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.pos.dist_squared(victim_pos) <= HUNT_ATTACK_TILES * HUNT_ATTACK_TILES {
            combat::attack_entity(self, id, victim, tick);
            return;
        }
        if entity.state != EntityState::Walking {
            self.walk_to(id, victim_pos, 30 * TICKS_PER_SEC as u64);
        } else {
            // Жертва движется: обновляем точку пути, чтобы не бегать по
            // старым координатам.
            let Some(entity) = self.entities.get_mut(id) else {
                return;
            };
            entity.target = victim_pos;
        }
    }
}
