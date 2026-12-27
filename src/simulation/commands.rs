//! Команды контроллеров (UI, игрок, «бог», в будущем ИИ) — единый тип
//! для всех источников (GAME_DESIGN). UI не меняет
//! мир напрямую: он ставит команду в очередь, очередь применяется по порядку.

use std::collections::VecDeque;

use super::actions;
use super::combat;
use super::containers;
use super::crafts::CraftBook;
use super::crops::CropKind;
use super::dirty::DirtyTiles;
use super::entities::{EntityKind, HumanMind, SocialRole};
use super::heightmap::{HEIGHT_MAX, SEA_LEVEL};
use super::items::{Inventory, ItemKind, SlotArea, SlotRef, ItemStack, MAX_STACK, MISC_SLOTS};
use super::objects::{BuildingKind, WorldObject};
use super::scheduler::{Scheduler, TaskKind};
use super::tile::TileType;
use super::vegetation;
use super::world::{TilePos, World, WorldPos, split_tile};

mod editor;
mod helpers;
mod player;
mod transfer;

pub use helpers::buildable_at;
pub(crate) use transfer::try_place_item;
/// Адрес слота для операций между окнами инспектора и творческим меню:
/// инвентарь существа или контейнер постройки.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotAddress {
    Entity { id: u64, slot: SlotRef },
    Container { pos: TilePos, slot: usize },
}

