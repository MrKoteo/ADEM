//! Состояние сцены террейна, система `render_world`, dirty-перестройки и жизненный цикл блоков.

use super::*;

/// Построенный terrain-блок: сущность и её меш (если в блоке есть тайлы).
pub(crate) struct BuiltBlock {
    pub(crate) entity: Entity,
    /// Собственный меш блока.
    pub(crate) mesh: Option<Handle<Mesh>>,
    /// Меши декора блока (объекты/предметы, один на атлас). Их нужно
    /// освобождать вручную: Assets<Mesh> не удаляет ассет по дропу Handle.
    pub(crate) decor_meshes: Vec<Handle<Mesh>>,
    pub(crate) lod: u32,
    pub(crate) fallback: bool,
}

/// Состояние рендера мира: материал, активные блоки и переход LOD.
#[derive(Resource, Default)]
pub(crate) struct TerrainRender {
    pub(crate) material: Option<Handle<TerrainMaterial>>,
    /// Текстура 1×1 для материала, пока линзы выключены.
    pub(crate) dummy_lens_texture: Option<Handle<Image>>,
    /// Готовая сцена текущего LOD: видимые блоки.
    pub(crate) active: HashMap<BlockPos, BuiltBlock>,
    /// Строящаяся сцена нового LOD; активная остаётся на экране до её готовности.
    pub(crate) incoming: Option<IncomingLod>,
    pub(crate) lod: u32,
    /// Последний желаемый (по масштабу) LOD и сколько он держится: переход
    /// запускается только после `LOD_SETTLE_SECS`, чтобы зум колесом не
    /// перезапускал сборку сцены каждый кадр.
    pub(crate) desired_lod: u32,
    pub(crate) desired_lod_secs: f32,
    /// Общие меши placeholder-блоков (один единичный квад на вид тайла).
    pub(super) fallback_quads: FallbackQuads,
    /// Очередь dirty-рельефа между обновлениями на крупных LOD: на LOD > 2
    /// пересборки больших мешей разрежаются, остаток ждёт следующего окна.
    pending_terrain: DirtyTiles,
    /// Накопленное время с последнего обновления dirty на крупном LOD.
    dirty_flush_secs: f32,
}

/// Сцена нового LOD, достраивающаяся на фоне активной.
pub(crate) struct IncomingLod {
    pub(crate) lod: u32,
    pub(crate) blocks: HashMap<BlockPos, BuiltBlock>,
}

/// Счётчики рендера для FPS-панели:
/// события dirty по каналам, перестройки блоков, время сборки мешей,
/// число видимых блоков и спрайтов. События и время накапливаются с
/// прошлого опроса панели; панель сбрасывает их, читая. Только для
/// отладки, на симуляцию не влияет.
#[derive(Resource, Default)]
pub(crate) struct RenderMetrics {
    /// Terrain-события dirty с прошлого опроса панели.
    pub(crate) terrain_events: u32,
    /// Decor-события dirty (объекты/предметы) с прошлого опроса панели.
    pub(crate) decor_events: u32,
    /// Полных перестроек terrain-блоков с прошлого опроса панели.
    pub(crate) rebuilds: u32,
    /// Суммарное время `build_block_mesh` с прошлого опроса панели, мс.
    pub(crate) mesh_build_ms: f32,
    /// Видимых terrain-блоков на текущий кадр.
    pub(crate) visible_blocks: u32,
    /// Спрайтов-детей terrain-блоков на текущий кадр (объекты, предметы,
    /// счётчики).
    pub(crate) block_sprites: u32,
    /// Включён ли расширенный режим F3. Панель выставляет флаг; вне F3
    /// дорогие счётчики не считаются.
    pub(crate) extended: bool,
    /// Остаток до следующего пересчёта `block_sprites`, секунд.
    pub(crate) sprites_refresh_secs: f32,
}

/// Метка сущности terrain-блока.
#[derive(Component)]
pub(crate) struct TerrainBlock;

