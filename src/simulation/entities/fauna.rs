//! Поведение фауны и тик существ в мире: охота, провокации, выпас.

use super::*;
use super::fsm::{is_grass, set_walk_target, stand_up_for_action};
use super::terrain::TerrainView;

/// Ввод захваченного существа на один тик: направление движения контроллера.
/// Мир сам двигает существо и тикает его потребности — app передаёт только
/// намерение игрока.
#[derive(Clone, Copy, Debug)]
pub struct ControlledTick {
    pub actor: u64,
    pub dir: (f32, f32),
}

impl World {
    /// Продвигает поведение существ мира на один тик.
    ///
    /// Метод на `World` нужен, чтобы одновременно взять `entities` мутабельно,
    /// а чанки — только для чтения: существа не меняют рельеф.
    /// `controlled` — существо под ручным управлением: мир сдвигает его по
    /// направлению ввода и тикает общие потребности, а FSM-автоматика и ИИ
    /// его пропускают. `None` — все существа автономны.
    pub fn tick_entities(&mut self, tick: u64, controlled: Option<ControlledTick>) {
        let player_controlled = controlled.map(|control| control.actor);
        if let Some(control) = controlled
            && self.entities.get(control.actor).is_some()
        {
            crate::simulation::actions::step_direction(self, control.actor, control.dir);
        }
        // Буфер умерших переиспользуется между тиками.
        let mut dead = std::mem::take(&mut self.entity_scratch.dead);
        dead.clear();
        {
            let World {
                entities,
                chunks,
                chunks_per_side,
                size,
                seed,
                land_scratch,
                ..
            } = self;
            let terrain = TerrainView {
                chunks,
                chunks_per_side: *chunks_per_side,
                side: size.tiles() as i32,
            };
            entities.update(
                *seed,
                tick,
                &terrain,
                player_controlled,
                land_scratch,
                &mut dead,
            );
        }
        // Смерти от голода: лут на землю, существо из мира (нужен мир, поэтому не внутри `update`).
        for &id in &dead {
            crate::simulation::combat::kill_entity(self, id, tick);
        }
        dead.clear();
        self.entity_scratch.dead = dead;
        // Ответный кусь и убегание волка — после FSM: провокация
        // переопределяет цель обычного поведения.
        self.tick_wolf_provocations(tick);
        // Фауна: охота волков на кроликов, побег и выпас кроликов.
        self.tick_fauna(tick, player_controlled);
        // Автономное поведение людей — после FSM: ИИ выставляет цели,
        // движение исполняется общим кодом на следующем тике.
        self.tick_human_ai(player_controlled, tick);
    }

