//! Чанк — блок 16×16 тайлов. Несколько независимых слоёв: рельеф, высоты,
//! ресурсы, объекты, предметы на земле, культуры, контейнеры станций.
//! Слои хранятся и сжимаются независимо.

use std::collections::HashMap;

use thin_vec::ThinVec;

use super::containers::Container;
use super::crops::Crop;
use super::heightmap::Heightmap;
use super::items::ItemStack;
use super::objects::WorldObject;
use super::tile::{ResourceKind, TileType};

pub const CHUNK_SIZE: usize = 16;
pub const CHUNK_TILES: usize = CHUNK_SIZE * CHUNK_SIZE;

/// Слой рельефа: одно значение на весь чанк или полный массив тайлов.
/// Uniform — основной случай для однородных областей (океан, пустыня):
/// 1 байт вместо 256, обход без чтения массива.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerrainTiles {
    Uniform(TileType),
    Full(Box<[TileType; CHUNK_TILES]>),
}

impl TerrainTiles {
    /// Однородный слой заданного вида.
    pub fn uniform(kind: TileType) -> Self {
        Self::Uniform(kind)
    }
    /// Собирает слой из полного массива за один проход: однородный чанк
    /// сразу становится `Uniform`, без отдельной аллокации и последующего
    /// сжатия.
    pub fn from_tiles(tiles: &[TileType; CHUNK_TILES]) -> Self {
        let first = tiles[0];
        if tiles.iter().all(|&kind| kind == first) {
            return Self::Uniform(first);
        }
        Self::Full(Box::new(*tiles))
    }

    /// Вид тайла по линейному индексу (0..256).
    pub fn get(&self, idx: usize) -> TileType {
        match self {
            Self::Uniform(kind) => *kind,
            Self::Full(arr) => arr[idx],
        }
    }

    /// Записывает вид тайла; первый отличающийся тайл разворачивает Uniform в Full.
    /// Возвращает `true`, если значение изменилось.
    pub fn set(&mut self, idx: usize, kind: TileType) -> bool {
        match self {
            Self::Uniform(current) if *current == kind => false,
            Self::Uniform(current) => {
                let mut arr = Box::new([*current; CHUNK_TILES]);
                arr[idx] = kind;
                *self = Self::Full(arr);
                true
            }
            Self::Full(arr) => {
                if arr[idx] == kind {
                    return false;
                }
                arr[idx] = kind;
                true
            }
        }
    }

    /// Дешёвая попытка схлопнуть слой сразу после правки тайла `idx`.
    /// Соседний элемент (`idx ^ 1`) — быстрая проверка необходимости полного
    /// прохода по 256 тайлам.
    pub fn try_compress_after_set(&mut self, idx: usize) {
        let Self::Full(arr) = self else {
            return;
        };
        let kind = arr[idx];
        if arr[idx ^ 1] != kind {
            return;
        }
        if arr.iter().all(|&tile| tile == kind) {
            *self = Self::Uniform(kind);
        }
    }

    /// Схлопывает полный слой в Uniform, если все тайлы одинаковы.
    /// Вызывается редко: после генерации, при «засыпании» чанка, при сохранении.
    pub fn try_compress(&mut self) {
        if let Self::Full(arr) = self {
            let first = arr[0];
            if arr.iter().all(|kind| *kind == first) {
                *self = Self::Uniform(first);
            }
        }
    }
}

/// Разреженные слои ресурсов по видам: у каждого вида свой слой
/// «индекс тайла → запас». Пустые слои и записи не хранятся.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceLayers {
    layers: [SparseLayer<u16>; ResourceKind::LAYERED.len()],
}

impl Default for ResourceLayers {
    fn default() -> Self {
        Self {
            layers: std::array::from_fn(|_| SparseLayer::new()),
        }
    }
}

impl ResourceLayers {
    pub fn amount(&self, kind: ResourceKind, idx: u8) -> u16 {
        kind.layer_index()
            .and_then(|layer| self.layers[layer].get(&idx))
            .copied()
            .unwrap_or(0)
    }

    /// Записывает запас вида на тайле; 0 убирает запись и освобождает слой.
    pub fn set(&mut self, kind: ResourceKind, idx: u8, amount: u16) {
        let Some(index) = kind.layer_index() else {
            return;
        };
        let layer = &mut self.layers[index];
        if amount == 0 {
            layer.remove(&idx);
            layer.release_if_empty();
        } else {
            layer.insert(idx, amount);
        }
    }