/// Команда контроллера. Значения — данные, детерминированные; для
/// повторяемости порядок применения = порядок постановки в очередь.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    /// Инструмент «бога»: сменить рельеф тайла.
    SetTerrain { pos: TilePos, kind: TileType },
    /// Инструмент «бога»: поднять/опустить высоту тайла на `delta`
    /// (результат зажимается в 0..255). Тип рельефа не меняется.
    AddHeight { pos: TilePos, delta: i32 },
    /// Инструмент «бога»: поставить среднюю высоту восьми соседей.
    SmoothHeight { pos: TilePos },
    /// Инструмент «бога»: поставить объект на тайл (None — убрать).
    SetObject { pos: TilePos, object: Option<WorldObject> },
    /// Инструмент «бога»: выпустить существо на тайл.
    SpawnEntity { kind: EntityKind, pos: TilePos },
    /// Инструмент «бога»: убрать существо по id (ПКМ в редакторе).
    /// Id, а не тайл: на одном тайле может стоять несколько существ,
    /// и удалять нужно то, по которому кликнули.
    RemoveEntity { id: u64 },
    /// Инструмент «бога»: перенести существо в точку (перетаскивание
    /// колёсиком в редакторе). Позиция непрерывная — существо следует за
    /// курсором, а не прыгает по центрам тайлов.
    MoveEntity { id: u64, pos: WorldPos },
    /// Действие игрока: взаимодействие с тайлом (удар по существу, если
    /// оно под прицелом, иначе добыча).
    PlayerInteract { pos: TilePos },
    /// Действие игрока: укус захваченного неразумного существа (волк) по
    /// тайлу под курсором — ближайшее существо в радиусе попадания и
    /// досягаемости укуса. Только бой: ломать и добывать волк не умеет.
    PlayerBite { pos: TilePos },
    /// Действие игрока: выпас захваченного кролика (ЛКМ по траве). Ест
    /// траву с кулдауном, рельеф не меняется — как автономный выпас.
    PlayerGraze { pos: TilePos },
    /// Действие игрока: собрать плоды с яблони или вишнёвого куста (ПКМ).
    PlayerHarvestFruit { pos: TilePos },
    /// Действие игрока: войти в шалаш по ПКМ (повторный клик — выйти).
    /// Вход прижимает существо к центру тайла и скрывает спрайт; общая
    /// операция с ИИ (`actions::enter_hut`).
    PlayerUseHut { pos: TilePos },
    /// Действие игрока: положить предмет из руки на тайл.
    PlayerDropItem { pos: TilePos },
    /// Действие игрока: выбросить конкретный стек на землю (остатки сетки
    /// крафта при закрытии инвентаря): item-сущность в центре тайла с
    /// разбросом.
    PlayerDropStack { pos: TilePos, stack: ItemStack },
    /// Действие игрока: подобрать лежащую стопку предметов с тайла.
    PlayerPickupItem { pos: TilePos },
    /// Действие игрока: бросить один предмет из выбранного слота в сторону
    /// точки под курсором (бинд «Бросить предмет»). Предмет «пролетает» до
    /// `THROW_DISTANCE_TILES` и лежит с задержкой автоподбора.
    PlayerThrowItem { target: WorldPos },
    /// Действие UI: бросить весь стек из слота misc игрока в сторону точки
    /// под курсором (перетаскивание за пределы окна GUI). Стек списывается
    /// из слота.
    PlayerThrowStack { target: WorldPos, slot: u8 },
    /// Действие UI: бросить стек, уже изъятый из сетки крафта, в сторону
    /// точки под курсором (перетаскивание за пределы окна GUI).
    PlayerThrowLooseStack { target: WorldPos, stack: ItemStack },
    /// Действие игрока: построить постройку на тайле (меню строительства).
    /// Плата списывается симуляцией; вид, не являющийся постройкой,
    /// просто игнорируется.
    PlayerBuild { pos: TilePos, kind: BuildingKind },
    /// Действие игрока: бросить копьё из выбранного слота в сторону тайла.
    /// Дальность ограничена (см. `combat`); копьё списывается при запуске.
    PlayerThrowSpear { target: TilePos },
    /// Действие игрока: выстрелить из лука в сторону тайла. Тратит одну
    /// стрелу из инвентаря; без стрел выстрела нет.
    PlayerShootBow { target: TilePos },
    /// Действие игрока: использовать удочку по тайлу под курсором. Заброс,
    /// подсечка во время клёва или сматывание — решает `fishing::use_rod`
    /// по текущей фазе заброса.
    PlayerUseRod { target: TilePos },
    /// Действие игрока: посеять культуру в пашню предметом из выбранного
    /// слота (семена, корнеплоды, вишня). Не сажаемый предмет в руке или
    /// непашня — команда игнорируется.
    PlayerSow { pos: TilePos },
    /// Действие игрока: обратить пустую пашню в землю мотыгой (ПКМ).
    PlayerUnplow { pos: TilePos },
    /// Действие игрока: удар по постройке при зажатой ЛКМ. Команда уходит
    /// каждый кадр зажатия; тики непрерывности и разрушение считает
    /// `actions::break_building` (постройка рушится на 80-м тике зажатия).
    PlayerBreakBuilding { pos: TilePos },
    /// Действие игрока/UI: перенос стека между слотами станции и misc
    /// игрока. Адреса: (0xFF, index) — misc игрока, (0..=N, index) — слот
    /// контейнера станции. `count = 0` — весь стак. Станции с сеткой
    /// (верстак, кузнечный стол) контейнера не имеют — их сетка временная
    /// и живёт в UI.
    StationMoveItem {
        pos: TilePos,
        from: (u8, u8),
        to: (u8, u8),
        count: u8,
    },
    /// Действие UI: перенос между слотами 2×2 тигля в руке и misc игрока.
    /// Адреса те же, что у станции: `(0xFF, index)` — misc игрока,
    /// `(slot, 0)` — слот хранилища тигля. `count = 0` — весь стак.
    CrucibleMoveItem {
        crucible_slot: u8,
        from: (u8, u8),
        to: (u8, u8),
        count: u8,
    },
    /// Инструмент «бога» (окно инспектора постройки): перенос стека между
    /// слотами контейнера станции. Правила слотов проверяет `containers::can_put_into`.
    ContainerMoveItem { pos: TilePos, from: usize, to: usize },
    /// Инструмент «бога» (окно инспектора постройки): выбросить стек из
    /// слота контейнера на землю под постройкой.
    ContainerDropItem { pos: TilePos, from: usize },
    /// Действие игрока: съесть еду из выбранного слота хотбара.
    PlayerEat,
    /// Инструмент «бога» (окно инспектора): перенос стека внутри
    /// инвентаря существа. Правила слотов — `Inventory::transfer`.
    EntityMoveItem { id: u64, from: SlotRef, to: SlotRef },
    /// Инструмент «бога» (окно инспектора): выбросить стек из слота
    /// существа на землю под ним (дроп-сущностью с разбросом).
    EntityDropItem { id: u64, from: SlotRef },
    /// Перенос стека между слотами разных владельцев (существо ↔ существо,
    /// контейнер ↔ контейнер, существо ↔ контейнер). Правила слотов и
    /// контейнеров проверяются симуляцией.
    TransferItem { from: SlotAddress, to: SlotAddress },
    /// Творческое меню: положить стек из бесконечного источника в слот
    /// инспектора (инвентарь существа или контейнер постройки).
    CreativePlaceItem { target: SlotAddress, stack: ItemStack },
    /// Творческое меню: вернуть стек из слота инспектора обратно в меню
    /// (предмет удаляется из мира).
    CreativeDiscardItem { from: SlotAddress },
    /// Назначить социальную роль человеку (инспектор/сценарий).
    SetRole { id: u64, role: SocialRole },
    /// Начать/сменить изучаемое знание человеку (интерактивное дерево).
    Study { id: u64, knowledge: u16 },
    /// Действие игрока: лечь спать в шалаш по ПКМ-меню. Доступно только
    /// при усталости выше порога; снаружи существо сначала входит.
    PlayerSleepInHut { pos: TilePos },
    /// Действие игрока: проснуться в шалаше (вручную, по ESC/движению).
    PlayerWake,
    /// Действие UI: учёт усталости за `count` изготовленных предметов.
    PlayerCraft { count: u32 },
    /// Действие игрока: забрать результат ручной формовки по узору 5×5.
    /// Заготовка тратится только при успехе.
    PlayerManualProcessing { slot: u8, pattern: [bool; 25] },
    /// Действие игрока: войти в шахту или выйти из неё.
    PlayerUseMine { pos: TilePos },
    /// Действие игрока: выбрать секцию шахты (Ctrl+LMB по территории).
    PlayerSelectMineSection { pos: TilePos },
    /// Действие игрока: прокопать туннель к соседнему тайлу территории.
    PlayerExpandMine { pos: TilePos },
    /// Действие игрока: удар киркой в шахте по выбранной секции.
    PlayerMine,
    /// Действие игрока: геомолоток по тайлу (ПКМ).
    PlayerProspect { pos: TilePos },
}

