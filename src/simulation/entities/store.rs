//! Данные и хранилище существ: SimEntity, EntityStore, буферы.

use super::*;

/// Существо мира: непрерывная позиция, состояние поведения и данные,
/// которые понадобятся будущим механикам (HP, инвентарь и т. п.).
#[derive(Clone, PartialEq, Debug)]
pub struct SimEntity {
    /// Стабильный идентификатор в пределах мира.
    pub id: u64,
    pub kind: EntityKind,
    /// Пол особи: случайный при спавне (детерминированно от id).
    pub gender: Gender,
    /// Прожитые тики. При спавне — случайная доля 20–80% от `lifetime_ticks`.
    pub age_ticks: u64,
    /// Индивидуальная продолжительность жизни в тиках: номинал вида ±10%.
    /// Достигнув её, существо умирает обычной смертью (с дропом).
    pub lifetime_ticks: u64,
    /// Позиция в тайлах (непрерывная).
    pub pos: WorldPos,
    /// Позиция на прошлом тике: рендер интерполирует между ней и `pos`.
    pub prev_pos: WorldPos,
    pub facing: Facing,
    pub state: EntityState,
    /// Текущее здоровье.
    pub hp: f32,
    /// Потребность голода — общая для всех видов (simulation/hunger.rs):
    /// волк тоже голодает и получает урон от голода. Еда для волка —
    /// будущая механика; пока его сытость только расходуется.
    pub hunger: Hunger,
    /// Метаболизм: скорость расхода сытости с учётом нагрузки и внешних
    /// факторов (`simulation/metabolism.rs`).
    pub metabolism: Metabolism,
    /// Усталость: долг от движения и работы, восстанавливается в покое и
    /// во сне, тратя сытость (`simulation/fatigue.rs`).
    pub fatigue: Fatigue,
    /// Существо спит в шалаше: восстановление усталости ускорено.
    pub sleeping: bool,
    /// Тиков подряд в текущем сне; ограничивает сессию сна.
    pub sleep_ticks: u64,
    /// Тиков подряд, проведённых в воде. Сбрасывается на суше; после
    /// `WATER_PANIC_TICKS` волк идёт к ближайшему берегу.
    pub water_ticks: u16,
    /// Тиков, проведённых в текущем состоянии.
    pub state_ticks: u64,
    /// Полная длительность текущего состояния в тиках.
    pub state_duration: u64,
    /// Точка, к которой идёт существо (имеет смысл только в `Walking`).
    pub target: WorldPos,
    /// Тиков ходьбы без фактического смещения (упёрлось в препятствие).
    pub stuck_ticks: u16,
    /// Тик последней неудачи поиска суши (0 — неудач не было). До
    /// `LAND_SEARCH_RETRY_TICKS` после неё BFS не повторяется.
    pub land_search_failed_at: u64,
    /// «Ум» разумного существа (человека): инвентарь, кулдауны. `None` —
    /// у неразумных видов (волк).
    pub mind: Option<Box<HumanMind>>,
    /// Кулдаун ответного укуса волка. Transient.
    pub next_bite_tick: u64,
    /// Кто последний раз ударил волка (ответный кусь и убегание). Transient.
    pub provoked_by: Option<u64>,
    /// Тик, до которого волк помнит обиду. Transient.
    pub provoked_until_tick: u64,
    /// Тик, с которого кролик снова может есть траву (кулдаун поедания). Transient.
    pub next_graze_tick: u64,
}