/// Перерисовывает видимые блоки мира и их деревья.
pub(crate) fn render_world(
    mut commands: Commands,
    time: Res<Time>,
    clock: Res<ClockRes>,
    mut state: ResMut<GameState>,
    mut render: ResMut<TerrainRender>,
    mut metrics: ResMut<RenderMetrics>,
    assets: TerrainAssets,
    mut sprite_assets: ResMut<crate::rendering::sprites::WorldSpriteAssets>,
    atlases: Option<Res<TextureAtlases>>,
    font: Res<UiFont>,
    camera: Query<(&Camera, &Transform, &Projection), With<WorldCamera>>,
    terrain_blocks: Query<&Children, With<TerrainBlock>>,
    mut mesh_scratch: Local<BlockMeshScratch>,
    mut mesh_pool: Local<MeshBufferPool>,
    mut visible_caches: Local<VisibleCaches>,
    mut dirty_batch: Local<Vec<TilePos>>,
) {
    let TerrainAssets {
        mut meshes,
        mut materials,
        terrain_materials,
    } = assets;
    // Мир перегенерирован: убираем обе сцены и начинаем с нуля. Очередь
    // dirty-рельефа старого мира тоже не нужна.
    if state.pending_rerender {
        state.pending_rerender = false;
        state.dirty_tiles.release();
        clear_all_blocks(&mut commands, &mut meshes, &mut render, &mut mesh_pool);
        visible_caches.active.reset_build_queue();
        visible_caches.incoming.reset_build_queue();
        render.lod = 0;
        render.desired_lod = 0;
        render.desired_lod_secs = 0.0;
        render.pending_terrain.clear();
        render.dirty_flush_secs = 0.0;
    }

    // Прямое заимствование полей `GameState`.
    let state = &mut *state;
    let Some(world) = state.world.as_ref() else {
        // Мир выгружен (идёт генерация нового): освобождаем сцену.
        if !state.saving {
            clear_all_blocks(&mut commands, &mut meshes, &mut render, &mut mesh_pool);
            visible_caches.active.reset_build_queue();
            visible_caches.incoming.reset_build_queue();
        }
        return;
    };
    let Some(material) = render.material.clone() else {
        return;
    };
    if terrain_materials.get(&material).is_none() {
        return;
    }
    let Some(atlases) = atlases else {
        return;
    };
    let Ok((camera, camera_transform, projection)) = camera.single() else {
        return;
    };
    let Projection::Orthographic(ortho) = projection else {
        return;
    };
    let show_item_counts = crate::rendering::sprites::item_counts_visible(ortho.scale);
    // Изменённые тайлы изымаются только после ранних выходов: если кадр
    // нельзя отрисовать (нет мира/материала/камеры), правки остаются в
    // состоянии и обработаются следующим кадром, а не потеряются.
    // Дальше списки «расходуются» рендером и возвращаются очищенными.
    let mut dirty = std::mem::take(&mut state.dirty_tiles);
    metrics.terrain_events += dirty.terrain.len() as u32;
    metrics.decor_events += dirty.decor.len() as u32;
    // Тряска деревьев от удара топором: смещения живут в рендере, а
    // прогресс рубки — в симуляции. Кадр точечно пересобирает декор
    // тайлов, у которых смещение изменилось (и вернувшихся в ноль).
    if sprite_assets.update_tree_shakes(world, clock.0.tick, camera_transform.rotation) {
        metrics.decor_events += sprite_assets.shaken_tiles().len() as u32;
        for &pos in sprite_assets.shaken_tiles() {
            dirty.decor(pos);
        }
    }
    // Dirty-рельеф копится в очереди и обрабатывается по бюджету. На LOD 0–2
    // правки видны сразу (меши маленькие или их немного). На дальних LOD
    // пересборка 64×64-меша дорогая и на большом мире случалась бы каждый
    // кадр — обновления разрежаются, остаток ждёт следующего окна.
    // Тайлы блоков, которых нет в сцене (за кадром/ещё не построены),
    // отбрасываются: такой блок при появлении соберётся из актуального мира.
    if !dirty.terrain.is_empty() {
        let active_step = block_tiles_for_lod(render.lod);
        let incoming_step = render
            .incoming
            .as_ref()
            .map(|incoming| block_tiles_for_lod(incoming.lod));
        for &tile in &dirty.terrain {
            let active_block = BlockPos {
                x: tile.x.div_euclid(active_step),
                y: tile.y.div_euclid(active_step),
            };
            let in_active = render.active.contains_key(&active_block);
            let in_incoming = incoming_step.is_some_and(|step| {
                let block = BlockPos {
                    x: tile.x.div_euclid(step),
                    y: tile.y.div_euclid(step),
                };
                render
                    .incoming
                    .as_ref()
                    .is_some_and(|incoming| incoming.blocks.contains_key(&block))
            });
            if !in_active && !in_incoming {
                continue;
            }
            if render.pending_terrain.terrain.len() >= MAX_PENDING_DIRTY_TERRAIN {
                render.pending_terrain.clear();
            }
            render.pending_terrain.terrain(tile);
        }
    }
    let active_lod = render.lod;
    dirty_batch.clear();
    if !render.pending_terrain.terrain.is_empty() {
        let flush = dirty_flush_rate(active_lod);
        let due = if active_lod <= 2 {
            true
        } else {
            render.dirty_flush_secs += time.delta_secs();
            render.dirty_flush_secs >= flush.interval_secs
        };
        if due {
            // На ближних LOD очередь обрабатывается целиком.
            render.dirty_flush_secs = 0.0;
            render
                .pending_terrain
                .take_terrain_batch_into(flush.tiles, &mut dirty_batch);
        }
    }
    // Точечная перестройка terrain-блоков (инструменты редактора, добыча
    // травы, растительность): блок пересобирается целиком, вместе с дочерними объектами.
    if !dirty_batch.is_empty() {
        rebuild_dirty_blocks(
            &mut commands, &mut meshes, &mut materials, &mut sprite_assets, world,
            &material, camera_transform.rotation, &atlases, &font, show_item_counts,
            dirty_batch.as_slice(), &mut render, &mut metrics,
            &mut mesh_scratch, &mut mesh_pool,
        );
    }
    // Объекты и предметы (декор) не меняют геометрию меша: достаточно
    // пересобрать дочерние спрайты затронутых блоков.
    if !dirty.decor.is_empty() {
        refresh_decor(
            &mut commands, &mut meshes, &mut materials, &mut sprite_assets, world,
            camera_transform.rotation, &atlases, &font, show_item_counts, &dirty.decor,
            &mut render,
        );
    }
    if ortho.area.width() <= 0.0 || ortho.area.height() <= 0.0 {
        state.dirty_tiles = dirty;
        return;
    }
    let Some(viewport_size) = camera.logical_viewport_size() else {
        state.dirty_tiles = dirty;
        return;
    };
    // Проверяем проекцию 3D-границ каждого блока, а не пересечения лучей
    // только по углам viewport. Это остаётся консервативным для любого
    // промежуточного рельефа и не теряет блоки при панорамировании.
    let world_tiles = world.size.tiles() as i32;
    let half_view = viewport_size * (ortho.scale * 0.5);
    let margin = VIEW_MARGIN_TILES * WORLD_TILE_SIZE;

    let raw_lod = lod_for_scale(ortho.scale);
    // Переход LOD стартует только после короткой паузы зума: иначе колесо
    // перезапускает `incoming` каждые несколько кадров и выбрасывает работу.
    if raw_lod == render.desired_lod {
        render.desired_lod_secs += time.delta_secs();
    } else {
        render.desired_lod = raw_lod;
        render.desired_lod_secs = 0.0;
    }
    let lod_settled = render.desired_lod_secs >= LOD_SETTLE_SECS;
    // Отдаление не ждёт паузы зума: новый LOD грубее (блоков в кадре в 4^ΔLOD
    // раз меньше), переключение дешёвое. С дебаунсом при быстром колесе
    // `desired_lod` сбрасывался каждый кадр, переключение не наступало вовсе,
    // и новая (выросшая) часть вида оставалась чёрной — выглядело как
    // мигание карты. Приближение по-прежнему дебаунсится: там сцена
    // строится второй, скрытой, и частые перезапуски выбрасывали бы работу.
    let lod = if lod_settled || raw_lod > render.lod {
        raw_lod
    } else {
        render.incoming.as_ref().map_or(render.lod, |inc| inc.lod)
    };

    // Управление переходом: активная сцена остаётся на экране, пока строится
    // новая. Исключение — отдаление (`lod > render.lod`): сцена нового уровня
    // грубее в 4^ΔLOD раз, и строить её отдельным слоем незачем.
    match lod_transition_for(lod, render.lod, render.incoming.as_ref().map(|inc| inc.lod)) {
        LodTransition::None | LodTransition::Continue => {}
        LodTransition::Cancel => {
            drop_incoming(&mut commands, &mut meshes, &mut render, &mut mesh_pool)
        }
        LodTransition::Start if lod > render.lod => {
            drop_incoming(&mut commands, &mut meshes, &mut render, &mut mesh_pool);
            clear_all_blocks(&mut commands, &mut meshes, &mut render, &mut mesh_pool);
            render.lod = lod;
        }
        LodTransition::Start => {
            drop_incoming(&mut commands, &mut meshes, &mut render, &mut mesh_pool);
            visible_caches.incoming.reset_build_queue();
            render.incoming = Some(IncomingLod {
                lod, blocks: HashMap::new(),
            });
        }
    }

    // Центр вида нужен только для сортировки недостроенных блоков.
    let forward = camera_transform.rotation * -Vec3::Z;
    let view_center = (camera_transform.translation
        + forward * (-camera_transform.translation.z / forward.z))
        .truncate();

    // --- Активная сцена. Размер блока зависит от её LOD: 16 тайлов на LOD 0
    // (по чанкам), 32 на LOD 1, дальше 16·2^LOD — блок всегда 16×16 ячеек. ---
    let active_step = block_tiles_for_lod(render.lod);
    let active_blocks_per_side = blocks_per_side(world_tiles, active_step);
    let active_key = VisibleKey {
        translation: camera_transform.translation,
        rotation: camera_transform.rotation,
        scale: ortho.scale,
        viewport: viewport_size,
        near: ortho.near,
        far: ortho.far,
        world_tiles,
        step: active_step,
    };
    let active_visibility_changed = ensure_visible(
        &mut visible_caches.active,
        active_key,
        active_step,
        active_blocks_per_side,
        world_tiles,
        camera_transform,
        half_view,
        margin,
        ortho.near,
        ortho.far,
    );
    if visible_caches.active.blocks.is_empty() {
        clear_all_blocks(&mut commands, &mut meshes, &mut render, &mut mesh_pool);
        visible_caches.active.reset_build_queue();
        state.dirty_tiles = dirty;
        return;
    }

    // Убираем блоки активной сцены, которые перестали быть видимыми.
    // Проверка нужна только при изменении видимой области: пока камера
    // стоит, множество видимых блоков прежнее. Во время LOD-перехода
    // невидимые блоки старой сцены тоже не нужны.
    if active_visibility_changed {
        let mut stale = std::mem::take(&mut visible_caches.stale);
        stale.clear();
        stale.extend(
            render
                .active
                .keys()
                .copied()
                .filter(|pos| !visible_caches.active.set.contains(pos)),
        );
        for pos in stale.drain(..) {
            if let Some(block) = render.active.remove(&pos) {
                despawn_block(&mut commands, &mut meshes, &mut mesh_pool, block);
            }
        }
        visible_caches.stale = stale;
    }

    // Во время перехода активную сцену не наращиваем: она всё равно будет
    // заменена целиком, а бюджет нужен на новую. Достраивание работает,
    // только когда перехода нет. Пока зум не стабилизировался и желаемый
    // LOD отличается от активного, тоже не строим.
    let stale_lod = !lod_settled && raw_lod != render.lod;
    if render.incoming.is_none() && !stale_lod {
        // Очередь сборки пересобирается только при смене видимости или после очистки сцены.
        if !visible_caches.active.pending_ready {
            let fallback_lod = render.lod;
            let cache = &mut visible_caches.active;
            cache.pending.clear();
            cache.cursor = 0;
            for block in cache.blocks.iter().copied() {
                // Новая часть viewport сразу получает placeholder.
                if !render.active.contains_key(&block) {
                    let built = build_fallback_block(
                        &mut commands,
                        &mut render,
                        &mut meshes,
                        world,
                        &material,
                        block,
                        fallback_lod,
                        atlases.tile_uv(),
                        &mut mesh_scratch.counts,
                    );
                    render.active.insert(block, built);
                }
                let needs_rebuild = render
                    .active
                    .get(&block)
                    .is_some_and(|built| built.fallback || built.lod != render.lod);
                if needs_rebuild {
                    cache.pending.push(block);
                }
            }
            // От центра экрана наружу; ключ — только для ещё не построенных.
            cache.pending.sort_unstable_by_key(|block| {
                block_distance_sq(*block, view_center, active_step).to_bits()
            });
            cache.pending_ready = true;
        }
        let budget = build_budget(active_step);
        let mut built_now = 0_usize;
        let cache = &mut visible_caches.active;
        while built_now < budget && cache.cursor < cache.pending.len() {
            let block = cache.pending[cache.cursor];
            cache.cursor += 1;
            if let Some(old) = render.active.remove(&block) {
                despawn_block(&mut commands, &mut meshes, &mut mesh_pool, old);
            }
            let built = build_block(
                &mut commands, &mut meshes, &mut materials, &mut sprite_assets, world,
                &material, camera_transform.rotation, &atlases, &font, show_item_counts,
                &mut metrics, block, render.lod, Visibility::Visible,
                &mut mesh_scratch, &mut mesh_pool,
            );
            render.active.insert(block, built);
            built_now += 1;
        }
    }

    // --- Сцена нового LOD: своя сетка блоков (сторона от LOD), своя
    // видимая область. Когда она покрывает весь вид — подменяем активную
    // одним кадром, чтобы на экране не было чёрных кусков. ---
    let mut swap_ready = false;
    if let Some(incoming_lod) = render.incoming.as_ref().map(|inc| inc.lod) {
        let incoming_step = block_tiles_for_lod(incoming_lod);
        let incoming_blocks_per_side = blocks_per_side(world_tiles, incoming_step);
        let incoming_key = VisibleKey {
            translation: camera_transform.translation,
            rotation: camera_transform.rotation,
            scale: ortho.scale,
            viewport: viewport_size,
            near: ortho.near,
            far: ortho.far,
            world_tiles,
            step: incoming_step,
        };
        let incoming_visibility_changed = ensure_visible(
            &mut visible_caches.incoming,
            incoming_key,
            incoming_step,
            incoming_blocks_per_side,
            world_tiles,
            camera_transform,
            half_view,
            margin,
            ortho.near,
            ortho.far,
        );
        // Ушедшие за экран incoming-блоки удаляем сразу.
        if incoming_visibility_changed {
            let mut stale = std::mem::take(&mut visible_caches.stale);
            stale.clear();
            {
                let incoming = render.incoming.as_ref().unwrap();
                stale.extend(
                    incoming
                        .blocks
                        .keys()
                        .copied()
                        .filter(|pos| !visible_caches.incoming.set.contains(pos)),
                );
            }
            let incoming = render.incoming.as_mut().unwrap();
            for pos in stale.drain(..) {
                if let Some(block) = incoming.blocks.remove(&pos) {
                    despawn_block(&mut commands, &mut meshes, &mut mesh_pool, block);
                }
            }
            visible_caches.stale = stale;
        }

        // Очередь недостроенных incoming-блоков: без повторного `count()` и
        // обхода уже готовых блоков каждый кадр.
        if !visible_caches.incoming.pending_ready {
            let cache = &mut visible_caches.incoming;
            cache.pending.clear();
            cache.cursor = 0;
            {
                let incoming = render.incoming.as_ref().unwrap();
                for block in cache.blocks.iter().copied() {
                    if !incoming.blocks.contains_key(&block) {
                        cache.pending.push(block);
                    }
                }
            }
            cache.pending.sort_unstable_by_key(|block| {
                block_distance_sq(*block, view_center, incoming_step).to_bits()
            });
            cache.pending_ready = true;
        }

        let budget = build_budget(incoming_step);
        let mut built_now = 0_usize;
        let mut blocks = std::mem::take(&mut render.incoming.as_mut().unwrap().blocks);
        let cache = &mut visible_caches.incoming;
        while built_now < budget && cache.cursor < cache.pending.len() {
            let block = cache.pending[cache.cursor];
            cache.cursor += 1;
            if blocks.contains_key(&block) {
                continue;
            }
            let built = build_block(
                &mut commands, &mut meshes, &mut materials, &mut sprite_assets,
                world, &material, camera_transform.rotation, &atlases, &font, show_item_counts,
                &mut metrics, block, incoming_lod, Visibility::Hidden, &mut mesh_scratch,
                &mut mesh_pool,
            );
            blocks.insert(block, built);
            built_now += 1;
        }
        swap_ready = cache.cursor >= cache.pending.len();
        render.incoming.as_mut().unwrap().blocks = blocks;
    }
    if swap_ready {
        promote_incoming(
            &mut commands,
            &mut meshes,
            &mut render,
            &mut mesh_pool,
            &visible_caches.incoming.set,
        );
    }

    // Абсолютные счётчики текущего кадра.
    metrics.visible_blocks = render.active.len() as u32;
    // Обход всех детей блоков дорог (десятки тысяч). Он нужен только для
    // расширенной панели F3 и обновляется раз в 2 секунды.
    metrics.sprites_refresh_secs -= time.delta_secs();
    if metrics.extended && metrics.sprites_refresh_secs <= 0.0 {
        metrics.sprites_refresh_secs = 2.0;
        metrics.block_sprites = render
            .active
            .values()
            .filter_map(|block| terrain_blocks.get(block.entity).ok())
            .map(|children| children.len() as u32)
            .sum();
    }
    // Возвращаем изъятые каналы очищенными, но с ёмкостями.
    dirty.clear();
    dirty.trim_excess();
    state.dirty_tiles = dirty;
}

