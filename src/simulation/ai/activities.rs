//! Выбор общей и ролевой активности, крафт инструментов.

use super::*;
use super::items::*;

impl World {
    /// Дневные занятия свободного человека (без цели): пополнить запас еды
    /// впрок, собрать палки с куста или осмотреться. Один бросок RNG на
    /// «обдумывании» — детерминировано от (seed, id, тик). Остальное время
    /// человек стоит или бродит (общее брожение ИИ).
    /// Общие задачи поселения, не зависящие от роли. Возвращает true,
    /// если цель поставлена.
    pub(super) fn pick_shared_activity(&mut self, id: u64, _tick: u64) -> bool {
        let Some((hunger, role, has_raw, has_cooked, fire)) = self.entities.get(id).and_then(|e| {
            e.mind.as_ref().map(|m| {
                (
                    e.hunger.value(),
                    m.social_role,
                    inventory_has_raw_meat(&m.inventory),
                    m.inventory
                        .items
                        .iter()
                        .flatten()
                        .any(|stack| is_cooked_meat(stack.kind)),
                    m.known_campfire.map(PackedTilePos::unpack),
                )
            })
        }) else {
            return false;
        };
        // Голодный сначала ищет готовую еду на складе.
        if hunger < EAT_WHEN_BELOW
            && self.storage_has(id, is_cooked_meat)
            && let Some(storage) = self.known_storage(id)
        {
            self.set_goal(id, Some(HumanGoal::TakeFood(storage)));
            return true;
        }

        // Сырое мясо: повар готовит сам, остальные несут на склад, если
        // он есть (иначе — готовят на костре, как умеют).
        if has_raw {
            let storage = self.known_storage(id);
            let cook_here = role == SocialRole::Cook || storage.is_none();
            if cook_here && let Some(fire) = fire {
                self.set_goal(id, Some(HumanGoal::Cook(fire)));
                return true;
            }
            if let Some(storage) = storage {
                self.set_goal(id, Some(HumanGoal::Deposit(storage)));
                return true;
            }
            if let Some(fire) = fire {
                self.set_goal(id, Some(HumanGoal::Cook(fire)));
                return true;
            }
        }

        // Готовую еду повар (и любой сытый человек) относит на склад,
        // чтобы её могли взять другие. Голодный сначала ест сам.
        if has_cooked
            && hunger >= EAT_WHEN_BELOW
            && let Some(storage) = self.known_storage(id)
        {
            self.set_goal(id, Some(HumanGoal::Deposit(storage)));
            return true;
        }

        // Повар без сырья идёт за ним на склад.
        if role == SocialRole::Cook
            && self.storage_has(id, is_raw_meat)
            && let Some(storage) = self.known_storage(id)
        {
            self.set_goal(id, Some(HumanGoal::TakeFood(storage)));
            return true;
        }

        false
    }

