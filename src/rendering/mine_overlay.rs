//! Подсветка территории шахты: зелёные существующие проходы, жёлтые
//! допустимые и красные заблокированные (вода/лава) кандидаты туннеля,
//! белый крестик на выбранной секции. Рисуется поверх затемнения шахты.

use bevy::asset::RenderAssetUsages;
use bevy::camera::Camera2d;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d};

use crate::app::state::GameState;
use crate::rendering::isometric::{WORLD_TILE_SIZE, height_to_world};
use crate::simulation::mine;
use crate::simulation::{PackedTilePos, TilePos, World};
use crate::ui::mine_menu::MineUi;

const OVERLAY_SHADER_PATH: &str = "shaders/mine_overlay.wesl";

/// Глубина в координатах оверлей-камеры: ближе затемнения (-1.0).
const OVERLAY_Z: f32 = -0.5;

/// Сдвиг сортировки прозрачных 2D-материалов: затемнение имеет 0, поэтому
/// подсветка всегда рисуется после него, независимо от порядка обхода мешей.
const OVERLAY_DEPTH_BIAS: f32 = 1.0;

const SLOT_GREEN_FILL: usize = 0;
const SLOT_GREEN_BORDER: usize = 1;
const SLOT_YELLOW_FILL: usize = 2;
const SLOT_YELLOW_BORDER: usize = 3;
const SLOT_RED_FILL: usize = 4;
const SLOT_RED_BORDER: usize = 5;
const SLOT_CROSS: usize = 6;
const SLOT_COUNT: usize = 7;

const FILL_ALPHA: f32 = 0.25;
const BORDER_WIDTH_FRAC: f32 = 0.06;
const CROSS_WIDTH_FRAC: f32 = 0.045;

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(crate) struct MineOverlayMaterial {
    #[uniform(0)]
    color: Vec4,
}

