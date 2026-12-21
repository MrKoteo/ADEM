import bevy_pbr::render::{
    forward_io::VertexOutput,
    pbr_fragment::pbr_input_from_standard_material,
};

// Пороговые высоты в мировых единицах. Дублируют константы симуляции:
// STONE_HEIGHT=24, SNOW_HEIGHT=142 при HEIGHT_WORLD_UNIT=1.
// При тюнинге высот обновлять вместе с `simulation/generation/height.rs`.
const TERRAIN_ROCK_HEIGHT: f32 = 24.0;
const TERRAIN_SNOW_HEIGHT: f32 = 142.0;
const TERRAIN_MAX_HEIGHT: f32 = 255.0;

// Тип грани лежит в UV_1.x (0 — верх, 1 — стенка −X, 2 — стенка −Y).
const FACE_TOP: u32 = 0u;
const FACE_NEG_X: u32 = 1u;
const FACE_NEG_Y: u32 = 2u;

const LENS_SENTIENT: u32 = 1u;
const LENS_BUILDING: u32 = 2u;

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var lens_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var<uniform> lens_params: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var<uniform> sentient_tint: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var<uniform> building_tint: vec4<f32>;

/// Битовая маска линз для фрагмента. Один пиксель текстуры — один чанк.
/// Для стенки координата сдвигается внутрь тайла, которому она принадлежит.
fn terrain_lens_mask(world_xy: vec2<f32>, face: u32) -> u32 {
    let enabled = u32(round(lens_params.y));
    if enabled == 0u {
        return 0u;
    }
    var sample_pos = world_xy;
    if face == FACE_NEG_X {
        sample_pos.x += lens_params.z;
    }
    if face == FACE_NEG_Y {
        sample_pos.y += lens_params.z;
    }
    let chunk_pos = vec2<i32>(floor(sample_pos * lens_params.x));
    let dimensions = vec2<i32>(textureDimensions(lens_texture, 0));
    if any(chunk_pos < vec2<i32>(0)) || any(chunk_pos >= dimensions) {
        return 0u;
    }
    let value = textureLoad(lens_texture, vec2<u32>(chunk_pos), 0).r;
    let mask = u32(round(value * 255.0));
    return mask & enabled;
}

fn terrain_lens_tint(mask: u32) -> vec3<f32> {
    var tint = vec3<f32>(1.0);
    if mask == LENS_SENTIENT {
        tint = sentient_tint.rgb;
    } else if mask == LENS_BUILDING {
        tint = building_tint.rgb;
    } else if mask == (LENS_SENTIENT | LENS_BUILDING) {
        tint = (sentient_tint.rgb + building_tint.rgb) * 0.5;
    }
    return mix(vec3<f32>(1.0), tint, lens_params.w);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> @location(0) vec4<f32> {
    let pbr_input = pbr_input_from_standard_material(in, is_front);
    var color = pbr_input.material.base_color.rgb;
    let p = in.world_position.xyz;

    var face = FACE_TOP;
    var wall_t = 1.0;
    @if(VERTEX_UVS_B) {
        face = u32(round(in.uv_b.x));
        wall_t = in.uv_b.y;
    }

    // Линза применяется до высотного окрашивания и затенения — так же,
    // как раньше умножение vertex color внутри StandardMaterial.
    let mask = terrain_lens_mask(p.xy, face);
    let tint = terrain_lens_tint(mask);
    color *= tint;

    // Тинт по абсолютной высоте: высокогорье холоднее, вершины светлее.
    let high = smoothstep(TERRAIN_ROCK_HEIGHT, TERRAIN_SNOW_HEIGHT, p.z);
    color = mix(color, color * vec3<f32>(0.92, 0.96, 1.06), high * 0.55);
    let peak = smoothstep(TERRAIN_SNOW_HEIGHT, TERRAIN_MAX_HEIGHT, p.z);
    color = mix(color, color * vec3<f32>(1.04, 1.04, 1.07), peak * 0.35);

    // Верх не темнеет; две видимые стенки различаются яркостью. Тип грани
    // уже известен из меша, поэтому производные и нормаль не нужны.
    if face != FACE_TOP {
        let shade = select(0.70, 0.86, face == FACE_NEG_X);
        let contact = 1.0 - 0.28 * (1.0 - smoothstep(0.0, 0.20, wall_t));
        color *= shade * contact;
    }

    // Линза приглушает контраст на подсвеченных чанках. Порядок после
    // затенения важен: иначе картинка отличалась бы от прежней.
    if any(tint < vec3<f32>(0.999)) {
        color = (color - vec3<f32>(0.5)) * 0.75 + vec3<f32>(0.5);
    }

    return vec4<f32>(color, 1.0);
}