/// Бюджет построения блоков за кадр. Стоимость меша — это в первую очередь
/// число просканированных тайлов (`step²`: вид и средняя высота каждой
/// ячейки), бюджет считается в тайлах.
/// Потолок по числу блоков держит стоимость сущностей и вершин.
fn build_budget(step: i32) -> usize {
    const TILES_PER_FRAME: i32 = 1 << 18;
    (TILES_PER_FRAME / (step * step).max(1)).clamp(1, BUILD_BLOCKS_MAX as i32) as usize
}

/// Параметры dirty-обновлений для LOD. На LOD ≤ 2 очередь обрабатывается
/// целиком и сразу; дальше — по таблице.
fn dirty_flush_rate(lod: u32) -> DirtyFlushRate {
    if lod <= 2 {
        DirtyFlushRate {
            interval_secs: 0.0,
            tiles: usize::MAX,
        }
    } else {
        DIRTY_FLUSH_RATES[((lod - 3) as usize).min(DIRTY_FLUSH_RATES.len() - 1)]
    }
}

/// Удаляет строящуюся сцену нового LOD (отмена перехода или перезапуск).
fn drop_incoming(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    render: &mut TerrainRender,
    pool: &mut MeshBufferPool,
) {
    if let Some(incoming) = render.incoming.take() {
        for (_, block) in incoming.blocks {
            despawn_block(commands, meshes, pool, block);
        }
    }
}

