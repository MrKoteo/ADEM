//! Конечный автомат животных: состояния, движение и выход из воды.

use super::*;
use super::store::LandSearchScratch;
use super::terrain::TerrainView;

impl EntityStore {
    /// Продвигает поведение всех существ на один тик.
    ///
    /// Обход существ, а не тайлов мира: спящие/стоящие существа почти
    /// ничего не делают, а ходящие обязаны двигаться каждый тик. Решения
    /// принимаются только в момент смены состояния.
    ///
    /// `skip` — захваченное существо контроллера: весь FSM его не ведёт
    /// (куда идти и когда стоять — решает игрок через `step_direction`,
    /// который сам ставит `prev_pos` для интерполяции). ИИ людей его
    /// пропускает по тому же правилу. Голод — общее правило мира и тикает
    /// у всех существ, включая захваченное.
    ///
    /// Умершие от голода собираются в `dead` — вызывающая сторона
    /// (`World::tick_entities`) исполняет смерть с дропом лута.
    pub(super) fn update(
        &mut self,
        seed: u64,
        tick: u64,
        terrain: &TerrainView<'_>,
        skip: Option<u64>,
        land_scratch: &mut LandSearchScratch,
        dead: &mut Vec<u64>,
    ) {
        let side = terrain.side as f32;
        let EntityStore { entities, render_index, .. } = self;
        for entity in entities {
            // Возраст тикает у всех, включая захваченное существо. Смерть
            // от старости — та же смерть, что от голода: дроп и удаление
            // исполняет вызывающая сторона после обхода.
            entity.age_ticks = entity.age_ticks.saturating_add(1);
            if entity.age_ticks >= entity.lifetime_ticks {
                dead.push(entity.id);
                continue;
            }
            let skipped = Some(entity.id) == skip;
            if !skipped {
                entity.prev_pos = entity.pos;

                // Время в воде копится только подряд: на суше счётчик сброшен.
                if terrain.is_water(entity.pos) {
                    entity.water_ticks = entity.water_ticks.saturating_add(1);
                } else {
                    entity.water_ticks = 0;
                }
            }

            // Голод и усталость — общие потребности всех видов: движение и
            // работа копят усталость, покой и сон восстанавливают её за счёт
            // сытости. Смерть от голода исполняет вызывающая сторона.
            let activity = if terrain.is_water(entity.pos) {
                Activity::Swimming
            } else if entity.state == EntityState::Walking {
                Activity::Walking
            } else {
                Activity::Idle
            };
            let damage = entity.tick_needs(activity);
            if damage > 0.0 {
                entity.hp -= damage;
            }
            // Сытый организм подлечивается (полное HP — скип внутри).
            entity.hunger.regen(&mut entity.hp, entity.kind.max_hp());
            if entity.hp <= 0.0 {
                dead.push(entity.id);
                continue;
            }
            if skipped {
                continue;
            }

            // В воде нельзя стоять или лежать: сразу идём к ближайшей суше.
            // Так волк может переплыть реку, но не остаётся в ней отдыхать.
            // Если поиск суши недавно провалился (океан без берегов), BFS
            // не повторяется до конца паузы: существо живёт в прежнем
            // состоянии, не сжигая обход тайлов каждый тик.
            if !land_search_on_cooldown(entity, tick) {
                if entity.state != EntityState::Walking && terrain.is_water(entity.pos) {
                    enter_escape(entity, terrain, tick, land_scratch);
                } else if entity.water_ticks >= WATER_PANIC_TICKS
                    && !terrain.is_land(entity.target)
                {
                    // Плывём слишком долго — бросаем прежнюю цель и
                    // кратчайшим путём выходим на берег.
                    enter_escape(entity, terrain, tick, land_scratch);
                }
            }

            match entity.state {
                EntityState::Standing | EntityState::Lying => {
                    entity.state_ticks += 1;
                    if entity.state_ticks < entity.state_duration {
                        continue;
                    }
                    // Стояние — единственный «узловой» узел: из него можно
                    // пойти или лечь, но не наоборот.
                    let mut rng = decision_rng(seed, entity.id, tick);
                    if entity.state == EntityState::Standing {
                        choose_from_standing(entity, &mut rng, terrain, side, tick, land_scratch);
                    } else {
                        enter_standing(entity, &mut rng);
                    }
                }
                EntityState::Walking => {
                    entity.state_ticks += 1;
                    let moved = step_towards(entity, terrain, side);
                    if moved {
                        entity.stuck_ticks = 0;
                        if let Some(index) = render_index.as_mut() {
                            index.update(entity.id, entity.pos);
                        }
                    } else {
                        entity.stuck_ticks = entity.stuck_ticks.saturating_add(1);
                    }

                    let dx = entity.target.x - entity.pos.x;
                    let dy = entity.target.y - entity.pos.y;
                    let reached = dx.abs() + dy.abs() <= f32::EPSILON;
                    if reached
                        || entity.stuck_ticks >= STUCK_LIMIT_TICKS
                        || entity.state_ticks >= entity.state_duration
                    {
                        let mut rng = decision_rng(seed, entity.id, tick);
                        // Дошли до цели в воде — не встаём там, а идём на сушу.
                        // На кулдауне поиска состояние не меняем: существо
                        // плывёт к прежней цели, пока BFS можно повторить.
                        if terrain.is_water(entity.pos) {
                            if !land_search_on_cooldown(entity, tick) {
                                enter_escape(entity, terrain, tick, land_scratch);
                            }
                        } else {
                            enter_standing(entity, &mut rng);
                        }
                    }
                }
            }
        }
    }
}