impl SimEntity {
    /// Новое существо в состоянии «стоит» с полным здоровьем. Пол, возраст
    /// и продолжительность жизни разыгрываются детерминированно от id:
    /// поток не хранится и воспроизводится после загрузки/перегенерации.
    fn new(id: u64, kind: EntityKind, pos: WorldPos) -> Self {
        let mut rng = SplitMix64::new(mix_seed(id, 0xA6E0_0000_0000_0001));
        let gender = if rng.next_below(2) == 0 {
            Gender::Male
        } else {
            Gender::Female
        };
        // Номинал ±10%: особи одного вида стареют не синхронно.
        let nominal = kind.nominal_lifespan_ticks();
        let lifetime_ticks = ((nominal as f64 * (0.9 + 0.2 * rng.next_f32() as f64)) as u64).max(1);
        // Стартовый возраст — от 20% до 80% жизни (не новорождённые).
        let age_ticks = ((lifetime_ticks as f64 * (0.2 + 0.6 * rng.next_f32() as f64)) as u64)
            .min(lifetime_ticks.saturating_sub(1));
        // Индивидуальный разброс метаболизма ±10%: стабилен для id.
        let mut metabolism_rng = SplitMix64::new(mix_seed(id, 0xA6E0_0000_0000_0002));
        let metabolism_variation = 0.9 + 0.2 * metabolism_rng.next_f32();
        Self {
            id,
            kind,
            gender,
            age_ticks,
            lifetime_ticks,
            pos,
            prev_pos: pos,
            facing: Facing::Right,
            state: EntityState::Standing,
            hp: kind.max_hp(),
            hunger: Hunger::new(),
            metabolism: Metabolism::new(kind.base_metabolism_rate() * metabolism_variation),
            fatigue: Fatigue::new(),
            sleeping: false,
            sleep_ticks: 0,
            water_ticks: 0,
            state_ticks: 0,
            state_duration: INITIAL_STAND_TICKS,
            target: pos,
            stuck_ticks: 0,
            land_search_failed_at: 0,
            mind: kind.is_sentient().then(|| Box::new(HumanMind::new())),
            next_bite_tick: 0,
            provoked_by: None,
            provoked_until_tick: 0,
            next_graze_tick: 0,
        }
    }

    /// Базовая скорость ходьбы существа, тайлов за тик. Единая точка, через
    /// которую движение берёт скорость конкретной особи: позже сюда
    /// добавятся травмы, груз и прочие индивидуальные модификаторы.
    pub fn walk_speed(&self) -> f32 {
        self.kind.walk_speed()
    }

    /// Сбрасывает FSM-движение в стояние в текущей точке: цель равна
    /// позиции, таймеры обнулены, длительность — базовое стояние.
    /// Нужно при захвате/отпускании и переключении ИИ захваченного
    /// существа, чтобы цель и `u64::MAX`-длительность ручного движения
    /// не блокировали его FSM.
    pub fn reset_fsm_motion(&mut self) {
        self.wake();
        self.state = EntityState::Standing;
        self.state_ticks = 0;
        self.state_duration = INITIAL_STAND_TICKS;
        self.target = self.pos;
        self.stuck_ticks = 0;
        self.prev_pos = self.pos;
    }

    /// Общий тик потребностей существа: метаболизм, усталость и пробуждение по порогам. 
    /// Возвращает урон от голода; здоровье применяет вызывающая сторона.
    pub fn tick_needs(&mut self, activity: crate::simulation::hunger::Activity) -> f32 {
        if self.sleeping {
            self.sleep_ticks = self.sleep_ticks.saturating_add(1);
        }
        let drain = self.metabolism.drain_per_tick(activity, self.sleeping);
        let cost = self.fatigue.tick(activity, self.sleeping);
        if cost > 0.0 {
            self.hunger.spend(cost);
        }
        let damage = self.hunger.tick(drain);
        if self.sleeping && self.fatigue.sleep_finished(self.hunger.value(), self.sleep_ticks) {
            self.wake();
        }
        damage
    }

    /// Сон и его счётчик сбрасываются, позиция в шалаше сохраняется, пока существо не выйдет явно.
    pub fn wake(&mut self) {
        self.sleeping = false;
        self.sleep_ticks = 0;
    }

    /// Возраст в игровых годах (для UI).
    pub fn age_years(&self) -> u64 {
        self.age_ticks / TICKS_PER_YEAR
    }

    /// Индивидуальная продолжительность жизни в игровых годах (для UI).
    pub fn lifespan_years(&self) -> u64 {
        self.lifetime_ticks / TICKS_PER_YEAR
    }

    /// Кадр анимации ходьбы. У волка два кадра раз в `WALK_FRAME_TICKS`,
    /// у кролика три прыжковых кадра раз в `RABBIT_WALK_FRAME_TICKS`.
    pub fn walk_frame(&self) -> u8 {
        match self.kind {
            EntityKind::Wolf => ((self.state_ticks / WALK_FRAME_TICKS) % 2) as u8,
            EntityKind::Rabbit => {
                ((self.state_ticks / RABBIT_WALK_FRAME_TICKS) % RABBIT_WALK_FRAMES as u64) as u8
            }
            EntityKind::Human => 0,
        }
    }