    /// Прибавляет запас с насыщением до `u16::MAX`; возвращает новое значение.
    pub fn add_saturating(&mut self, kind: ResourceKind, idx: u8, amount: u16) -> u16 {
        let total = self.amount(kind, idx).saturating_add(amount);
        self.set(kind, idx, total);
        total
    }

    pub fn layer(&self, kind: ResourceKind) -> Option<&SparseLayer<u16>> {
        let index = kind.layer_index()?;
        Some(&self.layers[index])
    }

    pub(crate) fn set_layer(&mut self, kind: ResourceKind, layer: SparseLayer<u16>) {
        if let Some(index) = kind.layer_index() {
            self.layers[index] = layer;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.layers.iter().all(SparseLayer::is_empty)
    }

    /// Выделенные буферы слоёв без размера самой структуры (он уже входит
    /// в `ChunkExtras::memory_bytes`).
    pub fn memory_bytes(&self) -> u64 {
        self.layers.iter().map(SparseLayer::memory_bytes).sum()
    }
}

/// Итератор по парам `(&key, &value)` разреженного слоя.
pub struct SparseLayerIter<'a, T> {
    inner: std::slice::Iter<'a, (u8, T)>,
}

impl<'a, T> Iterator for SparseLayerIter<'a, T> {
    type Item = (&'a u8, &'a T);

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|(key, value)| (key, value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<T> ExactSizeIterator for SparseLayerIter<'_, T> {}

/// Разреженный слой чанка: «линейный индекс тайла → значение».
///
/// Хранит записи отсортированными по индексу в `ThinVec`: пустой слой
/// занимает 8 байт и не выделяет память; непустой — одну компактную
/// аллокацию, без хеширования и с последовательным обходом. Ключ — `u8`,
/// поэтому поиск/вставка — бинарный поиск по маленькому массиву.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SparseLayer<T> {
    entries: ThinVec<(u8, T)>,
}

impl<T> Default for SparseLayer<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SparseLayer<T> {
    /// Пустой слой (без аллокации).
    pub fn new() -> Self {
        Self {
            entries: ThinVec::new(),
        }
    }
    /// Слой из уже собранной таблицы; записи один раз сортируются по ключу.
    pub fn from_map(map: HashMap<u8, T>) -> Self {
        let mut entries: ThinVec<(u8, T)> = map.into_iter().collect();
        entries.sort_unstable_by_key(|(key, _)| *key);
        Self { entries }
    }
    /// Слой из записей в произвольном порядке (загрузка сейва): сортирует по
    /// ключу. Дубликаты должны быть отсеяны вызывающим.
    pub(crate) fn from_entries(mut entries: Vec<(u8, T)>) -> Self {
        entries.sort_unstable_by_key(|(key, _)| *key);
        Self {
            entries: entries.into_iter().collect(),
        }
    }
    /// Слой из записей, уже идущих строго по возрастанию индекса.
    pub(crate) fn from_sorted(entries: ThinVec<(u8, T)>) -> Self {
        debug_assert!(
            entries.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "записи слоя должны идти по возрастанию индекса без дублей"
        );
        Self { entries }
    }
    /// Все записи в порядке возрастания индекса (для сохранения).
    pub fn entries(&self) -> &[(u8, T)] {
        &self.entries
    }
    #[inline]
    fn find(&self, key: u8) -> Result<usize, usize> {
        self.entries.binary_search_by_key(&key, |(k, _)| *k)
    }
    pub fn get(&self, key: &u8) -> Option<&T> {
        let index = self.find(*key).ok()?;
        Some(&self.entries[index].1)
    }
    pub fn get_mut(&mut self, key: &u8) -> Option<&mut T> {
        let index = self.find(*key).ok()?;
        Some(&mut self.entries[index].1)
    }
    pub fn contains_key(&self, key: &u8) -> bool {
        self.find(*key).is_ok()
    }
    /// Вставляет значение, сохраняя порядок ключей.
    pub fn insert(&mut self, key: u8, value: T) -> Option<T> {
        match self.find(key) {
            Ok(index) => Some(std::mem::replace(&mut self.entries[index].1, value)),
            Err(index) => {
                self.entries.insert(index, (key, value));
                None
            }
        }
    }
    pub fn remove(&mut self, key: &u8) -> Option<T> {
        let index = self.find(*key).ok()?;
        Some(self.entries.remove(index).1)
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn iter(&self) -> SparseLayerIter<'_, T> {
        SparseLayerIter {
            inner: self.entries.iter(),
        }
    }
    pub fn keys(&self) -> impl Iterator<Item = &u8> {
        self.entries.iter().map(|entry| &entry.0)
    }
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|entry| &entry.1)
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&u8, &mut T) -> bool) {
        let mut index = 0;
        while index < self.entries.len() {
            let (key, value) = &mut self.entries[index];
            if keep(key, value) {
                index += 1;
            } else {
                self.entries.remove(index);
            }
        }
    }
    /// Освобождает буфер, если слой пуст (для редко используемых слоёв).
    pub fn release_if_empty(&mut self) {
        if self.entries.is_empty() && self.entries.capacity() > 0 {
            self.entries = ThinVec::new();
        }
    }
    /// Освобождает буфер целиком (память возвращается аллокатору).
    pub fn clear(&mut self) {
        self.entries = ThinVec::new();
    }
    /// Байты выделенного буфера записей (включая заголовок `ThinVec`).
    pub fn memory_bytes(&self) -> u64 {
        let capacity = self.entries.capacity();
        if capacity == 0 {
            return 0;
        }
        // ThinVec хранит len и cap (два u32) в начале выделенного блока.
        2 * std::mem::size_of::<u32>() as u64 + (capacity as u64) * std::mem::size_of::<(u8, T)>() as u64
    }
}

