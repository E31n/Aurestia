struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) edges: vec4<f32>,
}

@group(0) @binding(0) var sheet: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

@vertex fn vertex(@location(0) xyuv: vec4<f32>, @location(1) tint: vec4<f32>,
                  @location(2) edges: vec4<f32>) -> Vertex {
    return Vertex(vec4(xyuv.xy, 0.0, 1.0), xyuv.zw, tint, edges);
}

@fragment fn shade(v: Vertex) -> @location(0) vec4<f32> {
    let uv = clamp(v.uv, v.edges.xy, v.edges.zw);
    let color = textureSample(sheet, filtering, uv);
    return color * vec4(v.tint.rgb * v.tint.a, v.tint.a);
}

@vertex fn screen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corners = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
    return vec4(corners[i], 0., 1.);
}

// Filtering and blending use premultiplied pixels. GPUI wants straight BGRA.
@fragment fn output_pixel(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = textureLoad(sheet, vec2<i32>(pos.xy), 0);
    return vec4(p.bgr / max(p.a, 1. / 255.), p.a);
}
