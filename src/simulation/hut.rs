//! Жильё: заявки жителей на спальные места в шалашах.

use super::entities::HumanGoal;
use super::objects::{BuildingKind, ObjectKind};
use super::world::{TilePos, World};

/// Сколько жителей вмещает один шалаш.
pub const HUT_CAPACITY: usize = 2;

/// Заявка на ночлег в шалаше: id жильцов (0 — свободное место).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HutClaim {
    pub residents: [u64; HUT_CAPACITY],
}

impl World {
    /// Шалаш снесён/разрушен: жильцы теряют дом и на ближайшем обдумывании ищут новый.
    pub(super) fn release_hut_residents(&mut self, pos: TilePos) {
        let Some(claim) = self.hut_claims.remove(&pos) else {
            return;
        };
        for id in claim.residents.into_iter().filter(|&id| id != 0) {
            let Some(entity) = self.entities.get_mut(id) else {
                continue;
            };
            if entity.sleeping {
                entity.wake();
                entity.state = super::entities::EntityState::Standing;
                entity.state_ticks = 0;
                entity.state_duration = super::time::TICKS_PER_SEC as u64;
                entity.target = entity.pos;
            }
            let Some(mind) = entity.mind.as_mut() else {
                continue;
            };
            if mind.known_hut.is_some_and(|hut| hut.unpack() == pos) {
                mind.known_hut = None;
            }
            if mind.goal == Some(HumanGoal::Hut(pos)) {
                mind.goal = None;
            }
            mind.next_think_tick = 0;
        }
    }

    #[cfg(test)]
    pub fn hut_claim(&self, pos: TilePos) -> Option<&HutClaim> {
        self.hut_claims.get(&pos)
    }

    /// Заявленные жители шалаша (0 — свободное место).
    pub fn hut_residents(&self, pos: TilePos) -> [u64; HUT_CAPACITY] {
        self.hut_claims
            .get(&pos)
            .map_or([0; HUT_CAPACITY], |claim| claim.residents)
    }

    pub fn hut_has_space(&self, pos: TilePos) -> bool {
        self.hut_claims.get(&pos).is_none_or(HutClaim::has_space)
    }

    pub fn hut_is_resident(&self, pos: TilePos, id: u64) -> bool {
        self.hut_claims
            .get(&pos)
            .is_some_and(|claim| claim.is_resident(id))
    }

    /// Привязывает человека к шалашу. Один человек живёт не больше чем в
    /// одном шалаше: переезд освобождает прежнее место, но только если в
    /// новом есть свободная заявка (полный шалаш не выселяет из старого).
    pub fn claim_hut(&mut self, pos: TilePos, id: u64) -> bool {
        if id == 0
            || !self
                .object_at(pos)
                .is_some_and(|obj| obj.kind == ObjectKind::Building(BuildingKind::Hut))
        {
            return false;
        }
        if self
            .hut_claims
            .get(&pos)
            .is_some_and(|claim| claim.is_resident(id))
        {
            return true;
        }
        if !self.hut_has_space(pos) {
            return false;
        }
        self.release_hut_claims(id);
        self.hut_claims.entry(pos).or_default().add(id)
    }

    /// Снимает все заявки на жильё (смерть жителя, удаление из мира).
    pub fn release_hut_claims(&mut self, id: u64) {
        self.hut_claims.retain(|_, claim| {
            claim.remove(id);
            !claim.is_empty()
        });
    }
}

impl HutClaim {
    pub fn has_space(&self) -> bool {
        self.residents.contains(&0)
    }
    pub fn is_resident(&self, id: u64) -> bool {
        self.residents.contains(&id)
    }
    pub fn add(&mut self, id: u64) -> bool {
        if id == 0 {
            return false;
        }
        if self.is_resident(id) {
            return true;
        }
        let Some(slot) = self.residents.iter_mut().find(|slot| **slot == 0) else {
            return false;
        };
        *slot = id;
        true
    }
    pub fn remove(&mut self, id: u64) {
        for slot in &mut self.residents {
            if *slot == id {
                *slot = 0;
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        self.residents.iter().all(|&id| id == 0)
    }
}
