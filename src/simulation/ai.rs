//! Автономное поведение людей (ИИ выживания).
//!
//! Объём этой итерации — «выживание» (решение автора): голод → еда
//! (свой инвентарь → яблоня/зрелая культура → охота), ночь → сбор у костра.
//! Полный набор возможностей (добыча, крафт, строительство) доступен
//! человеку при захвате контроллером — через те же функции `actions`,
//! которыми управляется и захваченное существо.
//!
//! Архитектура: движение и воды-паника — общий FSM существ
//! (`entities.rs`), ИИ только решает, куда идти и что делать, выставляя
//! состояние/цель существа. Решения детерминированы: RNG события сеётся
//! от (seed, id, тик) — `decision_rng`, состояние не сохраняется.

use super::combat;
use super::commands;
use super::containers::{self, Container};
use super::craft_planner::{missing_material, plan_craft};
use super::crafts::CrafterKind;
use super::crops::CropKind;
use super::entities::{EntityKind, EntityState, HumanGoal, SocialRole};
use super::hunger::EAT_COOLDOWN_TICKS;
use super::items::{ItemKind, ItemStack, MISC_SLOTS, ToolClass};
use super::knowledge::KnowledgeSet;
use super::objects::{BuildingKind, ObjectKind};
use super::rng::{SplitMix64, mix_seed};
use super::settlement::SETTLEMENT_RADIUS_TILES;
use super::tile::TileType;
use super::time::{self, GAME_SECS_PER_TICK, SECS_PER_HOUR, TICKS_PER_SEC};
use super::world::{PackedTilePos, World, WorldPos};

/// Час начала ночи: люди возвращаются к костру.
const NIGHT_START_HOUR: u32 = 21;
/// Час конца ночи: люди расходятся по своим делам.
const NIGHT_END_HOUR: u32 = 6;

/// Радиус поиска костра, тайлов. Небольшой квадрат по замыслу «ходить и
/// искать»: найдя костёр, человек запоминает его в `known_campfire` и
/// больше не сканирует (пока костёр на месте).
const CAMPFIRE_SEARCH_TILES: f32 = 12.0;

/// Радиус поиска своего дома
const HUT_SEARCH_TILES: f32 = 16.0;

/// Радиус поиска еды, тайлов (найденное запоминается в `known_food`).
const FOOD_SEARCH_TILES: f32 = 10.0;

/// Порог голода: ниже человек начинает искать еду.
const HUNGRY_THRESHOLD: f32 = 40.0;
/// Порог поедания из инвентаря: ниже человек ест запасы (с запасом выше
/// порога поиска еды, чтобы утолить голод до её добычи).
const EAT_WHEN_BELOW: f32 = 60.0;
/// Порог пополнения запасов: сытый человек днём может идти за едой впрок,
/// пока сытость не близка к максимуму.
const STOCKPILE_THRESHOLD: f32 = 85.0;

/// Дистанция «дошёл до костра», тайлов (встать в кольце вокруг огня).
const CAMPFIRE_ARRIVE_TILES: f32 = 1.4;
/// Дистанция до дома для "входа"
const HUT_ARRIVE_TILES: f32 = 0.75;
/// Дистанция атаки на охоте, тайлов (руки/нож достают).
const HUNT_ATTACK_TILES: f32 = 1.3;

/// Интервал «обдумывания» ИИ, тиков: переоценка цели и скан окрестностей
/// не чаще раза в 5 секунд (при x1). Между обдумываниями ИИ только
/// исполняет текущую цель — сканы объектов не совершаются.
const THINK_INTERVAL_TICKS: u64 = 5 * TICKS_PER_SEC as u64;

/// Раз в игровой час человек может поделиться одним знанием с соседом
/// у костра (или перенять его).
const SHARE_INTERVAL_TICKS: u64 = SECS_PER_HOUR / GAME_SECS_PER_TICK as u64;
/// Целочисленный радиус для поиска построек (2 чанка).
const SETTLEMENT_SEARCH_TILES: i32 = SETTLEMENT_RADIUS_TILES as i32;
/// Обмен знаниями доступен членам одного поселения в его радиусе,
/// независимо от расстояния между людьми.
const SHARE_SETTLEMENT_RADIUS: f32 = SETTLEMENT_RADIUS_TILES;
/// Радиус поиска склада вокруг костра/человека.
const STORAGE_SEARCH_TILES: i32 = 12;
/// Сколько готовой еды брать со склада «с запасом».
const FOOD_TAKE_COUNT: u32 = 3;

mod activities;
mod goals;
mod items;
mod knowledge;
mod search;