/// Очередь команд FIFO. Применяется app-слоем каждый кадр; порядок
/// поступления сохраняется (детерминизм).
#[derive(Default)]
pub struct CommandQueue {
    queue: VecDeque<Command>,
}

impl CommandQueue {
    /// Ставит команду в конец очереди.
    pub fn push(&mut self, command: Command) {
        self.queue.push_back(command);
    }
    /// Пуста ли очередь.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Отбрасывает все команды. Нужно, когда применять их некуда: на время
    /// генерации нового мира старый уже выгружен, и клики по пустому экрану
    /// не должны сработать на новой карте.
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    /// Применяет все команды по порядку поступления и возвращает их число.
    ///
    /// Команды `Player*` — действия контроллера: они исполняются сущностью
    /// `actor` (захваченным существом). `actor = None`
    /// (наблюдатель без захвата) — действия игрока пропускаются, команды
    /// "редактора" работают как всегда.
    ///
    /// `dirty` наполняется позициями изменённых тайлов с разделением по
    /// каналу (рельеф / декор) — рендер по ним пересобирает меш блока или
    /// только дочерние спрайты. После каждого изменения запускаются
    /// цепочки растительности, которых коснулось изменение (новая земля
    /// рядом с травой, новый берег у воды и т.п.). Команды с тайлами вне
    /// мира пропускаются: контроллер мог посчитать по устаревшим данным.
    pub fn apply_all(
        &mut self,
        world: &mut World,
        actor: Option<u64>,
        dirty: &mut DirtyTiles,
        sched: &mut Scheduler,
        tick: u64,
        book: &CraftBook,
    ) -> usize {
        let mut applied = 0;
        while let Some(command) = self.queue.pop_front() {
            let counted = match command {
                Command::SetTerrain { .. }
                | Command::AddHeight { .. }
                | Command::SmoothHeight { .. }
                | Command::SetObject { .. }
                | Command::SpawnEntity { .. }
                | Command::RemoveEntity { .. }
                | Command::MoveEntity { .. }
                | Command::SetRole { .. }
                | Command::Study { .. } => editor::apply(world, command, dirty, sched, tick),
                Command::PlayerInteract { .. }
                | Command::PlayerBite { .. }
                | Command::PlayerGraze { .. }
                | Command::PlayerHarvestFruit { .. }
                | Command::PlayerUseHut { .. }
                | Command::PlayerDropItem { .. }
                | Command::PlayerDropStack { .. }
                | Command::PlayerThrowItem { .. }
                | Command::PlayerThrowStack { .. }
                | Command::PlayerThrowLooseStack { .. }
                | Command::PlayerPickupItem { .. }
                | Command::PlayerBuild { .. }
                | Command::PlayerSow { .. }
                | Command::PlayerUnplow { .. }
                | Command::PlayerBreakBuilding { .. }
                | Command::PlayerThrowSpear { .. }
                | Command::PlayerShootBow { .. }
                | Command::PlayerUseRod { .. }
                | Command::PlayerEat
                | Command::PlayerSleepInHut { .. }
                | Command::PlayerWake
                | Command::PlayerCraft { .. }
                | Command::PlayerManualProcessing { .. }
                | Command::PlayerUseMine { .. }
                | Command::PlayerSelectMineSection { .. }
                | Command::PlayerExpandMine { .. }
                | Command::PlayerMine
                | Command::PlayerProspect { .. } => {
                    player::apply(world, actor, command, dirty, sched, tick)
                }
                Command::StationMoveItem { .. }
                | Command::CrucibleMoveItem { .. }
                | Command::ContainerMoveItem { .. }
                | Command::ContainerDropItem { .. }
                | Command::EntityMoveItem { .. }
                | Command::EntityDropItem { .. }
                | Command::TransferItem { .. }
                | Command::CreativePlaceItem { .. }
                | Command::CreativeDiscardItem { .. } => {
                    transfer::apply(world, actor, command, dirty, sched, tick, book)
                }
            };
            if counted {
                applied += 1;
            }
        }
        applied
    }
}