/// Атомарно подменяет активную сцену строящейся: старая удаляется, новая
/// становится текущей. Блоки за пределами видимой области не переносятся.
fn promote_incoming(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    render: &mut TerrainRender,
    pool: &mut MeshBufferPool,
    visible: &HashSet<BlockPos>,
) {
    let Some(incoming) = render.incoming.take() else {
        return;
    };
    for (_, block) in render.active.drain() {
        despawn_block(commands, meshes, pool, block);
    }
    for (pos, block) in incoming.blocks {
        if !visible.contains(&pos) {
            despawn_block(commands, meshes, pool, block);
        } else {
            commands.entity(block.entity).insert(Visibility::Visible);
            render.active.insert(pos, block);
        }
    }
    render.lod = incoming.lod;
}

/// Удаляет все сцены (при перегенерации мира или уходе мира с экрана).
fn clear_all_blocks(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    render: &mut TerrainRender,
    pool: &mut MeshBufferPool,
) {
    for (_, block) in render.active.drain() {
        despawn_block(commands, meshes, pool, block);
    }
    drop_incoming(commands, meshes, render, pool);
}

/// Перестраивает terrain-блоки, содержащие изменённые тайлы, и блоки справа
/// или сверху, чьи видимые боковые грани зависят от изменённой высоты.
/// Размер блока берётся из LOD сцены: на LOD 0 правка пересобирает меш
/// чанка 16×16, а не блок 64×64. Вне бюджета построения: видимость правки
/// должна быть мгновенной на ближних LOD; на дальних частые вызовы
/// разрежает очередь `pending_terrain`.
fn rebuild_dirty_blocks(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    sprite_assets: &mut crate::rendering::sprites::WorldSpriteAssets,
    world: &World,
    material: &Handle<TerrainMaterial>,
    camera_rotation: Quat,
    atlases: &TextureAtlases,
    font: &Res<UiFont>,
    show_item_counts: bool,
    dirty: &[TilePos],
    render: &mut TerrainRender,
    metrics: &mut RenderMetrics,
    scratch: &mut BlockMeshScratch,
    pool: &mut MeshBufferPool,
) {
    let active_lod = render.lod;
    rebuild_dirty_scene(
        &mut render.active,
        active_lod,
        false,
        commands,
        meshes,
        materials,
        sprite_assets,
        world,
        material,
        camera_rotation,
        atlases,
        font,
        show_item_counts,
        dirty,
        metrics,
        scratch,
        pool,
    );
    if let Some(incoming) = render.incoming.as_mut() {
        let lod = incoming.lod;
        rebuild_dirty_scene(
            &mut incoming.blocks,
            lod,
            true,
            commands,
            meshes,
            materials,
            sprite_assets,
            world,
            material,
            camera_rotation,
            atlases,
            font,
            show_item_counts,
            dirty,
            metrics,
            scratch,
            pool,
        );
    }
}

