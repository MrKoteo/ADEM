//! Изучение и обмен знаниями, поселения людей в ИИ.

use super::*;

impl World {
    /// Завершение изучения, обмен знаниями у костра и постановка
    /// следующей технологии в «фоновую учёбу». Дёшево: вызывается каждый
    /// тик, но обычно только сравнивает два числа.
    pub(super) fn human_knowledge_tick(&mut self, id: u64, tick: u64) {
        // 1. Завершение текущего изучения. Планировщик тоже умеет
        // завершать, поэтому операция идемпотентна.
        let due = {
            let Some(m) = self.entities.get(id).and_then(|e| e.mind.as_ref()) else {
                return;
            };
            m.studying
                .filter(|_| tick >= m.study_finish_tick)
        };
        if let Some(index) = due
            && let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut())
        {
            m.knowledge.insert(index);
            m.studying = None;
            m.study_finish_tick = 0;
        }

        // 2. Обмен знанием у костра. Только если человек уже знает костёр
        // (иначе не сканируем окрестности каждый тик) и кулдаун истёк.
        let share_due = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .is_some_and(|m| {
                tick >= m.share_ready_tick
                    && m.known_campfire.is_some()
                    && !m.knowledge.is_empty()
            });
        if share_due {
            let in_settlement = self.in_settlement(id);
            if in_settlement {
                if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                    m.share_ready_tick = tick + SHARE_INTERVAL_TICKS;
                }
                self.share_knowledge(id);
            }
        }

        // 3. Выбрать следующее доступное знание. Предпосылки должны быть
        // изучены; время — случайное 0.25..4.0 от расчётного, один раз.
        // Решение принимается не каждый тик, а раз в 5 секунд, со сдвигом
        // по id — так дорогой перебор каталога размазан по тикам.
        if tick % THINK_INTERVAL_TICKS != id % THINK_INTERVAL_TICKS {
            return;
        }
        let (studying, known, is_empty) = {
            let Some(m) = self.entities.get(id).and_then(|e| e.mind.as_ref()) else {
                return;
            };
            (m.studying, m.knowledge, self.knowledge.is_empty())
        };
        if studying.is_some() || is_empty {
            return;
        }
        let Some(index) = self.next_study(&known) else {
            return;
        };
        let base = self.knowledge.base_ticks(index);
        if base == 0 {
            return;
        }
        let mut rng = wander_rng(self.seed, id, tick);
        let factor = 0.25 + rng.next_f32() * 3.75;
        let duration = ((base as f64) * (factor as f64)).round().max(1.0) as u64;
        let finish = tick + duration;
        if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
            m.studying = Some(index);
            m.study_finish_tick = finish;
        }
        self.ai_scratch.study_requests.push((finish, id, index));
    }

    pub(super) fn next_study(&self, known: &KnowledgeSet) -> Option<u16> {
        let ready = |index: u16| {
            !known.has(index)
                && self
                    .knowledge
                    .get(index)
                    .is_some_and(|info| info.study_hours > 0.0)
                && self.knowledge.requirements_met(index, known)
        };
        // Сначала базовые знания, без которых ИИ не может крафтить и
        // готовить. Дальше — всё остальное по стабильному порядку id.
        for id in [
            "stone_knapping",
            "stone_tools",
            "fire_control",
            "basic_building",
            "cordage",
            "wood_working",
        ] {
            if let Some(index) = self.knowledge.index_of(id) && ready(index) {
                return Some(index);
            }
        }
        (0..self.knowledge.len() as u16).find(|&index| ready(index))
    }

    /// Возвращает поселение человека, создавая/восстанавливая его по
    /// запомненному костру. Поселение — отдельная сущность с жителями и
    /// общим складом; костёр является его центром.
    pub(super) fn ensure_settlement(&mut self, id: u64) -> Option<u64> {
        let fire = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.known_campfire)
            .map(PackedTilePos::unpack)?;
        if !self
            .object_at(fire)
            .is_some_and(|o| o.kind == ObjectKind::Building(BuildingKind::Campfire))
        {
            return None;
        }
        let settlement = if let Some(existing) = self.settlements.at_center(fire) {
            existing.id
        } else {
            self.settlements.create(fire)
        };
        let known = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .map(|m| m.knowledge);
        if let Some(settlement) = self.settlements.get_mut(settlement) {
            settlement.add_member(id);
            if let Some(known) = known {
                known.for_each(|index| {
                    settlement.shared_knowledge.insert(index);
                });
            }
        }
        Some(settlement)
    }

    /// Человек находится в своём поселении: помнит костёр и не ушёл
    /// дальше двух чанков от него. Это не близость к другому человеку.
    pub(super) fn in_settlement(&mut self, id: u64) -> bool {
        let Some(entity) = self.entities.get(id) else {
            return false;
        };
        let Some(fire) = entity
            .mind
            .as_ref()
            .and_then(|m| m.known_campfire)
            .map(PackedTilePos::unpack)
        else {
            return false;
        };
        let pos = entity.pos;
        self.settlements
            .at_center(fire)
            .is_some_and(|s| s.contains(pos))
            || (self.ensure_settlement(id).is_some()
            && pos.dist_squared(WorldPos::of_tile_center(fire)) <= SHARE_SETTLEMENT_RADIUS * SHARE_SETTLEMENT_RADIUS)
    }

    /// Передать одно известное знание ближайшему жителю того же поселения.
    pub(super) fn share_knowledge(&mut self, id: u64) {
        let Some(settlement_id) = self.ensure_settlement(id) else {
            return;
        };
        let Some(fire) = self.settlements.get(settlement_id).map(|s| s.center) else {
            return;
        };
        // Люди, помнящие тот же костёр, — жители поселения, даже если
        // ещё ни разу не обменивались знаниями. Переселяем их при обмене,
        // а не каждый тик.
        let candidates: Vec<u64> = self
            .entities
            .iter()
            .filter(|entity| {
                entity
                    .mind
                    .as_ref()
                    .is_some_and(|m| m.known_campfire.is_some_and(|p| p.unpack() == fire))
            })
            .map(|entity| entity.id)
            .collect();
        if let Some(settlement) = self.settlements.get_mut(settlement_id) {
            for member in candidates {
                settlement.add_member(member);
            }
        }
        let (members, fire_pos) = {
            let Some(settlement) = self.settlements.get(settlement_id) else {
                return;
            };
            (settlement.members.clone(), settlement.center_pos())
        };
        let Some(source) = self.entities.get(id) else {
            return;
        };
        let Some(mind) = source.mind.as_ref() else {
            return;
        };
        let origin = source.pos;
        if origin.dist_squared(fire_pos) > SHARE_SETTLEMENT_RADIUS * SHARE_SETTLEMENT_RADIUS {
            return;
        }

        let mut best: Option<(f32, u64)> = None;
        for &member in &members {
            if member == id {
                continue;
            }
            let Some(entity) = self.entities.get(member) else {
                continue;
            };
            if entity.mind.is_none() || entity.pos.dist_squared(fire_pos) > SHARE_SETTLEMENT_RADIUS * SHARE_SETTLEMENT_RADIUS {
                continue;
            }
            let dist = origin.dist_squared(entity.pos);
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, member));
            }
        }
        let Some((_, recipient)) = best else {
            return;
        };

        // Ищем первое наше знание, которого нет у соседа. Перебираем по
        // порядку битов — детерминированно.
        let mut gift = None;
        mind.knowledge.for_each(|index| {
            if gift.is_none()
                && !self
                    .entities
                    .get(recipient)
                    .and_then(|e| e.mind.as_ref())
                    .is_some_and(|m| m.knowledge.has(index))
            {
                gift = Some(index);
            }
        });
        if let Some(index) = gift {
            if let Some(other) = self.entities.get_mut(recipient).and_then(|e| e.mind.as_mut()) {
                other.knowledge.insert(index);
            }
            if let Some(settlement) = self.settlements.get_mut(settlement_id) {
                settlement.shared_knowledge.insert(index);
            }
        }
    }

    /// Начинает (или меняет) изучение по команде из интерактивного дерева.
    /// Предпосылки и наличие карточки проверяются здесь же; длительность
    /// выбирается детерминированно от (seed, id, tick).
    pub(crate) fn start_study(&mut self, id: u64, knowledge: u16, tick: u64) -> bool {
        let Some(info) = self.knowledge.get(knowledge) else {
            return false;
        };
        if info.study_hours <= 0.0 {
            return false;
        }
        let Some(known) = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .map(|m| m.knowledge)
        else {
            return false;
        };
        if known.has(knowledge) || !self.knowledge.requirements_met(knowledge, &known) {
            return false;
        }
        let base = self.knowledge.base_ticks(knowledge);
        if base == 0 {
            return false;
        }
        let mut rng = wander_rng(self.seed, id, tick.wrapping_add(knowledge as u64));
        let factor = 0.25 + rng.next_f32() * 3.75;
        let duration = ((base as f64) * (factor as f64)).round().max(1.0) as u64;
        let finish = tick + duration;
        let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
            return false;
        };
        m.studying = Some(knowledge);
        m.study_finish_tick = finish;
        self.ai_scratch
            .study_requests
            .push((finish, id, knowledge));
        true
    }

    /// Завершение изучения из планировщика. Возвращает true, если знание
    /// действительно было добавлено (задача не устарела).
    pub(crate) fn complete_study(&mut self, entity: u64, knowledge: u16) -> bool {
        let Some(m) = self.entities.get_mut(entity).and_then(|e| e.mind.as_mut()) else {
            return false;
        };
        if m.studying != Some(knowledge) {
            return false;
        }
        m.studying = None;
        m.study_finish_tick = 0;
        m.knowledge.insert(knowledge)
    }
}