impl Material2d for MineOverlayMaterial {
    fn fragment_shader() -> ShaderRef {
        OVERLAY_SHADER_PATH.into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
    fn depth_bias(&self) -> f32 {
        OVERLAY_DEPTH_BIAS
    }
}

#[derive(Default)]
struct OverlaySlot {
    entity: Option<Entity>,
    mesh: Option<Handle<Mesh>>,
    material: Option<Handle<MineOverlayMaterial>>,
}

#[derive(Resource, Default)]
pub(crate) struct MineOverlay {
    slots: [OverlaySlot; SLOT_COUNT],
    last_state: Option<OverlayState>,
    last_fast: Option<FastKey>,
    last_camera: Option<(Vec3, Quat)>,
}

#[derive(PartialEq)]
struct OverlayState {
    world_epoch: u64,
    territory: Vec<TilePos>,
    yellow: Vec<TilePos>,
    red: Vec<TilePos>,
    selected: TilePos,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FastKey {
    world_epoch: u64,
    mine: TilePos,
    selected: Option<PackedTilePos>,
    placing: bool,
    tunnels: usize,
}

#[derive(Component)]
pub(crate) struct MineOverlayEntity;

struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            positions: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Добавляет квадрат по четырём мировым углам, переводя их в координаты
    /// оверлей-камеры; выравнивает обход, чтобы лицевая сторона смотрела в камеру.
    fn push_world_quad(&mut self, corners: [Vec3; 4], inverse: &Mat4) {
        let mut points: [Vec3; 4] = std::array::from_fn(|index| {
            let mut point = inverse.transform_point3(corners[index]);
            point.z = OVERLAY_Z;
            point
        });
        let area = (points[1].x - points[0].x) * (points[2].y - points[0].y) - (points[1].y - points[0].y) * (points[2].x - points[0].x);
        if area < 0.0 {
            points.swap(1, 3);
        }
        let base = self.positions.len() as u32;
        for point in points {
            self.positions.push([point.x, point.y, point.z]);
            self.uvs.push([0.0, 0.0]);
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn push_tile_fill(&mut self, world: &World, pos: TilePos, inverse: &Mat4) {
        let corners = tile_corners(world, pos);
        self.push_world_quad(corners, inverse);
    }

    fn push_tile_border(&mut self, world: &World, pos: TilePos, inverse: &Mat4) {
        let [bl, br, tr, tl] = tile_corners(world, pos);
        let t = BORDER_WIDTH_FRAC;
        let lerp = |a: Vec3, b: Vec3, t: f32| a + (b - a) * t;
        // Полосы рамки не перекрываются: нижняя и верхняя на всю ширину, боковые — между ними.
        let bl_top = lerp(bl, tl, t);
        let br_top = lerp(br, tr, t);
        let tl_bottom = lerp(tl, bl, t);
        let tr_bottom = lerp(tr, br, t);
        let inner_bl = lerp(bl_top, br_top, t);
        let inner_br = lerp(br_top, bl_top, t);
        let inner_tr = lerp(tr_bottom, tl_bottom, t);
        let inner_tl = lerp(tl_bottom, tr_bottom, t);
        self.push_world_quad([bl, br, br_top, bl_top], inverse);
        self.push_world_quad([tl_bottom, tr_bottom, tr, tl], inverse);
        self.push_world_quad([bl_top, inner_bl, inner_tl, tl_bottom], inverse);
        self.push_world_quad([inner_br, br_top, tr_bottom, inner_tr], inverse);
    }

    fn push_tile_cross(&mut self, world: &World, pos: TilePos, inverse: &Mat4) {
        let [bl, br, tr, tl] = tile_corners(world, pos);
        let width = CROSS_WIDTH_FRAC * WORLD_TILE_SIZE;
        self.push_diagonal(bl, tr, width, inverse);
        self.push_diagonal(br, tl, width, inverse);
    }

    fn push_diagonal(&mut self, a: Vec3, b: Vec3, width: f32, inverse: &Mat4) {
        let dir = Vec2::new(b.x - a.x, b.y - a.y);
        let length = dir.length();
        if length <= f32::EPSILON {
            return;
        }
        let normal = Vec2::new(-dir.y, dir.x) / length * (width * 0.5);
        let offset = Vec3::new(normal.x, normal.y, 0.0);
        self.push_world_quad([a - offset, b - offset, b + offset, a + offset], inverse);
    }

    fn into_mesh(self) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        mesh.insert_indices(Indices::U32(self.indices));
        mesh
    }
}

#[cfg(test)]
pub(crate) fn test_tile_overlay_meshes(
    world: &World,
    pos: TilePos,
) -> ((Vec<[f32; 3]>, Vec<u32>), (Vec<[f32; 3]>, Vec<u32>)) {
    let inverse = Mat4::IDENTITY;
    let mut fill = MeshBuilder::new();
    fill.push_tile_fill(world, pos, &inverse);
    let mut border = MeshBuilder::new();
    border.push_tile_border(world, pos, &inverse);
    ((fill.positions, fill.indices), (border.positions, border.indices))
}

fn tile_corners(world: &World, pos: TilePos) -> [Vec3; 4] {
    let x0 = pos.x as f32 * WORLD_TILE_SIZE;
    let y0 = pos.y as f32 * WORLD_TILE_SIZE;
    let x1 = x0 + WORLD_TILE_SIZE;
    let y1 = y0 + WORLD_TILE_SIZE;
    let z = height_to_world(world.height_or(pos, crate::simulation::SEA_LEVEL));
    [
        Vec3::new(x0, y0, z),
        Vec3::new(x1, y0, z),
        Vec3::new(x1, y1, z),
        Vec3::new(x0, y1, z),
    ]
}

fn slot_materials(
    materials: &mut Assets<MineOverlayMaterial>,
    overlay: &mut MineOverlay,
) {
    let colors = [
        (SLOT_GREEN_FILL, Vec4::new(0.20, 0.90, 0.25, FILL_ALPHA)),
        (SLOT_GREEN_BORDER, Vec4::new(0.20, 1.00, 0.25, 1.0)),
        (SLOT_YELLOW_FILL, Vec4::new(0.95, 0.85, 0.20, FILL_ALPHA)),
        (SLOT_YELLOW_BORDER, Vec4::new(1.00, 0.88, 0.20, 1.0)),
        (SLOT_RED_FILL, Vec4::new(0.95, 0.25, 0.25, FILL_ALPHA)),
        (SLOT_RED_BORDER, Vec4::new(1.00, 0.25, 0.25, 1.0)),
        (SLOT_CROSS, Vec4::new(1.00, 1.00, 1.00, 0.95)),
    ];
    for (slot, color) in colors {
        if overlay.slots[slot].material.is_none() {
            overlay.slots[slot].material = Some(materials.add(MineOverlayMaterial { color }));
        }
    }
}

fn set_slot_mesh(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    overlay: &mut MineOverlay,
    slot: usize,
    builder: MeshBuilder,
    camera_transform: &Transform,
) {
    let state = &mut overlay.slots[slot];
    if builder.is_empty() {
        if let Some(entity) = state.entity {
            commands.entity(entity).insert(Visibility::Hidden);
        }
        return;
    }
    let entity = match state.entity {
        Some(entity) => {
            if let Some(handle) = state.mesh.as_ref()
                && let Some(mut mesh) = meshes.get_mut(handle)
            {
                *mesh = builder.into_mesh();
            }
            entity
        }
        None => {
            let mesh = meshes.add(builder.into_mesh());
            state.mesh = Some(mesh.clone());
            let material = state.material.clone().expect("overlay material initialized");
            let entity = commands
                .spawn((
                    Mesh2d(mesh),
                    MeshMaterial2d(material),
                    *camera_transform,
                    Visibility::Hidden,
                    MineOverlayEntity,
                ))
                .id();
            state.entity = Some(entity);
            entity
        }
    };
    commands.entity(entity).insert(Visibility::Visible);
}

pub(crate) fn update_mine_overlay(
    mut commands: Commands,
    state: Res<GameState>,
    mine_ui: Option<Res<MineUi>>,
    camera: Query<&Transform, (With<Camera2d>, Without<MineOverlayEntity>)>,
    mut overlay: ResMut<MineOverlay>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<MineOverlayMaterial>>,
    mut transforms: Query<&mut Transform, With<MineOverlayEntity>>,
) {
    let Ok(camera_transform) = camera.single() else {
        return;
    };
    let pose = (camera_transform.translation, camera_transform.rotation);
    let pose_changed = overlay.last_camera != Some(pose);

    let world = state.world.as_ref();
    let selected_raw = state.controlled.and_then(|actor| {
        let world = world?;
        let mine_pos = mine::inside_mine(world, actor)?;
        let selected = world
            .entities
            .get(actor)?
            .mind
            .as_ref()
            .and_then(|mind| mind.mine_selection);
        Some((world, mine_pos, selected))
    });
    let Some((world, mine_pos, selected_raw)) = selected_raw else {
        if overlay.last_state.is_some() || pose_changed {
            for slot in &mut overlay.slots {
                if let Some(entity) = slot.entity {
                    commands.entity(entity).insert(Visibility::Hidden);
                }
            }
        }
        if pose_changed {
            for slot in &overlay.slots {
                if let Some(entity) = slot.entity
                    && let Ok(mut transform) = transforms.get_mut(entity)
                {
                    *transform = *camera_transform;
                }
            }
        }
        overlay.last_state = None;
        overlay.last_fast = None;
        overlay.last_camera = Some(pose);
        return;
    };
    let placing = mine_ui.as_ref().is_some_and(|ui| ui.placing_tunnel);
    let fast = FastKey {
        world_epoch: state.world_epoch,
        mine: mine_pos,
        selected: selected_raw,
        placing,
        tunnels: world.mines.len(),
    };
    if !pose_changed && overlay.last_fast == Some(fast) {
        return;
    }
    overlay.last_fast = Some(fast);

    let territory = mine::mine_territory(world, mine_pos);
    let selected = selected_raw
        .map(PackedTilePos::unpack)
        .filter(|pos| territory.contains(pos))
        .unwrap_or(mine_pos);
    let (yellow, red) = if placing {
        let mut yellow = Vec::new();
        let mut red = Vec::new();
        for candidate in mine::mine_tunnel_candidates(world, mine_pos) {
            if candidate.allowed {
                yellow.push(candidate.pos);
            } else {
                red.push(candidate.pos);
            }
        }
        (yellow, red)
    } else {
        (Vec::new(), Vec::new())
    };
    let next = OverlayState {
        world_epoch: state.world_epoch,
        territory,
        yellow,
        red,
        selected,
    };
    if !pose_changed && overlay.last_state.as_ref() == Some(&next) {
        return;
    }
    overlay.last_state = Some(next);
    overlay.last_camera = Some(pose);
    slot_materials(&mut materials, &mut overlay);

    let overlay_state = overlay.last_state.as_ref().expect("just set");
    let inverse = camera_transform.to_matrix().inverse();

    let mut green_fill = MeshBuilder::new();
    let mut green_border = MeshBuilder::new();
    for &tile in &overlay_state.territory {
        green_fill.push_tile_fill(world, tile, &inverse);
        green_border.push_tile_border(world, tile, &inverse);
    }
    let mut yellow_fill = MeshBuilder::new();
    let mut yellow_border = MeshBuilder::new();
    for &tile in &overlay_state.yellow {
        yellow_fill.push_tile_fill(world, tile, &inverse);
        yellow_border.push_tile_border(world, tile, &inverse);
    }
    let mut red_fill = MeshBuilder::new();
    let mut red_border = MeshBuilder::new();
    for &tile in &overlay_state.red {
        red_fill.push_tile_fill(world, tile, &inverse);
        red_border.push_tile_border(world, tile, &inverse);
    }
    let mut cross = MeshBuilder::new();
    cross.push_tile_cross(world, overlay_state.selected, &inverse);

    let builders = [
        green_fill,
        green_border,
        yellow_fill,
        yellow_border,
        red_fill,
        red_border,
        cross,
    ];
    for (slot, builder) in builders.into_iter().enumerate() {
        set_slot_mesh(
            &mut commands,
            &mut meshes,
            &mut overlay,
            slot,
            builder,
            camera_transform,
        );
    }
    if pose_changed {
        for slot in &overlay.slots {
            if let Some(entity) = slot.entity
                && let Ok(mut transform) = transforms.get_mut(entity)
            {
                *transform = *camera_transform;
            }
        }
    }
}
