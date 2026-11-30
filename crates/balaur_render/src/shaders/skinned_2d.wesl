// GPU skinning for 2D polygons. The uniform blocks below must match
// `FrameUniforms` and `ObjectUniforms` in `skinned_2d.rs` field for field.
import package::common::unpack_mat3;
import constants::MAX_JOINTS;

struct FrameUniforms {
    view_0: vec4<f32>, view_1: vec4<f32>, view_2: vec4<f32>,
    proj_0: vec4<f32>, proj_1: vec4<f32>, proj_2: vec4<f32>,
}
// Three columns per joint.
struct ObjectUniforms {
    model_0: vec4<f32>, model_1: vec4<f32>, model_2: vec4<f32>,
    color: vec4<f32>,
    scale: vec4<f32>,
    // As `overlay` and `overlay_blend` in `sprite.wesl`.
    overlay: vec4<f32>,
    overlay_blend: vec4<f32>,
    joints: array<vec4<f32>, MAX_JOINTS * 3u>,
}
@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(1) @binding(0) var<uniform> obj: ObjectUniforms;
@group(2) @binding(0) var t_albedo: texture_2d<f32>;
@group(2) @binding(1) var s_albedo: sampler;

struct VertexInput {
    @location(0) position: vec2<f32>,
    @location(1) tex_coord: vec2<f32>,
    @location(2) joints: vec4<u32>,
    @location(3) weights: vec4<f32>,
}
// One copy: an offset in the world, a tint, and a deformation between the
// node's scale and its turn, as kiss3d's own `object2d.wgsl` reads them.
struct InstanceInput {
    @location(4) offset: vec2<f32>,
    @location(5) color: vec4<f32>,
    @location(6) def_0: vec2<f32>,
    @location(7) def_1: vec2<f32>,
    // The copy's texture rectangle: min.xy, max.xy.
    @location(8) uv: vec4<f32>,
}
struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) tex_coord: vec2<f32>,
    @location(1) tint: vec4<f32>,
}

fn joint_mat(j: u32) -> mat3x3<f32> {
    let b = 3u * j;
    return unpack_mat3(obj.joints[b], obj.joints[b + 1u], obj.joints[b + 2u]);
}

@vertex
fn vs_main(vertex: VertexInput, instance: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    let p = vec3<f32>(vertex.position, 1.0);
    let total = vertex.weights.x + vertex.weights.y + vertex.weights.z + vertex.weights.w;
    var skinned = p;
    if total > 0.0 {
        skinned = vertex.weights.x * (joint_mat(vertex.joints.x) * p)
            + vertex.weights.y * (joint_mat(vertex.joints.y) * p)
            + vertex.weights.z * (joint_mat(vertex.joints.z) * p)
            + vertex.weights.w * (joint_mat(vertex.joints.w) * p);
    }
    let view = unpack_mat3(frame.view_0, frame.view_1, frame.view_2);
    let proj = unpack_mat3(frame.proj_0, frame.proj_1, frame.proj_2);
    let model = unpack_mat3(obj.model_0, obj.model_1, obj.model_2);
    let deform = mat2x2<f32>(instance.def_0, instance.def_1);
    let placed = deform * (obj.scale.xy * skinned.xy);
    let world = model * vec3<f32>(placed, 1.0) + vec3<f32>(instance.offset, 0.0);
    var projected = proj * view * world;
    projected.z = 0.0;
    out.clip_position = vec4<f32>(projected, 1.0);
    out.tex_coord = mix(instance.uv.xy, instance.uv.zw, vertex.tex_coord);
    out.tint = instance.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(t_albedo, s_albedo, in.tex_coord) * obj.color * in.tint;
    let laid = obj.overlay.rgb * mix(1.0, color.a, obj.overlay_blend.x);
    return vec4<f32>(mix(color.rgb, laid, obj.overlay.a), color.a);
}