    /// Постройка, внутри которой находится разумное существо: лежит на
    /// тайле с постройкой (вход прижимает к центру тайла и ставит `Lying`).
    /// Рендер такие существа не рисует: человек «ушёл внутрь».
    pub fn inside_building_kind(&self, world: &World) -> Option<(BuildingKind, crate::simulation::TilePos)> {
        if !self.kind.is_sentient() || self.state != EntityState::Lying {
            return None;
        }
        let tile = self.pos.tile();
        let side = world.size.tiles() as i32;
        if tile.x < 0 || tile.y < 0 || tile.x >= side || tile.y >= side {
            return None;
        }
        match world.object_at(tile).map(|obj| obj.kind) {
            Some(ObjectKind::Building(kind)) => Some((kind, tile)),
            _ => None,
        }
    }

    /// Внутри любой постройки-укрытия (шалаш, шахта).
    pub fn is_inside_building(&self, world: &World) -> bool {
        self.inside_building_kind(world).is_some()
    }

    /// Внутри шалаша.
    pub fn is_inside_hut(&self, world: &World) -> bool {
        self.inside_building_kind(world)
            .is_some_and(|(kind, _)| kind == BuildingKind::Hut)
    }
}

/// Хранилище существ мира. `Vec` вместо `HashMap`: порядок обхода
/// детерминирован, а id→индекс кэшируется рядом (`index`) — `get/get_mut`
/// O(1), а не линейный поиск по тысячам существ. Индекс не входит в
/// сохранения и пересобирается при редких удалениях.
#[derive(Debug, Default)]
pub struct EntityStore {
    /// Существа в порядке создания (id возрастают).
    pub entities: Vec<SimEntity>,
    /// Следующий свободный идентификатор; 0 зарезервирован как «нет id».
    pub next_id: u64,
    /// id → позиция в `entities`. Поддерживается `spawn/remove`.
    index: HashMap<u64, usize>,
    /// Указатель чанк → существа для рендера; создаётся только рендером,
    /// в сравнения/сохранения/клоны не входит.
    pub(crate) render_index: Option<RenderChunkIndex>,
}

impl Clone for EntityStore {
    fn clone(&self) -> Self {
        Self {
            entities: self.entities.clone(),
            next_id: self.next_id,
            index: self.index.clone(),
            render_index: None,
        }
    }
}

impl PartialEq for EntityStore {
    fn eq(&self, other: &Self) -> bool {
        self.entities == other.entities
            && self.next_id == other.next_id
            && self.index == other.index
    }
}

/// Переиспользуемые буферы поведения фауны: снимки позиций и
/// пространственные сетки. Лежат в `World` (не в `EntityStore`), чтобы не
/// попадать в сохранения и сравнения хранилища.
#[derive(Default)]
pub(crate) struct FaunaScratch {
    /// Кролики текущего тика (id, позиция) — для укусов и сетки.
    pub(crate) rabbits: Vec<(u64, WorldPos)>,
    /// Голодные жиотные, которые ищут добычу.
    pub(crate) hungry: Vec<u64>,
    /// Сетка кроликов: волк ищет ближайшего за константное число ячеек.
    pub(crate) rabbit_grid: SpatialGrid,
    /// Сетка волков: кролик ищет ближайшую угрозу.
    pub(crate) wolf_grid: SpatialGrid,
    /// Сетка мяса на земле: цель голодного волка.
    pub(crate) meat_grid: SpatialGrid,
}

/// Переиспользуемые буферы BFS поиска суши: `HashSet` и очередь с
/// сохранённой ёмкостью.
#[derive(Default)]
pub(crate) struct LandSearchScratch {
    pub(super) visited: HashSet<(i32, i32)>,
    pub(super) queue: VecDeque<(i32, i32)>,
}

impl EntityStore {
    /// Приближённый расход памяти существами и их «умами».
    pub(crate) fn memory_bytes(&self) -> u64 {
        let mut bytes = (self.entities.capacity() as u64) * std::mem::size_of::<SimEntity>() as u64;
        bytes += (self.index.capacity() as u64) * (std::mem::size_of::<u64>() as u64 + std::mem::size_of::<usize>() as u64 + 1) * 8 / 7;
        let minds = self.entities.iter().filter(|entity| entity.mind.is_some()).count() as u64;
        bytes += minds * std::mem::size_of::<HumanMind>() as u64;
        bytes
    }
}

impl FaunaScratch {
    pub(crate) fn memory_bytes(&self) -> u64 {
        let rabbits = (self.rabbits.capacity() as u64) * std::mem::size_of::<(u64, WorldPos)>() as u64;
        let hungry = (self.hungry.capacity() as u64) * std::mem::size_of::<u64>() as u64;
        rabbits + hungry
            + self.rabbit_grid.memory_bytes()
            + self.wolf_grid.memory_bytes()
            + self.meat_grid.memory_bytes()
    }
}

