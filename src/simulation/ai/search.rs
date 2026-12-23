//! Поиск целей и мест для ИИ: еда, костёр, дом, склад, постройка.

use super::*;


impl World {
    pub(super) fn nearest_gather_target(&self, id: u64) -> Option<crate::simulation::world::TilePos> {
        self.nearest_bush(id)
            .or_else(|| self.nearest_object_kind(id, ObjectKind::Rock))
            .or_else(|| self.nearest_grass_tile(id))
    }

    pub(super) fn gather_target_for(&self, id: u64, item: ItemKind) -> Option<crate::simulation::world::TilePos> {
        match item {
            ItemKind::Stick => self.nearest_bush(id),
            ItemKind::Rock => self.nearest_object_kind(id, ObjectKind::Rock),
            ItemKind::GrassBunch | ItemKind::PlantFiber => self.nearest_grass_tile(id),
            _ => None,
        }
    }

    pub(super) fn nearest_object_kind(
        &self,
        id: u64,
        kind: ObjectKind,
    ) -> Option<crate::simulation::world::TilePos> {
        let origin = self.entities.get(id)?.pos;
        let center = crate::simulation::world::TilePos {
            x: origin.x.floor() as i32,
            y: origin.y.floor() as i32,
        };
        self.nearest_object(center, FOOD_SEARCH_TILES as i32, kind, |pos| {
            path_water_crossings(self, origin, WorldPos::of_tile_center(pos)) <= MAX_WATER_CROSSINGS
        })
    }

    pub(super) fn nearest_grass_tile(&self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let origin = self.entities.get(id)?.pos;
        self.nearest_tile(origin, FOOD_SEARCH_TILES as i32, |world, pos| {
            (world.terrain_kind(pos) == TileType::Grass
            || world.terrain_kind(pos) == TileType::ForestGrass)
            && world.object_at(pos).is_none()
            && world.crop_at(pos).is_none()
        })
    }

    pub(super) fn nearest_farm_tile(&self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let origin = self.entities.get(id)?.pos;
        self.nearest_tile(origin, FOOD_SEARCH_TILES as i32, |world, pos| {
            if let Some(crop) = world.crop_at(pos) {
                return crop.is_mature();
            }
            (world.terrain_kind(pos) == TileType::Grass
            || world.terrain_kind(pos) == TileType::Farmland)
            && world.object_at(pos).is_none()
            && world.item_at(pos).is_none()
        })
    }

