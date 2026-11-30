// What a 2D node laying a colour over draws with when it names no material:
// kiss3d's own sprite drawing, the texture times the tint, with the overlay
// laid over last.
import package::sprite::{VertexInput, VertexOutput, vertex, sample_albedo, tint, overlaid};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    return vertex(in);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return overlaid(sample_albedo(in.uv) * tint(in));
}