impl<'a, T> IntoIterator for &'a SparseLayer<T> {
    type Item = (&'a u8, &'a T);
    type IntoIter = SparseLayerIter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Редкие слои чанка: ресурсы по видам, предметы на земле, культуры и
/// контейнеры станций. Выделяются одним блоком только при появлении хотя бы
/// одного элемента; опустевший блок освобождается целиком.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ChunkExtras {
    pub resources: ResourceLayers,
    pub items: SparseLayer<ItemStack>,
    pub crops: SparseLayer<Crop>,
    pub containers: SparseLayer<Container>,
}

impl ChunkExtras {
    pub fn is_empty(&self) -> bool {
        self.resources.is_empty()
            && self.items.is_empty()
            && self.crops.is_empty()
            && self.containers.is_empty()
    }
    pub fn memory_bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + self.resources.memory_bytes()
            + self.items.memory_bytes()
            + self.crops.memory_bytes()
            + self.containers.memory_bytes()
    }
}

/// Чанк 16×16. Рельеф — плотный слой со сжатием; остальные слои —
/// разреженные, для экономии памяти.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub terrain: TerrainTiles,
    /// Высоты тайлов 0..255 (0 — океан/море по умолчанию).
    pub heights: Heightmap,
    /// Объекты по линейному индексу тайла 0..256. Правило: один объект на тайл.
    pub objects: SparseLayer<WorldObject>,
    /// Ресурсы, предметы на земле, культуры и контейнеры — только у чанков с ними.
    pub(crate) extras: Option<Box<ChunkExtras>>,
}

impl Chunk {
    /// Пустой чанк: рельеф Empty, остальных слоёв нет.
    pub fn empty() -> Self {
        Self {
            terrain: TerrainTiles::uniform(TileType::Empty),
            heights: Heightmap::uniform(0),
            objects: SparseLayer::new(),
            extras: None,
        }
    }
    pub fn resources(&self) -> Option<&ResourceLayers> {
        self.extras.as_deref().map(|extras| &extras.resources)
    }
    /// Редкие слои чанка, если они когда-либо выделялись.
    pub fn extras(&self) -> Option<&ChunkExtras> {
        self.extras.as_deref()
    }
    /// Редкие слои для записи: выделяет блок при первой записи.
    pub fn extras_mut(&mut self) -> &mut ChunkExtras {
        self.extras.get_or_insert_with(Box::default).as_mut()
    }
    /// Редкие слои для изменения, только если блок уже существует.
    pub fn extras_mut_if_present(&mut self) -> Option<&mut ChunkExtras> {
        self.extras.as_deref_mut()
    }
    /// Освобождает блок редких слоёв, если все его слои пусты.
    pub fn prune_extras(&mut self) {
        if self.extras.as_ref().is_some_and(|extras| extras.is_empty()) {
            self.extras = None;
        }
    }
}
