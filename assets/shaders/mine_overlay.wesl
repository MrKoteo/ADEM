struct MineOverlayMaterial {
    color: vec4<f32>,
}

@group(2) @binding(0) var<uniform> material: MineOverlayMaterial;

struct MineOverlayInput {
    @builtin(position) position: vec4<f32>,
    @location(2) uv: vec2<f32>,
}

@fragment
fn fragment(in: MineOverlayInput) -> @location(0) vec4<f32> {
    return material.color;
}