    /// Поведение животных после общего FSM.
    ///
    /// Снимки позиций волков и кроликов берутся один раз за тик: решения
    /// принимаются по одному состоянию мира, без повторных сканов существ.
    /// Стоимость — O(волки × кролики) в худшем случае; при текущих лимитах
    /// спавна это дешевле, чем отдельные проходы на каждую механику.
    ///
    /// Волк: голодный (ниже `WOLF_SEEK_BELOW`), не спровоцированный и не
    /// лежащий кусает кролика в досягаемости, иначе идёт к мясу (мясо
    /// важнее), иначе — к ближайшему кролику в радиусе поиска.
    /// Кролик: убегает от волка в радиусе `RABBIT_FLEE_RADIUS_TILES`,
    /// иначе при голоде ест траву под собой или идёт к ближайшей траве.
    fn tick_fauna(&mut self, tick: u64, player_controlled: Option<u64>) {
        use crate::simulation::item_entity::{WOLF_MEAT_SEEK_RADIUS, WOLF_SEEK_BELOW};

        let mut fauna = std::mem::take(&mut self.fauna_scratch);
        fauna.rabbits.clear();
        fauna.hungry.clear();
        fauna.rabbit_grid.clear();
        fauna.wolf_grid.clear();
        fauna.meat_grid.clear();
        for entity in self.entities.iter() {
            match entity.kind {
                EntityKind::Rabbit => {
                    fauna.rabbits.push((entity.id, entity.pos));
                    fauna.rabbit_grid.insert(entity.id, entity.pos);
                }
                EntityKind::Wolf => {
                    fauna.wolf_grid.insert(entity.id, entity.pos);
                    // Голодный неспровоцированный волк ищет добычу.
                    if entity.state != EntityState::Lying
                        && entity.provoked_by.is_none()
                        && Some(entity.id) != player_controlled
                        && entity.hunger.value() < WOLF_SEEK_BELOW
                    {
                        fauna.hungry.push(entity.id);
                    }
                }
                EntityKind::Human => {}
            }
        }

        // --- Волки: охота на кроликов и поиск мяса. ---
        if !fauna.hungry.is_empty() {
            for item in self.item_entities.items.iter() {
                if item.stack.kind.is_wolf_food() && item.fly.is_none() {
                    fauna.meat_grid.insert(item.id, item.pos);
                }
            }
            for index in 0..fauna.hungry.len() {
                let wolf_id = fauna.hungry[index];
                let Some(wolf) = self.entities.get(wolf_id) else {
                    continue;
                };
                let pos = wolf.pos;
                let bite_ready = tick >= wolf.next_bite_tick;

                // Ближайший кролик в радиусе охоты (детерминированный выбор).
                let nearest_rabbit = fauna.rabbit_grid.nearest(pos, WOLF_MEAT_SEEK_RADIUS);

                // Добыча в досягаемости — кусь по кулдауну.
                if let Some((rabbit_id, rabbit_pos)) = nearest_rabbit && bite_ready
                    && pos.dist_squared(rabbit_pos) <= WOLF_BITE_REACH_TILES * WOLF_BITE_REACH_TILES
                {
                    let bitten = crate::simulation::combat::wolf_bite_entity(self, wolf_id, rabbit_id, tick);
                    if bitten {
                        // Убитый кролик выбывает из сетки: остальные волки
                        // не должны гнаться за трупом.
                        if self.entities.get(rabbit_id).is_none() {
                            fauna.rabbit_grid.remove(rabbit_id);
                            fauna.rabbits.retain(|(id, _)| *id != rabbit_id);
                        }
                        continue;
                    }
                }

                // Цель: мясо важнее живой добычи, иначе ближайший кролик.
                let target = fauna
                    .meat_grid
                    .nearest(pos, WOLF_MEAT_SEEK_RADIUS)
                    .map(|(_, meat)| meat)
                    .or_else(|| nearest_rabbit.map(|(_, rabbit_pos)| rabbit_pos));
                let Some(target) = target else {
                    continue;
                };
                let Some(wolf) = self.entities.get_mut(wolf_id) else {
                    continue;
                };
                if wolf.state == EntityState::Lying {
                    continue;
                }
                // Цель обновляется каждый тик, но анимация ходьбы не
                // сбрасывается: `state_ticks` не трогаем.
                set_walk_target(wolf, target, 10 * TICKS_PER_SEC as u64);
            }
        }

        // --- Кролики: побег от волков, затем выпас. ---
        let side = self.size.tiles() as f32;
        for index in 0..fauna.rabbits.len() {
            let (rabbit_id, pos) = fauna.rabbits[index];
            if Some(rabbit_id) == player_controlled {
                continue;
            }
            let Some(rabbit) = self.entities.get(rabbit_id) else {
                continue;
            };
            let state = rabbit.state;
            let hunger = rabbit.hunger.value();
            let next_graze_tick = rabbit.next_graze_tick;
            let current_target = rabbit.target;

            // Ближайший волк в радиусе побега.
            let threat = fauna
                .wolf_grid
                .nearest(pos, RABBIT_FLEE_RADIUS_TILES)
                .map(|(_, wolf_pos)| wolf_pos);
            if let Some(wolf_pos) = threat {
                let dx = pos.x - wolf_pos.x;
                let dy = pos.y - wolf_pos.y;
                let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
                let flee = WorldPos {
                    x: (pos.x + dx / len * RABBIT_FLEE_DISTANCE_TILES).clamp(0.0, side),
                    y: (pos.y + dy / len * RABBIT_FLEE_DISTANCE_TILES).clamp(0.0, side)
                };
                let Some(rabbit) = self.entities.get_mut(rabbit_id) else {
                    continue;
                };
                // Лежание → стояние → ходьба: прямой переход запрещён.
                if rabbit.state == EntityState::Lying {
                    stand_up_for_action(rabbit);
                    continue;
                }
                set_walk_target(rabbit, flee, 10 * TICKS_PER_SEC as u64);
                continue;
            }

            if hunger >= RABBIT_GRAZE_BELOW || tick < next_graze_tick {
                continue;
            }

            // На траве — едим, не меняя рельеф. Кулдаун не даёт
            // восстанавливать сытость каждый тик.
            if is_grass(crate::simulation::actions::terrain_at(self, pos)) {
                let Some(rabbit) = self.entities.get_mut(rabbit_id) else {
                    continue;
                };
                rabbit.hunger.eat(RABBIT_GRAZE_AMOUNT);
                rabbit.next_graze_tick = tick + RABBIT_GRAZE_COOLDOWN_TICKS;
                if rabbit.state == EntityState::Walking {
                    rabbit.state = EntityState::Standing;
                    rabbit.state_ticks = 0;
                    rabbit.state_duration = TICKS_PER_SEC as u64;
                    rabbit.target = rabbit.pos;
                    rabbit.stuck_ticks = 0;
                }
                continue;
            }
            // Уже идёт к травяному тайлу — не пересканируем окрестности.
            if state == EntityState::Walking
                && is_grass(crate::simulation::actions::terrain_at(self, current_target))
            {
                continue;
            }

            match self.nearest_grass(pos) {
                Some(target) => {
                    let Some(rabbit) = self.entities.get_mut(rabbit_id) else {
                        continue;
                    };
                    if rabbit.state == EntityState::Lying {
                        stand_up_for_action(rabbit);
                        continue;
                    }
                    set_walk_target(rabbit, target, 10 * TICKS_PER_SEC as u64);
                }
                None => {
                    // Травы рядом нет: не сканируем окрестности каждый тик.
                    let Some(rabbit) = self.entities.get_mut(rabbit_id) else {
                        continue;
                    };
                    rabbit.next_graze_tick = tick + RABBIT_GRASS_RETRY_TICKS;
                }
            }
        }
        // Буферы (вместе с ёмкостью сеток) возвращаются в мир.
        self.fauna_scratch = fauna;
    }