use search::path_water_crossings;

/// Сколько проб воды допустимо на прямом пути человека: 1–2 — узкая река,
/// переходится вброд; больше — озеро, человек в брожении туда не идёт.
const MAX_WATER_CROSSINGS: usize = 2;

/// Ночь ли сейчас по тику (часы считаются так же, как в календаре).
fn is_night(tick: u64) -> bool {
    let hour = time::hour_of_tick(tick);
    // Диапазон ночи «переходит через полночь»: 21:00..06:00.
    !(NIGHT_END_HOUR..NIGHT_START_HOUR).contains(&hour)
}

/// Тиков до конца ночи (час `NIGHT_END_HOUR`) — лимит ходьбы к костру.
fn ticks_until_morning(tick: u64) -> u64 {
    let hour = time::hour_of_tick(tick);
    let hours_left = if hour >= NIGHT_START_HOUR {
        24 - hour + NIGHT_END_HOUR
    } else {
        NIGHT_END_HOUR - hour
    };
    hours_left as u64 * time::SECS_PER_HOUR / time::GAME_SECS_PER_TICK as u64
}

impl World {
    /// Продвигает автономное поведение людей на один тик. Вызывается из
    /// `tick_entities` после общего FSM-тикания: ИИ только выставляет
    /// состояния и цели, движение делает общий код существ. Голод тикает
    /// в общем FSM (`EntityStore::update`), смерти от голода — там же.
    ///
    /// `controlled` — захваченное существо: его поведение — контроллер,
    /// ИИ его не трогает.
    pub(crate) fn tick_human_ai(&mut self, controlled: Option<u64>, tick: u64) {
        // Снимок id автономных людей: мутации внутри цикла не ломают обход.
        // Буфер переиспользуется между тиками (тысячи людей каждый тик).
        let mut ids = std::mem::take(&mut self.ai_scratch.human_ids);
        ids.clear();
        for entity in self.entities.iter() {
            if entity.kind == EntityKind::Human {
                ids.push(entity.id);
            }
        }
        if ids.is_empty() {
            self.ai_scratch.human_ids = ids;
            return;
        }
        let night = is_night(tick);

        for &id in &ids {
            // В воде ИИ молчит: работает паника/выход на сушу общего FSM.
            let swimming = self.entities.get(id).is_some_and(|e| {
                super::actions::terrain_at(self, e.pos).is_some_and(TileType::is_water)
            });
            if swimming {
                continue;
            }
            // Знания изучаются в фоне, в том числе захваченным человеком.
            // Для управляемого субъекта это единственная часть ИИ.
            self.human_knowledge_tick(id, tick);
            if Some(id) == controlled {
                continue;
            }
            self.human_tick(id, tick, night);
        }
        self.ai_scratch.human_ids = ids;
    }

    /// Один тик поведения человека: исполнение текущей цели, по
    /// «обдумыванию» — её переоценка (ночь, голод, запасы, сбор, брожение).
    fn human_tick(&mut self, id: u64, tick: u64, night: bool) {
        // Голодную еду из инвентаря человек ест при любой цели — это дёшево
        // и не требует сканов. Кулдаун поедания общий с игроком.
        self.try_eat_from_inventory(id, tick);

        let think_due = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .is_some_and(|m| tick >= m.next_think_tick);
        if think_due {
            if let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) {
                m.next_think_tick = tick + THINK_INTERVAL_TICKS;
            }
            // Ночь важнее всего: костёр (если известен) перебивает другие
            // цели. Костёр ищется ходьбой и малым сканом: найдя — человек
            // помнит его; если запомненный исчез — забывает.
            if night {
                let have_shelter_goal = self
                    .entities
                    .get(id)
                    .and_then(|e| e.mind.as_ref())
                    .and_then(|m| m.goal)
                    .is_some_and(|g| matches!(g, HumanGoal::Hut(_) | HumanGoal::Campfire(_)));
                if !have_shelter_goal {
                    if let Some(hut) = self.known_hut(id) {
                        self.set_goal(id, Some(HumanGoal::Hut(hut)));
                    } else if let Some(fire) = self.known_campfire(id) {
                        self.set_goal(id, Some(HumanGoal::Campfire(fire)));
                    }
                }
            } else {
                // Утром цель «костёр» гаснет — человек возвращается к делам.
                let was_shelter = self
                    .entities
                    .get(id)
                    .and_then(|e| e.mind.as_ref())
                    .and_then(|m| m.goal)
                    .is_some_and(|g| matches!(g, HumanGoal::Hut(_) | HumanGoal::Campfire(_)));
                if was_shelter {
                    self.set_goal(id, None);
                }
            }
            // Дневные занятия — только без цели (не перебиваем дорогу к
            // еде, охоту и костру): запас еды, сбор палок, взгляд по сторонам.
            let has_goal = self
                .entities
                .get(id)
                .and_then(|e| e.mind.as_ref())
                .is_some_and(|m| m.goal.is_some());
            if !night && !has_goal {
                self.pick_day_activity(id, tick);
            }
            // Голод: цель-еда, если уже не идём к костру.
            let going_to_shelter = self
                .entities
                .get(id)
                .and_then(|e| e.mind.as_ref())
                .and_then(|m| m.goal)
                .is_some_and(|g| matches!(g, HumanGoal::Hut(_) | HumanGoal::Campfire(_)));
            if !going_to_shelter && !night {
                let hungry = self
                    .entities
                    .get(id)
                    .is_some_and(|e| e.hunger.value() < HUNGRY_THRESHOLD);
                let has_food_goal = self
                    .entities
                    .get(id)
                    .and_then(|e| e.mind.as_ref())
                    .and_then(|m| m.goal)
                    .is_some_and(|g| matches!(g, HumanGoal::Food(_) | HumanGoal::Hunt(_)));
                if hungry && !has_food_goal
                    && let Some(goal) = self.known_food_goal(id)
                {
                    self.set_goal(id, Some(goal));
                }
            }
        }