/// Пересобирает затронутые блоки одной сцены (сетка block-позиций своя).
fn rebuild_dirty_scene(
    scene: &mut HashMap<BlockPos, BuiltBlock>,
    scene_lod: u32,
    hidden: bool,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    sprite_assets: &mut crate::rendering::sprites::WorldSpriteAssets,
    world: &World,
    material: &Handle<TerrainMaterial>,
    camera_rotation: Quat,
    atlases: &TextureAtlases,
    font: &Res<UiFont>,
    show_item_counts: bool,
    dirty: &[TilePos],
    metrics: &mut RenderMetrics,
    scratch: &mut BlockMeshScratch,
    pool: &mut MeshBufferPool,
) {
    let step = block_tiles_for_lod(scene_lod);
    // Буферы берутся из scratch и возвращаются обратно после перестройки:
    // LOD-0 правки рельефа случаются часто, аллокация HashSet на каждую —
    // заметный мусор для аллокатора.
    let mut blocks = std::mem::take(&mut scratch.blocks);
    blocks.clear();
    // Не резервируем по числу всех изменённых тайлов: один блок может
    // покрывать тысячи тайлов, а сцена содержит куда меньше блоков.
    blocks.reserve(dirty.len().min(scene.len()));
    for tile in dirty {
        let block = BlockPos {
            x: tile.x.div_euclid(step),
            y: tile.y.div_euclid(step),
        };
        blocks.insert(block);
        // Изменённая высота на краю блока видна в боковой грани соседа
        // справа/сверху (камера смотрит только на −X/−Y).
        let local_x = tile.x.rem_euclid(step);
        let local_y = tile.y.rem_euclid(step);
        if local_x == step - 1 {
            blocks.insert(BlockPos { x: block.x + 1, y: block.y });
        }
        if local_y == step - 1 {
            blocks.insert(BlockPos { x: block.x, y: block.y + 1 });
        }
    }

    // Видимость задаётся при спавне: блоки incoming-сцены не должны показываться до промоушена.
    let visibility = if hidden {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };

    for pos in blocks.iter().copied() {
        // Fallback-блок — дешёвый placeholder: его заменит incoming-сцена
        // или бюджетная достройка.
        let Some(current) = scene.get(&pos) else {
            continue;
        };
        if current.fallback {
            continue;
        }
        let lod = current.lod;
        let Some(old) = scene.remove(&pos) else { continue };

        despawn_block(commands, meshes, pool, old);

        let built = build_block(
            commands, meshes, materials, sprite_assets, world, material,
            camera_rotation, atlases, font, show_item_counts, metrics, pos, lod,
            visibility, scratch, pool,
        );
        scene.insert(pos, built);
        metrics.rebuilds += 1;
        
    }
    blocks.clear();
    scratch.blocks = blocks;
}

