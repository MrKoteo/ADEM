//! Чтение существ, их умов и поселений из сохранения.

use super::*;
use super::reader::{Reader, read_slots, read_stack};

/// Читает существ мира. Проверяет стабильные виды, порядок id и HP:
/// повреждённый файл не должен создать бессмертного или отрицательного волка.
pub(super) fn read_entities(r: &mut Reader<'_>) -> Result<EntityStore, SaveError> {
    let next_id = r.read_u64()?;
    let count = r.read_u32()?;
    if count > 1_000_000 {
        return Err(SaveError::BadData("слишком много существ"));
    }
    if count > 0 && next_id == 0 {
        return Err(SaveError::BadData("нет следующего id существ"));
    }

    let mut entities = Vec::with_capacity(count as usize);
    let mut previous_id = 0_u64;
    for _ in 0..count {
        let entity = read_entity(r)?;
        if entity.id == 0 || entity.id >= next_id || entity.id <= previous_id {
            return Err(SaveError::BadData("id существа"));
        }
        previous_id = entity.id;
        entities.push(entity);
    }
    Ok(EntityStore::from_entities(entities, next_id))
}

/// Читает поселения. id возрастают, центр и склад — внутри мира,
/// жители отсортированы и уникальны.
pub(super) fn read_settlements(r: &mut Reader<'_>, side: u32) -> Result<Settlements, SaveError> {
    let count = r.read_u32()?;
    if count > 1_000_000 {
        return Err(SaveError::BadData("слишком много поселений"));
    }
    let mut settlements = Settlements::default();
    let mut previous_id = 0_u64;
    for _ in 0..count {
        let id = r.read_u64()?;
        if id == 0 || id <= previous_id {
            return Err(SaveError::BadData("id поселения"));
        }
        previous_id = id;
        let center = TilePos {
            x: r.read_u32()? as i32,
            y: r.read_u32()? as i32,
        };
        if center.x < 0 || center.y < 0 || center.x >= side as i32 || center.y >= side as i32 {
            return Err(SaveError::BadData("центр поселения вне мира"));
        }
        let storage = if r.read_u8()? == 0 {
            None
        } else {
            let tile = TilePos {
                x: r.read_u32()? as i32,
                y: r.read_u32()? as i32,
            };
            if tile.x < 0 || tile.y < 0 || tile.x >= side as i32 || tile.y >= side as i32 {
                return Err(SaveError::BadData("склад поселения вне мира"));
            }
            Some(tile)
        };
        let mut words = [0u64; crate::simulation::knowledge::MAX_KNOWLEDGE / 64];
        for word in &mut words {
            *word = r.read_u64()?;
        }
        let members_len = r.read_u32()?;
        if members_len > 1_000_000 {
            return Err(SaveError::BadData("слишком много жителей поселения"));
        }
        let mut settlement = Settlement::new(id, center);
        settlement.storage = storage;
        settlement.shared_knowledge =
            crate::simulation::knowledge::KnowledgeSet::from_raw(words);
        let mut previous_member = 0_u64;
        for _ in 0..members_len {
            let member = r.read_u64()?;
            if member == 0 || member <= previous_member {
                return Err(SaveError::BadData("житель поселения"));
            }
            previous_member = member;
            settlement.members.push(member);
        }
        settlements.insert_loaded(settlement);
    }
    Ok(settlements)
}