        let Some(goal) = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .and_then(|m| m.goal)
        else {
            // Без цели — брожение (как у животных, но без лежания).
            self.human_wander(id, tick);
            return;
        };
        match goal {
            HumanGoal::Hut(hut) => self.tick_hut_goal(id, hut, tick),
            HumanGoal::Campfire(fire) => self.tick_campfire_goal(id, fire, tick),
            HumanGoal::Food(tile) => self.tick_food_goal(id, tile, tick),
            HumanGoal::Hunt(victim) => self.tick_hunt_goal(id, victim, tick),
            HumanGoal::Gather(tile) => self.tick_gather_goal(id, tile, tick),
            HumanGoal::Deposit(tile) => self.tick_deposit_goal(id, tile, tick),
            HumanGoal::TakeFood(tile) => self.tick_take_food_goal(id, tile, tick),
            HumanGoal::Cook(tile) => self.tick_cook_goal(id, tile, tick),
            HumanGoal::Build(tile, kind) => self.tick_build_goal(id, tile, kind, tick),
            HumanGoal::Farm(tile) => self.tick_farm_goal(id, tile, tick),
        }
    }

    /// Выбрать следующую цель днём. Сначала общие задачи поселения, затем
    /// роль, затем прежний случайный fallback.
    fn pick_day_activity(&mut self, id: u64, tick: u64) {
        // Сначала общие потребности поселения: поесть со склада, отнести
        // добычу, приготовить мясо. Это работает и без назначенной роли,
        // поэтому охотник сам приготовит еду, если повара нет.
        if self.pick_shared_activity(id, tick) {
            return;
        }

        let role = self
            .entities
            .get(id)
            .and_then(|e| e.mind.as_ref())
            .map_or(SocialRole::Unassigned, |m| m.social_role);
        if role == SocialRole::Unassigned {
            // Если роли в поселении не назначены, люди сами закрывают
            // базовые потребности общины: сначала костёр, затем склад.
            // После этого они возвращаются к свободному поведению.
            let has_fire = self.known_campfire(id).is_some();
            let has_storage = has_fire && self.known_storage(id).is_some();
            if (!has_fire || !has_storage)
                && self.pick_role_activity(id, SocialRole::Builder, tick)
            {
                return;
            }
        } else {
            // Строитель сначала закрывает жилищные задачи (костёр/склад),
            // и только потом думает об инструменте.
            if role == SocialRole::Builder {
                if self.pick_role_activity(id, role, tick) {
                    return;
                }
                self.try_craft_needed_tool(id, tick);
                return;
            }
            // Остальным инструмент нужен для роли: если не хватает
            // материала, ИИ пойдёт добывать его и не станет отвлекаться.
            if self.try_craft_needed_tool(id, tick) {
                return;
            }
            if self.pick_role_activity(id, role, tick) {
                return;
            }
        }

        let mut rng = wander_rng(self.seed, id, tick);
        let roll = rng.next_f32();
        // Запас еды впрок: та же цель-еда, что и при голоде, но по сытости
        // ещё далеко до порога поиска. Не находится еда — цель не ставится.
        if roll < 0.3 {
            let not_full = self
                .entities
                .get(id)
                .is_some_and(|e| e.hunger.value() < STOCKPILE_THRESHOLD);
            if not_full && let Some(goal) = self.known_food_goal(id) {
                self.set_goal(id, Some(goal));
                return;
            }
        }
        // Сбор палок с куста: задел под крафт и строительство.
        if roll < 0.5 && let Some(bush) = self.nearest_bush(id) {
            self.set_goal(id, Some(HumanGoal::Gather(bush)));
            return;
        }
        // Осмотреться: повернуться в случайную сторону (живость покоя).
        if roll < 0.7 && let Some(entity) = self.entities.get_mut(id) {
            entity.facing = if rng.next_f32() < 0.5 {
                super::entities::Facing::Left
            } else {
                super::entities::Facing::Right
            };
        }
    }

    /// Ставит сущности цель (и сбрасывает устаревший путь, если цель
    /// сменилась на другую).
    fn set_goal(&mut self, id: u64, goal: Option<HumanGoal>) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        let changed = entity.mind.as_ref().and_then(|m| m.goal) != goal;
        if let Some(m) = entity.mind.as_mut() {
            m.goal = goal;
        }
        if changed {
            // Новая цель — старый путь больше не имеет смысла: сброс в
            // стояние, следующий тик цели отправит в путь.
            entity.state = EntityState::Standing;
            entity.state_ticks = 0;
            entity.stuck_ticks = 0;
        }
    }

    /// Еда из своего инвентаря: находит слот с едой, выбирает его и ест
    /// с общим кулдауном поедания. Сытый (выше порога) еду не тратит —
    /// запас нужен на дорогу и ночь.
    fn try_eat_from_inventory(&mut self, id: u64, tick: u64) {
        // Сытость читается до заёма ума: существо и ум — разные поля.
        let satiated = self
            .entities
            .get(id)
            .is_some_and(|e| e.hunger.value() >= EAT_WHEN_BELOW);
        let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut()) else {
            return;
        };
        if tick < m.eat_ready_tick || satiated {
            return;
        }
        let Some(slot) = m
            .inventory
            .items
            .iter()
            .position(|s| s.is_some_and(|stack| stack.kind.food_value() > 0.0))
        else {
            return;
        };
        m.selected_slot = slot.min(MISC_SLOTS - 1);
        if super::actions::eat_selected(self, id)
            && let Some(m) = self.entities.get_mut(id).and_then(|e| e.mind.as_mut())
        {
            m.eat_ready_tick = tick + EAT_COOLDOWN_TICKS;
        }
    }

    /// Брожение без цели: из стояния, когда его срок истёк, выбрать
    /// случайную точку рядом (как у животных, детерминированно).
    fn human_wander(&mut self, id: u64, tick: u64) {
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.state != EntityState::Standing || entity.state_ticks < entity.state_duration {
            return;
        }
        let seed = self.seed;
        let mut rng = wander_rng(seed, id, tick);
        let side = self.size.tiles() as f32;
        for _ in 0..16 {
            let angle = rng.next_f32() * std::f32::consts::TAU;
            let radius = 8.0 * rng.next_f32().sqrt();
            let target = WorldPos {
                x: (entity.pos.x + angle.cos() * radius).clamp(0.0, side),
                y: (entity.pos.y + angle.sin() * radius).clamp(0.0, side),
            };
            // Цель — только сухопутный тайл, и по пути не больше пары
            // проб воды (узкая река). Озеро по прямой — цель отбрасывается:
            // человек не «плывёт» в брожении. Не нашли чистую цель — стоим,
            // на следующем обдумывании попробует снова.
            if !super::actions::terrain_at(self, target).is_some_and(|k| k.is_water())
                && path_water_crossings(self, entity.pos, target) <= MAX_WATER_CROSSINGS
            {
                self.walk_to(id, target, 10 * TICKS_PER_SEC as u64);
                return;
            }
        }
    }

    /// Переводит существо в ходьбу к точке с заданным лимитом тиков.
    fn walk_to(&mut self, id: u64, target: WorldPos, duration_ticks: u64) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        entity.state = EntityState::Walking;
        entity.state_ticks = 0;
        entity.state_duration = duration_ticks;
        entity.target = target;
        entity.stuck_ticks = 0;
        if let Some(facing) = super::entities::screen_facing(target.x - entity.pos.x, target.y - entity.pos.y) {
            entity.facing = facing;
        }
    }
}

fn wander_rng(seed: u64, id: u64, tick: u64) -> SplitMix64 {
    let x = seed
        ^ id.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ tick.wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ 0x0D1E_5EED;
    SplitMix64::new(mix_seed(x, 0x0A1D_0000_0000_0001))
}