/// Обновляет декор (объекты и предметы) блоков с изменёнными тайлами, не
/// трогая terrain-меш: изменение объекта/предмета не меняет геометрию.
/// Дети блока снимаются целиком и спавнятся заново — тот же путь, что при
/// постройке блока. Декор рисуется только на LOD ≤ `DECOR_MAX_LOD`: на
/// дальних блоках и в fallback-блоках обновлять нечего.
fn refresh_decor(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    sprite_assets: &mut crate::rendering::sprites::WorldSpriteAssets,
    world: &World,
    camera_rotation: Quat,
    atlases: &TextureAtlases,
    font: &Res<UiFont>,
    show_item_counts: bool,
    decor: &[ChunkPos],
    render: &mut TerrainRender,
) {
    refresh_decor_scene(
        &mut render.active,
        render.lod,
        commands,
        meshes,
        materials,
        sprite_assets,
        world,
        camera_rotation,
        atlases,
        font,
        show_item_counts,
        decor,
    );
    if let Some(incoming) = render.incoming.as_mut() {
        let lod = incoming.lod;
        refresh_decor_scene(
            &mut incoming.blocks,
            lod,
            commands,
            meshes,
            materials,
            sprite_assets,
            world,
            camera_rotation,
            atlases,
            font,
            show_item_counts,
            decor,
        );
    }
}