    /// Ближайший травяной тайл в радиусе `RABBIT_GRASS_SEARCH_TILES`.
    /// Обход квадрата вокруг кролика; при равном расстоянии выбирается
    /// меньший `(y, x)` — выбор детерминирован.
    fn nearest_grass(&self, from: WorldPos) -> Option<WorldPos> {
        let side = self.size.tiles() as i32;
        let cx = (from.x.floor() as i32).clamp(0, side - 1);
        let cy = (from.y.floor() as i32).clamp(0, side - 1);
        let radius = RABBIT_GRASS_SEARCH_TILES;
        let mut best: Option<(f32, i32, i32)> = None;
        for y in (cy - radius).max(0)..=(cy + radius).min(side - 1) {
            for x in (cx - radius).max(0)..=(cx + radius).min(side - 1) {
                let tile = TilePos { x, y };
                if !is_grass(Some(self.terrain_kind(tile))) {
                    continue;
                }
                let center = WorldPos::of_tile_center(tile);
                let distance = from.dist_squared(center);
                let better = best.is_none_or(|(best_distance, best_y, best_x)| {
                    distance < best_distance || (distance == best_distance && (y, x) < (best_y, best_x))
                });
                if better {
                    best = Some((distance, y, x));
                }
            }
        }
        best.map(|(_, y, x)| WorldPos::of_tile_center(TilePos { x, y }))
    }

