// A `drop_shadow2d`: the subtree's picture, drawn alone into a target the
// size of the camera's, is blurred across and then down by its alpha alone,
// and one full-screen draw lays the result under the subtree in the shadow's
// colour. `Pass` must match the struct of that name in `shadow_pass.rs`
// field for field.

struct Pass {
    // One texel along the pass's axis, in texture coordinates.
    step: vec2<f32>,
    // How far the shadow falls, in texture coordinates; zero on the second pass.
    shift: vec2<f32>,
    // The Gaussian's standard deviation in texels, the taps either side of
    // the middle, and the texels between two taps.
    sigma: f32,
    taps: f32,
    stride: f32,
    spare: f32,
    // The shadow's colour, in the film's linear light: the composite's alone.
    color: vec4<f32>,
}

@group(0) @binding(0) var t_source: texture_2d<f32>;
@group(0) @binding(1) var s_source: sampler;
@group(0) @binding(2) var<uniform> params: Pass;

struct Covering {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// One oversized triangle over the whole target.
@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> Covering {
    var out: Covering;
    let x = f32(i32(index) / 2) * 4.0 - 1.0;
    let y = f32(i32(index) & 1) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, 1.0 - (y + 1.0) * 0.5);
    return out;
}

// The alpha at `uv`, none past the target's edge: a picture running off the
// screen does not smear its last row outward.
fn coverage(uv: vec2<f32>) -> f32 {
    let inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    let a = textureSampleLevel(t_source, s_source, uv, 0.0).a;
    return select(0.0, a, inside);
}

@fragment
fn fs_blur(in: Covering) -> @location(0) vec4<f32> {
    let at = in.uv - params.shift;
    if params.sigma <= 0.0 {
        let a = coverage(at);
        return vec4<f32>(a, a, a, a);
    }
    let taps = i32(params.taps);
    let spread = 2.0 * params.sigma * params.sigma;
    var sum = 0.0;
    var total = 0.0;
    for (var i = -taps; i <= taps; i = i + 1) {
        let texels = f32(i) * params.stride;
        let weight = exp(-(texels * texels) / spread);
        sum = sum + weight * coverage(at + params.step * texels);
        total = total + weight;
    }
    let a = sum / total;
    return vec4<f32>(a, a, a, a);
}

@fragment
fn fs_composite(in: Covering) -> @location(0) vec4<f32> {
    let a = textureSampleLevel(t_source, s_source, in.uv, 0.0).a;
    return vec4<f32>(params.color.rgb, params.color.a * a);
}
