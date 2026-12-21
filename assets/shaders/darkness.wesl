struct DarknessInput {
    @builtin(position) position: vec4<f32>,
    @location(2) uv: vec2<f32>,
}

struct DarknessMaterial {
    // x — затемнение.
    // y — максимальный радиус света.
    // z — количество активных источников.
    // w — зарезервировано.
    params: vec4<f32>,
}

@group(2) @binding(0) var<uniform> material: DarknessMaterial;

// xy — позиция в координатах камеры.
// z  — обратный квадрат радиуса.
// w  — нормализованная сила источника.
@group(2) @binding(1) var<storage, read> fire_positions: array<vec4<f32>>;

// Первый огонь с x >= x0 (нижняя граница бинарным поиском). Позиции в
// буфере отсортированы по X — см. update_darkness_overlay.
fn first_fire_at_or_after(x0: f32, count: u32) -> u32 {
    var lo = 0u;
    var hi = count;
    while (lo < hi) {
        let mid = (lo + hi) >> 1u;
        if (fire_positions[mid].x < x0) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return lo;
}

@fragment
fn fragment(in: DarknessInput) -> @location(0) vec4<f32> {
    let darkness = material.params.x;
    let count = min(u32(material.params.z), arrayLength(&fire_positions));
    if (count == 0u) {
        return vec4(0.0, 0.0, 0.0, darkness);
    }

    let radius = material.params.y;
    let max_x = in.uv.x + radius;
    var light_strength = 0.0;

    // radius — наибольший радиус источника и граница окна поиска по X.
    // После бинарного поиска достаточно идти до первого огня за окном;
    // стоимость фрагмента зависит от числа огней в его колонке.
    var i = first_fire_at_or_after(in.uv.x - radius, count);
    while (i < count) {
        let fire = fire_positions[i];
        if (fire.x > max_x) {
            break;
        }
        let delta = in.uv - fire.xy;
        let dist_sq = dot(delta, delta) * fire.z;
        if (dist_sq < 1.0) {
            let remaining = 1.0 - sqrt(dist_sq);
            light_strength = max(light_strength, remaining * remaining * fire.w);
        }
        i += 1u;
    }
    return vec4(0.0, 0.0, 0.0, darkness * (1.0 - light_strength));
}