impl LandSearchScratch {
    pub(crate) fn memory_bytes(&self) -> u64 {
        let visited = (self.visited.capacity() as u64) * (std::mem::size_of::<(i32, i32)>() as u64 + 1) * 8 / 7;
        let queue = (self.queue.capacity() as u64) * std::mem::size_of::<(i32, i32)>() as u64;
        visited + queue
    }
}

impl EntityStore {
    /// Создаёт хранилище из готового списка (загрузка сохранения):
    /// индекс id→позиция строится здесь, а не читается из файла.
    pub(crate) fn from_entities(entities: Vec<SimEntity>, next_id: u64) -> Self {
        let mut store = Self {
            entities,
            next_id,
            index: HashMap::new(),
            render_index: None,
        };
        store.rebuild_index();
        store
    }

    /// Перестраивает кэш id→индекс после удаления (индексы сдвигаются).
    fn rebuild_index(&mut self) {
        self.index.clear();
        self.index.reserve(self.entities.len());
        for (position, entity) in self.entities.iter().enumerate() {
            self.index.insert(entity.id, position);
        }
    }

    /// Создаёт существо вида `kind` в позиции `pos` и возвращает его id.
    pub fn spawn(&mut self, kind: EntityKind, pos: WorldPos) -> u64 {
        if self.next_id == 0 {
            self.next_id = 1;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.index.insert(id, self.entities.len());
        self.entities.push(SimEntity::new(id, kind, pos));
        if let Some(index) = self.render_index.as_mut() {
            index.insert(id, pos);
        }
        id
    }

    /// Убирает существо по id (инструмент редактора). `true` — существо
    /// было и удалено; id существ не переиспользуются, поэтому старые
    /// ссылки на удалённое существо просто перестают находиться.
    pub fn remove(&mut self, id: u64) -> bool {
        let Some(position) = self.index.get(&id).copied() else {
            return false;
        };
        self.entities.remove(position);
        if let Some(index) = self.render_index.as_mut() {
            index.remove(id);
        }
        // Удаления редки (смерть/редактор): пересборка индекса O(n) дешевле,
        // чем сдвиг всех последующих записей на каждом удалении.
        self.rebuild_index();
        true
    }

    /// Существо по id.
    pub fn get(&self, id: u64) -> Option<&SimEntity> {
        let position = *self.index.get(&id)?;
        self.entities.get(position)
    }

    /// Существо по id (мутабельно) — O(1) по кэшу индекса.
    pub fn get_mut(&mut self, id: u64) -> Option<&mut SimEntity> {
        let position = *self.index.get(&id)?;
        self.entities.get_mut(position)
    }

    /// Переносит существо в точку (перетаскивание колёсиком в редакторе).
    /// `prev_pos` выравнивается с `pos`: иначе рендер плавно догонял бы
    /// старое место и существо «уезжало» от курсора. Состояние сбрасывается
    /// в стояние, чтобы после освобождения существо не продолжило путь к
    /// прежней цели. `false` — существа с таким id нет.
    pub fn move_to(&mut self, id: u64, pos: WorldPos) -> bool {
        let Some(entity) = self.get_mut(id) else {
            return false;
        };
        entity.pos = pos;
        entity.prev_pos = pos;
        entity.target = pos;
        entity.state = EntityState::Standing;
        entity.state_ticks = 0;
        entity.state_duration = INITIAL_STAND_TICKS;
        entity.stuck_ticks = 0;
        if let Some(index) = self.render_index.as_mut() {
            index.update(id, pos);
        }
        true
    }

    /// Обновляет рендерный указатель после изменения позиции через
    /// `get_mut` (например, шаг управляемого существа или вход в шалаш).
    pub(crate) fn refresh_render_index(&mut self, id: u64) {
        let EntityStore {
            entities,
            index,
            render_index,
            ..
        } = self;
        let Some(render_index) = render_index.as_mut() else {
            return;
        };
        let Some(&position) = index.get(&id) else {
            return;
        };
        if let Some(entity) = entities.get(position) {
            render_index.update(id, entity.pos);
        }
    }

    /// Итератор по существам в стабильном порядке.
    pub fn iter(&self) -> impl Iterator<Item = &SimEntity> {
        self.entities.iter()
    }
}