    pub(super) fn nearest_tile(
        &self,
        origin: crate::simulation::world::WorldPos,
        radius: i32,
        mut accept: impl FnMut(&World, crate::simulation::world::TilePos) -> bool,
    ) -> Option<crate::simulation::world::TilePos> {
        let size = self.size.tiles() as i32;
        let tx0 = (origin.x.floor() as i32).clamp(0, size - 1);
        let ty0 = (origin.y.floor() as i32).clamp(0, size - 1);
        let x0 = (tx0 - radius).max(0);
        let y0 = (ty0 - radius).max(0);
        let x1 = (tx0 + radius).min(size - 1);
        let y1 = (ty0 + radius).min(size - 1);
        let mut best: Option<(f32, crate::simulation::world::TilePos)> = None;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let pos = crate::simulation::world::TilePos { x: tx, y: ty };
                if !accept(self, pos) {
                    continue;
                }
                if path_water_crossings(self, origin, WorldPos::of_tile_center(pos)) > MAX_WATER_CROSSINGS {
                    continue;
                }
                let dist = origin.dist_squared(WorldPos::of_tile_center(pos));
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, pos));
                }
            }
        }
        best.map(|(_, pos)| pos)
    }

    pub(super) fn known_storage(&mut self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let settlement = self.ensure_settlement(id);
        if let Some(settlement) = settlement
            && let Some(storage) = self.settlements.get(settlement).and_then(|s| s.storage)
            && self
                .object_at(storage)
                .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Storage))
        {
            return Some(storage);
        }
        let remembered = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.known_storage)
            .map(PackedTilePos::unpack);
        if let Some(storage) = remembered
            && self
                .object_at(storage)
                .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Storage))
        {
            self.remember_storage(id, settlement, storage);
            return Some(storage);
        }

        let center = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.known_campfire)
            .map(PackedTilePos::unpack)
            .or_else(|| self.entities.get(id).map(|e| {
                crate::simulation::world::TilePos {
                    x: e.pos.x.floor() as i32,
                    y: e.pos.y.floor() as i32,
                }
            }))?;
        let found = self.nearest_building(center, BuildingKind::Storage, STORAGE_SEARCH_TILES);
        if let Some(storage) = found {
            self.remember_storage(id, settlement, storage);
        }
        found
    }

    pub(super) fn remember_storage(&mut self, id: u64, settlement: Option<u64>, storage: crate::simulation::world::TilePos) {
        if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
            m.known_storage = Some(PackedTilePos::from_tile(storage));
        }
        if let Some(settlement) = settlement
            && let Some(settlement) = self.settlements.get_mut(settlement)
        {
            settlement.storage = Some(storage);
        }
    }

    pub(super) fn nearest_building(
        &self,
        center: crate::simulation::world::TilePos,
        kind: BuildingKind,
        radius: i32,
    ) -> Option<crate::simulation::world::TilePos> {
        self.nearest_object(center, radius, ObjectKind::Building(kind), |_| true)
    }

    pub(super) fn storage_has_any(&mut self, id: u64) -> bool {
        let Some(tile) = self.known_storage(id) else {
            return false;
        };
        containers::container_at(self, tile)
            .is_some_and(|container| container.slots.iter().any(Option::is_some))
    }

    pub(super) fn storage_has(&mut self, id: u64, accept: fn(ItemKind) -> bool) -> bool {
        let Some(tile) = self.known_storage(id) else {
            return false;
        };
        containers::container_at(self, tile).is_some_and(|container| {
            container
                .slots
                .iter()
                .flatten()
                .any(|stack| accept(stack.kind))
        })
    }

    pub(super) fn find_build_spot(
        &self,
        origin: WorldPos,
        radius: i32,
        kind: BuildingKind,
    ) -> Option<crate::simulation::world::TilePos> {
        let center = crate::simulation::world::TilePos {
            x: origin.x.floor() as i32,
            y: origin.y.floor() as i32,
        };
        self.find_build_spot_near(center, radius, kind)
    }

    pub(super) fn find_build_spot_near(
        &self,
        center: crate::simulation::world::TilePos,
        radius: i32,
        _kind: BuildingKind,
    ) -> Option<crate::simulation::world::TilePos> {
        for r in 1..=radius {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let pos = crate::simulation::world::TilePos {
                        x: center.x + dx,
                        y: center.y + dy,
                    };
                    if commands::buildable_at(self, pos) {
                        return Some(pos);
                    }
                }
            }
        }
        None
    }

    /// Известный костёр: проверяет память человека (`known_campfire`),
    /// при неактуальности (костёр убран) забывает её и делает малый скан
    /// окрестностей — найдя, запоминает. Логика «ходить и искать»:
    /// бродящий человек время от времени сканирует новый квадрат и
    /// пополняет память, вместо дальних сканов каждый тик.
    pub(super) fn known_campfire(&mut self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let remembered = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.known_campfire)
            .map(PackedTilePos::unpack);
        if let Some(fire) = remembered {
            let valid = self.object_at(fire)
                .is_some_and(|o| o.kind == ObjectKind::Building(crate::simulation::objects::BuildingKind::Campfire));
            if valid {
                return Some(fire);
            }
            // Запомненное устарело — забыть.
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.known_campfire = None;
            }
        }
        let found = self.nearest_campfire(id);
        if let Some(fire) = found
            && let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut())
        {
            m.known_campfire = Some(PackedTilePos::from_tile(fire));
        }
        found
    }

    pub(super) fn known_hut(&mut self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let remembered = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.known_hut)
            .map(PackedTilePos::unpack);
        if let Some(hut) = remembered {
            let valid = self
                .object_at(hut)
                .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Hut));
            let usable = valid && (self.hut_is_resident(hut, id)
                 || (self.hut_has_space(hut) && self.claim_hut(hut, id)));
            if usable {
                return Some(hut);
            }
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.known_hut = None;
            }
        }
        // Своя заявка важнее ближайшего свободного шалаша: дом остаётся
        // своим после выхода и загрузки (память `known_hut` transient).
        let owned = self
            .hut_claims
            .iter()
            .find(|&(pos, claim)| {
                claim.is_resident(id)
                    && self
                        .object_at(*pos)
                        .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Hut))
            })
            .map(|(&pos, _)| pos);
        if let Some(hut) = owned {
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.known_hut = Some(PackedTilePos::from_tile(hut));
            }
            return Some(hut);
        }
        let origin = self.entities.get(id)?.pos;
        let center = crate::simulation::world::TilePos {
            x: origin.x.floor() as i32,
            y: origin.y.floor() as i32,
        };
        let found = self.nearest_object(
            center,
            HUT_SEARCH_TILES as i32,
            ObjectKind::Building(BuildingKind::Hut),
            |pos| self.hut_has_space(pos),
        );
        let hut = found?;
        if !self.claim_hut(hut, id) {
            return None;
        }
        if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
            m.known_hut = Some(PackedTilePos::from_tile(hut));
        }
        Some(hut)
    }

    /// Цель-еда по памяти (`known_food`): неактуальная (собрана, съедена
    /// кем-то) забывается; малый скан окрестностей пополняет память.
    /// В remembered-еде нет — пробует охоту: ближайший волк в радиусе.
    pub(super) fn known_food_goal(&mut self, id: u64) -> Option<HumanGoal> {
        let remembered = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.known_food)
            .map(PackedTilePos::unpack);
        if let Some(tile) = remembered {
            if self.food_still_there(tile) {
                return Some(HumanGoal::Food(tile));
            }
            // Запомненное устарело — забыть.
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.known_food = None;
            }
        }
        if let Some(tile) = self.nearest_food_tile(id) {
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.known_food = Some(PackedTilePos::from_tile(tile));
            }
            return Some(HumanGoal::Food(tile));
        }
        self.find_hunt_goal(id)
    }

    /// Еда ли ещё на тайле: плоды (яблоня, вишнёвый куст) или зрелая культура.
    pub(super) fn food_still_there(&self, tile: crate::simulation::world::TilePos) -> bool {
        match self.object_at(tile) {
            Some(obj) => obj.fruit_yield().is_some(),
            None => self.crop_at(tile).is_some_and(|crop| crop.is_mature()),
        }
    }

    /// Охота: ближайший волк в радиусе поиска еды.
    pub(super) fn find_hunt_goal(&mut self, id: u64) -> Option<HumanGoal> {
        let origin = self.entities.get(id)?.pos;
        let mut best: Option<(f32, u64)> = None;
        for entity in self.entities.iter() {
            if entity.kind != EntityKind::Wolf {
                continue;
            }
            let dist = origin.dist_squared(entity.pos);
            if dist <= FOOD_SEARCH_TILES * FOOD_SEARCH_TILES
                && best.is_none_or(|(d, _)| dist < d)
            {
                best = Some((dist, entity.id));
            }
        }
        best.map(|(_, victim)| HumanGoal::Hunt(victim))
    }

    /// Ближайший костёр в радиусе `CAMPFIRE_SEARCH_TILES` от человека.
    /// Скан идёт по чанкам в квадрате радиуса — только на «обдумывании».
    pub(super) fn nearest_campfire(&self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let origin = self.entities.get(id)?.pos;
        let center = crate::simulation::world::TilePos {
            x: origin.x.floor() as i32,
            y: origin.y.floor() as i32,
        };
        self.nearest_object(
            center,
            CAMPFIRE_SEARCH_TILES as i32,
            ObjectKind::Building(BuildingKind::Campfire),
            |_| true,
        )
    }

    /// Цель-еда по памяти: см. `known_food_goal`. Старый скан-выбор
    /// заменён памятью с малым сканом окрестностей.
    /// Ближайший тайл с готовой едой: плоды (яблоня, вишнёвый куст) или
    /// зрелая культура. Скан по чанкам квадрата радиуса `FOOD_SEARCH_TILES`.
    pub(super) fn nearest_food_tile(&self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let origin = self.entities.get(id)?.pos;
        let radius = FOOD_SEARCH_TILES as i32;
        let size = self.size.tiles() as i32;
        let tx0 = (origin.x.floor() as i32).clamp(0, size - 1);
        let ty0 = (origin.y.floor() as i32).clamp(0, size - 1);
        let x0 = (tx0 - radius).max(0);
        let y0 = (ty0 - radius).max(0);
        let x1 = (tx0 + radius).min(size - 1);
        let y1 = (ty0 + radius).min(size - 1);

        let mut best: Option<(f32, crate::simulation::world::TilePos)> = None;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let pos = crate::simulation::world::TilePos { x: tx, y: ty };
                let food = match self.object_at(pos) {
                    Some(obj) => obj.fruit_yield().is_some(),
                    None => self.crop_at(pos).is_some_and(|crop| crop.is_mature()),
                };
                if !food {
                    continue;
                }
                // Еда за озером по прямой не рассматривается: человек в
                // брожении туда не идёт (узкая река — можно).
                if path_water_crossings(self, origin, WorldPos::of_tile_center(pos)) > MAX_WATER_CROSSINGS {
                    continue;
                }
                let dist = origin.dist_squared(WorldPos::of_tile_center(pos));
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, pos));
                }
            }
        }
        best.map(|(_, pos)| pos)
    }

    /// Ближайший куст (палки) в радиусе поиска еды. Куст и вишнёвый куст —
    /// разные виды, поэтому берём ближайший из двух индексов.
    pub(super) fn nearest_bush(&self, id: u64) -> Option<crate::simulation::world::TilePos> {
        let origin = self.entities.get(id)?.pos;
        let center = crate::simulation::world::TilePos {
            x: origin.x.floor() as i32,
            y: origin.y.floor() as i32,
        };
        let radius = FOOD_SEARCH_TILES as i32;
        let mut best: Option<(f32, crate::simulation::world::TilePos)> = None;
        for kind in [ObjectKind::Bush, ObjectKind::CherryBush] {
            let found = self.nearest_object(center, radius, kind, |pos| {
                path_water_crossings(self, origin, WorldPos::of_tile_center(pos)) <= MAX_WATER_CROSSINGS
            });
            if let Some(pos) = found {
                let dist = origin.dist_squared(WorldPos::of_tile_center(pos));
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, pos));
                }
            }
        }
        best.map(|(_, pos)| pos)
    }
}

/// Число проб воды на прямой «от—до» (8 проб по отрезку). Для выбора
/// целей брожения и добычи: озеро на пути — повод искать цель с другой
/// стороны или подождать.
pub(super) fn path_water_crossings(world: &World, from: WorldPos, to: WorldPos) -> usize {
    const SAMPLES: usize = 8;
    let mut crossings = 0;
    for step in 1..=SAMPLES {
        let t = step as f32 / SAMPLES as f32;
        let point = WorldPos {
            x: from.x + (to.x - from.x) * t,
            y: from.y + (to.y - from.y) * t,
        };
        if crate::simulation::actions::terrain_at(world, point).is_some_and(|kind| kind.is_water()) {
            crossings += 1;
        }
    }
    crossings
}