/// Пересобирает декор затронутых блоков одной сцены.
fn refresh_decor_scene(
    scene: &mut HashMap<BlockPos, BuiltBlock>,
    scene_lod: u32,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    sprite_assets: &mut crate::rendering::sprites::WorldSpriteAssets,
    world: &World,
    camera_rotation: Quat,
    atlases: &TextureAtlases,
    font: &Res<UiFont>,
    show_item_counts: bool,
    decor: &[ChunkPos],
) {
    // На дальних LOD и в fallback-сцене декор не рисуется.
    if decor.is_empty() || scene.is_empty() || !decor_visible_at(scene_lod) {
        return;
    }
    let step = block_tiles_for_lod(scene_lod);
    // Чанк (16 тайлов) всегда меньше или равен блоку (16 << LOD), и границы
    // блока выровнены по чанкам: чанк однозначно проецируется в свой блок.
    let chunks_per_block = 1_i32 << scene_lod;
    for &chunk in decor {
        let block = BlockPos {
            x: (chunk.x as i32).div_euclid(chunks_per_block),
            y: (chunk.y as i32).div_euclid(chunks_per_block),
        };
        if let Some(built) = scene.get_mut(&block) {
            refresh_block_decor(
                built, commands, meshes, materials, sprite_assets, world,
                camera_rotation, atlases, font, show_item_counts, block, step,
            );
        }
    }
}

/// Пересобирает детей одного блока (объекты и предметы на земле).
fn refresh_block_decor(
    built: &mut BuiltBlock,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    sprite_assets: &mut crate::rendering::sprites::WorldSpriteAssets,
    world: &World,
    camera_rotation: Quat,
    atlases: &TextureAtlases,
    font: &Res<UiFont>,
    show_item_counts: bool,
    block: BlockPos,
    step: i32,
) {
    if built.fallback || !decor_visible_at(built.lod) {
        return;
    }
    let Ok(mut entity) = commands.get_entity(built.entity) else {
        return;
    };
    entity.despawn_related::<Children>();
    // Старые батч-меши декора больше не используются: без явного remove
    // Assets<Mesh> копил бы их при каждой правке растительности/предметов.
    for handle in built.decor_meshes.drain(..) {
        meshes.remove(&handle);
    }
    let origin = block_origin(block, step);
    let handles = spawn_block_decor(
        &mut entity, meshes, materials, sprite_assets, world, block, step, origin, camera_rotation,
        atlases, &font.0, show_item_counts,
    );
    built.decor_meshes = handles;
}