/// Выбор следующего состояния из стояния: обычно идти, редко лежать.
fn choose_from_standing(
    entity: &mut SimEntity,
    rng: &mut SplitMix64,
    terrain: &TerrainView<'_>,
    side: f32,
    tick: u64,
    land_scratch: &mut LandSearchScratch,
) {
    // Защита от рассинхрона: стоять в воде нельзя даже один цикл.
    // На кулдауне поиска суши состояние сохраняем — BFS повторится позже.
    if terrain.is_water(entity.pos) && !land_search_on_cooldown(entity, tick) {
        enter_escape(entity, terrain, tick, land_scratch);
        return;
    }
    // Поведением человека ведает ИИ (simulation/ai.rs): из стояния FSM
    // ничего не решает. Стояние не сбрасывается: пока `state_ticks`
    // растёт past длительности, условие брожения ИИ (`state_ticks >=
    // state_duration`) становится достижимым.
    if entity.kind.is_sentient() {
        return;
    }
    if rng.next_f32() < LIE_CHANCE {
        enter_lying(entity, rng);
    } else {
        enter_walking(entity, rng, terrain, side);
    }
}

/// Направляет существо к точке, не сбрасывая анимацию, если оно уже идёт.
/// Нужно для погони/побега: цель обновляется каждый тик, а `state_ticks`
/// продолжает листать кадры ходьбы.
pub(super) fn set_walk_target(entity: &mut SimEntity, target: WorldPos, duration: u64) {
    entity.wake();
    if entity.state != EntityState::Walking {
        entity.state = EntityState::Walking;
        entity.state_ticks = 0;
    }
    entity.state_duration = duration;
    entity.target = target;
    entity.stuck_ticks = 0;
    if let Some(facing) = screen_facing(target.x - entity.pos.x, target.y - entity.pos.y) {
        entity.facing = facing;
    }
}

/// Поднимает лежащее существо в стояние перед действием. Небольшая
/// длительность не даёт FSM на следующем тике случайно лечь снова, но и
/// не задерживает действие: `tick_fauna` сразу задаст цель. Прямой переход
/// «лежание → ходьба» запрещён.
pub(super) fn stand_up_for_action(entity: &mut SimEntity) {
    entity.wake();
    entity.state = EntityState::Standing;
    entity.state_ticks = 0;
    entity.state_duration = TICKS_PER_SEC as u64;
    entity.target = entity.pos;
    entity.stuck_ticks = 0;
}

/// Трава ли тайл (обычная или лесная) — корм кролика.
pub(super) fn is_grass(kind: Option<TileType>) -> bool {
    matches!(kind, Some(TileType::Grass | TileType::ForestGrass))
}

/// Переводит существо в ходьбу и выбирает достижимую точку брожения.
/// Если подходящей точки нет (например, всё вокруг — глубокая вода),
/// существо остаётся стоять ещё один цикл.
fn enter_walking(
    entity: &mut SimEntity,
    rng: &mut SplitMix64,
    terrain: &TerrainView<'_>,
    side: f32,
) {
    let Some(target) = pick_target(rng, entity.pos, terrain, side) else {
        enter_standing(entity, rng);
        return;
    };
    entity.state = EntityState::Walking;
    entity.state_ticks = 0;
    entity.state_duration = random_duration(rng, WALK_SECS);
    entity.target = target;
    entity.stuck_ticks = 0;
}

/// Переводит существо в стояние.
fn enter_standing(entity: &mut SimEntity, rng: &mut SplitMix64) {
    entity.wake();
    entity.state = EntityState::Standing;
    entity.state_ticks = 0;
    entity.state_duration = random_duration(rng, STAND_SECS);
    entity.stuck_ticks = 0;
}

/// Переводит существо в лежание.
fn enter_lying(entity: &mut SimEntity, rng: &mut SplitMix64) {
    entity.state = EntityState::Lying;
    entity.state_ticks = 0;
    entity.state_duration = random_duration(rng, LIE_SECS);
    entity.stuck_ticks = 0;
}