    /// Поведение по назначенной социальной роли.
    pub(super) fn pick_role_activity(&mut self, id: u64, role: SocialRole, _tick: u64) -> bool {
        match role {
            SocialRole::Hunter => {
                if let Some(goal) = self.known_food_goal(id) {
                    self.set_goal(id, Some(goal));
                    return true;
                }
                if let Some(bush) = self.nearest_bush(id) {
                    self.set_goal(id, Some(HumanGoal::Gather(bush)));
                    return true;
                }
            }
            SocialRole::Gatherer => {
                if let Some(tile) = self.nearest_gather_target(id) {
                    self.set_goal(id, Some(HumanGoal::Gather(tile)));
                    return true;
                }
            }
            SocialRole::Builder => {
                let mut fire = self.known_campfire(id);
                // Один костёр на поселение: прежде чем строить новый,
                // осматриваем радиус поселения (2 чанка) и принимаем
                // найденный костёр как общий.
                if fire.is_none() && let Some(entity) = self.entities.get(id) {
                    let tile = crate::simulation::world::TilePos {
                        x: entity.pos.x.floor() as i32,
                        y: entity.pos.y.floor() as i32,
                    };
                    if let Some(existing) = self.nearest_building(tile, BuildingKind::Campfire, SETTLEMENT_SEARCH_TILES) {
                        if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                            m.known_campfire = Some(PackedTilePos::from_tile(existing));
                        }
                        fire = Some(existing);
                    }
                }
                let sticks = self
                    .entities
                    .get(id)
                    .and_then(|e| e.mind.as_ref())
                    .map_or(0, |m| m.inventory.count_of(ItemKind::Stick));

                if fire.is_none() {
                    if sticks >= 16
                        && let Some(entity) = self.entities.get(id)
                        && let Some(spot) = self.find_build_spot(entity.pos, 5, BuildingKind::Campfire)
                    {
                        self.set_goal(id, Some(HumanGoal::Build(spot, BuildingKind::Campfire)));
                        return true;
                    }
                } else if !self.storage_has_any(id)
                    && let Some(fire) = fire
                    && sticks >= 32
                    && let Some(spot) = self.find_build_spot_near(fire, 6, BuildingKind::Storage)
                {
                    self.set_goal(id, Some(HumanGoal::Build(spot, BuildingKind::Storage)));
                    return true;
                }
                if let Some(bush) = self.nearest_bush(id) {
                    self.set_goal(id, Some(HumanGoal::Gather(bush)));
                    return true;
                }
            }
            SocialRole::Farmer => {
                if self.has_tool_class(id, ToolClass::Hoe)
                    && let Some(grass) = self.nearest_farm_tile(id)
                {
                    self.set_goal(id, Some(HumanGoal::Farm(grass)));
                    return true;
                }
                if let Some(goal) = self.known_food_goal(id) {
                    self.set_goal(id, Some(goal));
                    return true;
                }
                if let Some(bush) = self.nearest_bush(id) {
                    self.set_goal(id, Some(HumanGoal::Gather(bush)));
                    return true;
                }
            }
            SocialRole::Cook => {
                let fire = self.known_campfire(id);
                let has_raw = self
                    .entities
                    .get(id)
                    .and_then(|e| e.mind.as_ref())
                    .is_some_and(|m| inventory_has_raw_meat(&m.inventory));
                if has_raw && let Some(fire) = fire {
                    self.set_goal(id, Some(HumanGoal::Cook(fire)));
                    return true;
                }
                if self.storage_has(id, is_raw_meat) && let Some(storage) = self.known_storage(id) {
                    self.set_goal(id, Some(HumanGoal::TakeFood(storage)));
                    return true;
                }
                if let Some(goal) = self.known_food_goal(id) {
                    self.set_goal(id, Some(goal));
                    return true;
                }
            }
            SocialRole::Unassigned => {}
        }
        false
    }

    /// Максимум один инструмент каждого класса: если нужного класса нет,
    /// пытается сделать его из подручных материалов. Если не хватает
    /// сырья — ставит цель на ближайший ресурс.
    /// Возвращает true, если человек уже занят крафтом/добычей для него.
    pub(super) fn try_craft_needed_tool(&mut self, id: u64, tick: u64) -> bool {
        let Some(role) = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .map(|m| m.social_role)
        else {
            return false;
        };
        let Some(class) = tool_for_role(role) else {
            return false;
        };
        let Some((known, mut inventory)) = self.entities.get(id).and_then(|e| {
            e.mind.as_ref().map(|m| (m.knowledge, m.inventory))
        }) else {
            return false;
        };
        // Максимум один инструмент каждого класса. Если инструмент уже есть,
        // ищем рецепт лучше (камень → медь) и выбрасываем старый.
        let current = inventory
            .items
            .iter()
            .flatten()
            .filter(|stack| stack.kind.tool_class() == Some(class))
            .map(|stack| stack.kind)
            .max_by_key(|kind| *kind as u8);

        let book = &self.craft_book;
        let catalog = &self.knowledge;
        let recipe = book
            .recipes_for(CrafterKind::Manual)
            .filter(|recipe| {
                recipe.result.kind.tool_class() == Some(class)
                    && recipe.tools.is_empty()
                    && recipe.knowledge_satisfied(&known, catalog)
                    && current.is_none_or(|old| recipe.result.kind as u8 > old as u8)
            })
            .max_by_key(|recipe| recipe.result.kind as u8);
        let Some(recipe) = recipe else {
            return false;
        };
        let (crafted_ok, crafted) = plan_craft(book, catalog, &known, &mut inventory, recipe, 0);
        if crafted_ok {
            let old_kind = current.filter(|old| *old != recipe.result.kind);
            let mut discarded = None;
            if let Some(old) = old_kind {
                let count = inventory.count_of(old);
                if count > 0 && inventory.take_items(old, count) {
                    discarded = Some(ItemStack::new(old, count));
                }
            }
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.inventory = inventory;
                select_item_with_class(&mut m.inventory, &mut m.selected_slot, class);
            }
            crate::simulation::actions::add_craft_fatigue(self, id, crafted);
            if let Some(stack) = discarded
                && let Some(entity) = self.entities.get(id)
            {
                // Старый инструмент выбрасываем, но с большим кулдауном
                // подбора: он не должен тут же вернуться в инвентарь.
                self.item_entities
                    .drop_stack_delayed(self.seed, entity.pos, stack, tick, 20000);
            }
            return false;
        }

        // Не хватает базового ресурса — идём добывать ближайший.
        if let Some(missing) = missing_material(book, catalog, &known, &inventory, recipe, 0)
            && let Some(tile) = self.gather_target_for(id, missing)
        {
            self.set_goal(id, Some(HumanGoal::Gather(tile)));
            return true;
        }
        false
    }
}