/// Деспавнит сущность блока, возвращает буферы меша в пул и освобождает
/// сам меш. У fallback-заглушки `mesh` пуст: её меш общий и живёт в кэше.
pub(crate) fn despawn_block(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    pool: &mut MeshBufferPool,
    block: BuiltBlock,
) {
    commands.entity(block.entity).despawn();
    for handle in &block.decor_meshes {
        meshes.remove(handle);
    }
    let Some(handle) = block.mesh else {
        return;
    };
    if let Some(mesh) = meshes.remove(&handle) {
        // RENDER_WORLD-меши после extraction уже без атрибутов: возвращать в пул нечего.
        if mesh.asset_usage.contains(RenderAssetUsages::MAIN_WORLD) {
            pool.reclaim(mesh);
        }
    }
}

/// Спавнит сущность блока одним бандлом: базовые компоненты и, если у блока
/// есть меш, `Mesh3d` с материалом. Один `spawn` вместо `spawn` + два `insert`: 
/// сущность сразу попадает в целевой архетип, без промежуточных миграций 
/// (блоков сотни, на переходах LOD — пачки, + ничем не ограниченные fallback-блоки).
///
/// `MeshMaterial3d` типизирован материалом, поэтому ветки Lens/Shade разные.
/// Без меша материал не нужен: рисовать нечего.
pub(super) fn spawn_block_entity<'a>(
    commands: &'a mut Commands,
    transform: Transform,
    mesh: Option<&Handle<Mesh>>,
    material: &Handle<TerrainMaterial>,
    visibility: Visibility,
    aabb: Aabb,
) -> EntityCommands<'a> {
    // Границы блока известны из его геометрии (а не из вершин меша), поэтому
    // `NoAutoAabb` избавляет `calculate_bounds` от обхода всех вершин при
    // каждой пересборке. `Aabb` задаётся с запасом по высоте.
    let base = (transform, visibility, TerrainBlock, aabb, NoAutoAabb);
    match mesh {
        Some(mesh) => commands.spawn((
            base,
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
        )),
        None => commands.spawn(base),
    }
}

/// Строит один блок: меш по LOD, сущность с материалом и объекты блока.
fn build_block(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    sprite_assets: &mut crate::rendering::sprites::WorldSpriteAssets,
    world: &World,
    material: &Handle<TerrainMaterial>,
    camera_rotation: Quat,
    atlases: &TextureAtlases,
    font: &Res<UiFont>,
    show_item_counts: bool,
    metrics: &mut RenderMetrics,
    block: BlockPos,
    lod: u32,
    visibility: Visibility,
    scratch: &mut BlockMeshScratch,
    pool: &mut MeshBufferPool,
) -> BuiltBlock {
    // Замер времени нужен только расширенной панели F3.
    let started = metrics.extended.then(std::time::Instant::now);
    let step = block_tiles_for_lod(lod);
    let mesh = build_block_mesh_cached(
        world, block, lod, step, atlases.tile_uv(), scratch, pool,
    )
    .map(|mesh| meshes.add(mesh));
    if let Some(started) = started {
        metrics.mesh_build_ms += started.elapsed().as_secs_f32() * 1000.0;
    }
    let origin = block_origin(block, step);
    // Локальные границы меша: [0, step·тайл] по x/y и [0, MAX_WORLD_HEIGHT]
    // по z. Верхняя граница с запасом: высоты мира ограничены
    // `MAX_WORLD_HEIGHT`, поэтому отсечения видимой геометрии не будет.
    let block_size = step as f32 * WORLD_TILE_SIZE;
    let aabb = Aabb::from_min_max(
        Vec3::ZERO,
        Vec3::new(block_size, block_size, MAX_WORLD_HEIGHT),
    );

    let mut entity = spawn_block_entity(
        commands,
        Transform::from_translation(origin),
        mesh.as_ref(),
        material,
        visibility,
        aabb,
    );
    // Объекты рисуются только вплотную к камере: дальше они мельче ячейки
    // сетки, а их количество на большой карте растёт квадратично.
    let decor_meshes = if decor_visible_at(lod) {
        spawn_block_decor(
            &mut entity, meshes, materials, sprite_assets, world, block, step, origin,
            camera_rotation, atlases, &font.0, show_item_counts,
        )
    } else {
        Vec::new()
    };
    BuiltBlock {
        entity: entity.id(),
        mesh,
        decor_meshes,
        lod,
        fallback: false,
    }
}