    /// Поведение провоцированного волка: кусает обидчика в досягаемости
    /// (по кулдауну), иначе убегает на `WOLF_FLEE_DISTANCE_TILES` прочь.
    /// Вызывается после FSM — цель и состояние провокации сильнее брожения.
    /// Обидчик мёртв или обида забылась — волк спокоен.
    fn tick_wolf_provocations(&mut self, tick: u64) {
        // Снимки позиций до мутаций: заём сущности не должен мешать
        // менять состояние волка. Буферы переиспользуются между тиками.
        let mut positions = std::mem::take(&mut self.ai_scratch.positions);
        positions.clear();
        positions.extend(self.entities.iter().map(|e| (e.id, e.pos)));
        let mut provoked = std::mem::take(&mut self.ai_scratch.provoked);
        provoked.clear();
        provoked.extend(
            self.entities
                .iter()
                .filter(|e| e.kind == EntityKind::Wolf && e.provoked_by.is_some())
                .map(|e| e.id),
        );
        let mut killed = std::mem::take(&mut self.ai_scratch.killed);
        killed.clear();
        for &id in &provoked {
            let Some(entity) = self.entities.get_mut(id) else {
                continue;
            };
            if tick >= entity.provoked_until_tick {
                // Обида забылась.
                entity.provoked_by = None;
                continue;
            }
            let Some(attacker) = entity.provoked_by else {
                continue;
            };
            let Some(attacker_pos) = positions
                .iter()
                .find(|(aid, _)| *aid == attacker)
                .map(|(_, pos)| *pos)
            else {
                // Обидчика нет в мире (убит/убран) — обида бесполезна.
                entity.provoked_by = None;
                continue;
            };
            let (pos, attacker_pos) = (entity.pos, attacker_pos);
            if pos.dist_squared(attacker_pos) <= WOLF_BITE_REACH_TILES * WOLF_BITE_REACH_TILES {
                // В досягаемости: стоим лицом к обидчику и кусаем по кулдауну.
                if let Some(facing) = screen_facing(attacker_pos.x - pos.x, attacker_pos.y - pos.y) {
                    entity.facing = facing;
                }
                if entity.state != EntityState::Standing {
                    entity.state = EntityState::Standing;
                    entity.state_ticks = 0;
                    entity.state_duration = u64::MAX;
                    entity.target = entity.pos;
                    entity.stuck_ticks = 0;
                }
                if tick >= entity.next_bite_tick {
                    entity.next_bite_tick = tick + WOLF_BITE_COOLDOWN_TICKS;
                    // Обида продлевается, пока волк дерётся.
                    entity.provoked_until_tick = tick + WOLF_PROVOKE_TICKS;
                    let Some(victim) = self.entities.get_mut(attacker) else {
                        continue;
                    };
                    victim.hp = (victim.hp - WOLF_BITE_DAMAGE).max(0.0);
                    if victim.hp <= 0.0 {
                        killed.push(attacker);
                    }
                }
            } else {
                // Убегание: цель — прочь от обидчика на заданное расстояние.
                let dx = pos.x - attacker_pos.x;
                let dy = pos.y - attacker_pos.y;
                let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
                let side = self.size.tiles() as f32;
                let flee = WorldPos {
                    x: (pos.x + dx / len * WOLF_FLEE_DISTANCE_TILES).clamp(0.0, side),
                    y: (pos.y + dy / len * WOLF_FLEE_DISTANCE_TILES).clamp(0.0, side)
                };
                entity.state = EntityState::Walking;
                entity.state_ticks = 0;
                entity.state_duration = 10 * TICKS_PER_SEC as u64;
                entity.target = flee;
                entity.stuck_ticks = 0;
                if let Some(facing) = screen_facing(flee.x - pos.x, flee.y - pos.y) {
                    entity.facing = facing;
                }
            }
        }
        // Обидчик, забитый насмерть: лут и удаление — как в бою.
        for &id in &killed {
            crate::simulation::combat::kill_entity(self, id, tick);
        }
        // Буферы возвращаются в мир с сохранённой ёмкостью.
        positions.clear();
        provoked.clear();
        killed.clear();
        self.ai_scratch.positions = positions;
        self.ai_scratch.provoked = provoked;
        self.ai_scratch.killed = killed;
    }
}