/// Переводит существо в ходьбу к ближайшей суше. Длительность берётся
/// с запасом на весь путь плюс секунда, чтобы состояние не закончилось
/// раньше берега. Возвращает `false`, если суши в пределах поиска нет
/// (неудача запоминается: до `LAND_SEARCH_RETRY_TICKS` BFS не повторяется).
fn enter_escape(
    entity: &mut SimEntity,
    terrain: &TerrainView<'_>,
    tick: u64,
    land_scratch: &mut LandSearchScratch,
) -> bool {
    let Some(target) = terrain.nearest_land(entity.pos, land_scratch) else {
        entity.land_search_failed_at = tick;
        return false;
    };
    let dx = target.x - entity.pos.x;
    let dy = target.y - entity.pos.y;
    let distance = (dx * dx + dy * dy).sqrt();
    // Оценка пути — по собственной скорости существа с учётом рельефа
    // под ним, чтобы длительность не закончилась раньше берега.
    let speed = movement::effective_walk_speed(
        entity.walk_speed(),
        terrain.terrain_at(entity.pos),
    );
    entity.state = EntityState::Walking;
    entity.state_ticks = 0;
    entity.state_duration =
        (distance / speed).ceil() as u64 + TICKS_PER_SEC as u64;
    entity.target = target;
    entity.stuck_ticks = 0;
    true
}

/// Идёт ли отсрочка повторного поиска суши после недавней неудачи.
fn land_search_on_cooldown(entity: &SimEntity, tick: u64) -> bool {
    entity.land_search_failed_at != 0  &&  tick.wrapping_sub(entity.land_search_failed_at) < LAND_SEARCH_RETRY_TICKS
}

/// Случайная длительность состояния в тиках из диапазона секунд.
fn random_duration(rng: &mut SplitMix64, secs: (u64, u64)) -> u64 {
    let min = secs.0 * TICKS_PER_SEC as u64;
    let max = secs.1 * TICKS_PER_SEC as u64;
    rng.next_range_inclusive(min, max)
}

/// Выбирает точку в радиусе брожения, лежащую на проходимом тайле, до
/// которой по прямой не лежит глубокая вода (лёгкая проверка пути: рёбра
/// и мелководье не мешают, глубокие озёра и океан отбрасывают цель).
/// Сначала ищет сушу; вода — только запасной вариант, чтобы волк мог
/// перейти реку, если вокруг неё всё остальное тоже вода или глубоко.
/// `None` — подходящей точки не нашли.
fn pick_target(
    rng: &mut SplitMix64,
    from: WorldPos,
    terrain: &TerrainView<'_>,
    side: f32,
) -> Option<WorldPos> {
    let mut water_fallback = None;
    for _ in 0..16 {
        let angle = rng.next_f32() * std::f32::consts::TAU;
        // sqrt делает выбор равномерным по площади круга, а не по радиусу.
        let radius = WANDER_RADIUS_TILES * rng.next_f32().sqrt();
        let pos = WorldPos {
            x: (from.x + angle.cos() * radius).clamp(0.0, side),
            y: (from.y + angle.sin() * radius).clamp(0.0, side)
        };
        if !terrain.passable(from, pos) {
            continue;
        }
        if terrain.line_avoids_deep_water(from, pos) {
            if !terrain.is_water(pos) {
                return Some(pos);
            }
            water_fallback.get_or_insert(pos);
        }
    }
    water_fallback
}

/// Шаг к цели с проверкой проходимости по каждой оси отдельно:
/// упёршись в воду, существо скользит вдоль берега. Возвращает, было ли
/// фактическое смещение.
fn step_towards(entity: &mut SimEntity, terrain: &TerrainView<'_>, side: f32) -> bool {
    let dx = entity.target.x - entity.pos.x;
    let dy = entity.target.y - entity.pos.y;
    let distance = (dx * dx + dy * dy).sqrt();
    if distance <= f32::EPSILON {
        return false;
    }

    // Взгляд следует за экранно-горизонтальным направлением движения; при
    // движении по экранной вертикали существо сохраняет прежний взгляд.
    if let Some(facing) = screen_facing(dx, dy) {
        entity.facing = facing;
    }

    // Собственная скорость существа и замедление рельефом.
    let speed = movement::effective_walk_speed(
        entity.walk_speed(),
        terrain.terrain_at(entity.pos),
    );
    let step = speed.min(distance);
    let next_x = entity.pos.x + dx / distance * step;
    let next_y = entity.pos.y + dy / distance * step;
    let before = entity.pos;

    let try_x = WorldPos { x: next_x.clamp(0.0, side), y: entity.pos.y };
    if terrain.passable(entity.pos, try_x) {
        entity.pos = try_x;
    }
    let try_y = WorldPos { x: entity.pos.x, y: next_y.clamp(0.0, side) };
    if terrain.passable(entity.pos, try_y) {
        entity.pos = try_y;
    }

    (entity.pos.x - before.x).abs() + (entity.pos.y - before.y).abs() > 0.0001
}

/// Детерминированный seed решения: seed мира + id существа + тик.
/// Одно решение на существо за тик, поэтому пары (id, tick) достаточно,
/// и состояние RNG не нужно хранить в сохранении.
fn decision_seed(world_seed: u64, entity_id: u64, tick: u64) -> u64 {
    let mut x = world_seed
        ^ entity_id.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ tick.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// RNG для одного решения существа: оптимизированный splitmix64.
fn decision_rng(world_seed: u64, entity_id: u64, tick: u64) -> SplitMix64 {
    SplitMix64::new(mix_seed(
        decision_seed(world_seed, entity_id, tick),
        0xD1EC_1510_0000_0001,
    ))
}