/// Читает одно существо; порядок полей совпадает с `write_entities`.
pub(super) fn read_entity(r: &mut Reader<'_>) -> Result<SimEntity, SaveError> {
    let id = r.read_u64()?;
    let kind = EntityKind::from_discriminant(r.read_u8()?)
        .ok_or(SaveError::BadData("вид существа"))?;
    // Пол, возраст и продолжительность жизни.
    let gender = Gender::from_discriminant(r.read_u8()?)
        .ok_or(SaveError::BadData("пол существа"))?;
    let age_ticks = r.read_u64()?;
    let lifetime_ticks = r.read_u64()?;
    if lifetime_ticks == 0 || age_ticks > lifetime_ticks {
        return Err(SaveError::BadData("возраст существа"));
    }
    let x = r.read_f32()?;
    let y = r.read_f32()?;
    let prev_x = r.read_f32()?;
    let prev_y = r.read_f32()?;
    let state = EntityState::from_discriminant(r.read_u8()?)
        .ok_or(SaveError::BadData("состояние существа"))?;
    let facing = Facing::from_discriminant(r.read_u8()?)
        .ok_or(SaveError::BadData("направление существа"))?;
    let hp = r.read_f32()?;
    if !hp.is_finite() || hp < 0.0 || hp > kind.max_hp() {
        return Err(SaveError::BadData("HP существа"));
    }
    let hunger = r.read_f32()?;
    if !hunger.is_finite() || !(0.0..=crate::simulation::hunger::HUNGER_MAX).contains(&hunger) {
        return Err(SaveError::BadData("голод существа"));
    }
    let fatigue = r.read_f32()?;
    if !fatigue.is_finite() || !(0.0..=crate::simulation::fatigue::FATIGUE_MAX).contains(&fatigue) {
        return Err(SaveError::BadData("усталость существа"));
    }
    let sleeping = match r.read_u8()? {
        0 => false,
        1 => true,
        _ => return Err(SaveError::BadData("сон существа")),
    };
    let sleep_ticks = r.read_u64()?;
    if sleep_ticks > crate::simulation::fatigue::SLEEP_MAX_TICKS
        || (!sleeping && sleep_ticks != 0) || (sleeping && !kind.is_sentient())
    {
        return Err(SaveError::BadData("параметры сна существа"));
    }
    let metabolism_base = r.read_f32()?;
    let metabolism_factor = r.read_f32()?;
    if !metabolism_base.is_finite()
        || metabolism_base < 0.0
        || !metabolism_factor.is_finite()
        || metabolism_factor < 0.0
    {
        return Err(SaveError::BadData("метаболизм существа"));
    }
    let water_ticks = r.read_u16()?;
    let state_ticks = r.read_u64()?;
    let state_duration = r.read_u64()?;
    let target_x = r.read_f32()?;
    let target_y = r.read_f32()?;
    let stuck_ticks = r.read_u16()?;
    let land_search_failed_at = r.read_u64()?;
    let mind = read_mind(r)?;

    let coords = [x, y, prev_x, prev_y, target_x, target_y];
    if !coords.iter().all(|value| value.is_finite()) {
        return Err(SaveError::BadData("координаты существа"));
    }
    // Неразумное существо с «умом» — рассинхрон вида и данных.
    if mind.is_some() != kind.is_sentient() {
        return Err(SaveError::BadData("ум не соответствует виду существа"));
    }

    let mut metabolism = crate::simulation::metabolism::Metabolism::new(metabolism_base);
    metabolism.set_factor(metabolism_factor);
    Ok(SimEntity {
        id,
        kind,
        gender,
        age_ticks,
        lifetime_ticks,
        pos: WorldPos { x, y },
        prev_pos: WorldPos { x: prev_x, y: prev_y },
        facing,
        state,
        hp,
        hunger: crate::simulation::hunger::Hunger::with_value(hunger),
        metabolism,
        fatigue: crate::simulation::fatigue::Fatigue::with_value(fatigue),
        sleeping,
        sleep_ticks,
        water_ticks,
        state_ticks,
        state_duration,
        target: WorldPos { x: target_x, y: target_y },
        stuck_ticks,
        land_search_failed_at,
        mind: mind.map(Box::new),
        // Кулдаун укуса и обида — transient: мир после загрузки жил дальше.
        next_bite_tick: 0,
        provoked_by: None,
        provoked_until_tick: 0,
        // Кулдаун выпаса — transient: после загрузки кролик может есть.
        next_graze_tick: 0,
    })
}

/// Читает «ум» существа. Проверяет адрес слота хотбара, виды предметов
/// и пределы стаков; секции брони/одежды — ещё и соответствие части тела
/// (`Inventory::accepts`).
pub(super) fn read_mind(r: &mut Reader<'_>) -> Result<Option<HumanMind>, SaveError> {
    if r.read_u8()? == 0 {
        return Ok(None);
    }
    let selected_slot = r.read_u8()? as usize;
    if selected_slot >= MISC_SLOTS {
        return Err(SaveError::BadData("выбранный слот хотбара"));
    }

    let mut mind = HumanMind::new();
    mind.selected_slot = selected_slot;
    read_slots(r, SlotArea::Misc, MISC_SLOTS, &mut mind.inventory.items)?;
    read_slots(r, SlotArea::Armor, ARMOR_SLOTS, &mut mind.inventory.armor)?;
    read_slots(r, SlotArea::Clothes, CLOTHES_SLOTS, &mut mind.inventory.clothes)?;
    read_slots(r, SlotArea::Bauble, BAUBLE_SLOTS, &mut mind.inventory.baubles)?;
    // Мусорка — один слот отдельной секции: читаем во временный массив.
    let mut trash = [None; 1];
    read_slots(r, SlotArea::Trash, 1, &mut trash)?;
    mind.inventory.trash = trash[0];

    let mut words = [0u64; crate::simulation::knowledge::MAX_KNOWLEDGE / 64];
    for word in &mut words {
        *word = r.read_u64()?;
    }
    mind.knowledge = crate::simulation::knowledge::KnowledgeSet::from_raw(words);
    mind.social_role = crate::simulation::entities::SocialRole::from_discriminant(r.read_u8()?)
        .ok_or(SaveError::BadData("неизвестная социальная роль"))?;
    let studying = r.read_u16()?;
    let study_finish_tick = r.read_u64()?;
    if studying == u16::MAX {
        mind.studying = None;
        mind.study_finish_tick = 0;
    } else {
        if studying as usize >= crate::simulation::knowledge::MAX_KNOWLEDGE {
            return Err(SaveError::BadData("некорректный индекс знания"));
        }
        mind.studying = Some(studying);
        mind.study_finish_tick = study_finish_tick;
    }
    mind.known_storage = if r.read_u8()? == 0 {
        None
    } else {
        let x = r.read_u32()? as i32;
        let y = r.read_u32()? as i32;
        Some(
            crate::simulation::PackedTilePos::new(crate::simulation::TilePos { x, y })
                .ok_or(SaveError::BadData("склад вне диапазона координат"))?,
        )
    };
    Ok(Some(mind))
}
