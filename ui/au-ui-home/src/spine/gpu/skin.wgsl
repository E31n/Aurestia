struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) edges: vec4<f32>,
    @location(3) @interpolate(flat) material: u32,
}

@group(0) @binding(0) var sheet: texture_2d<f32>;
@group(0) @binding(1) var flow0: texture_2d<f32>;
@group(0) @binding(2) var flow1: texture_2d<f32>;
@group(0) @binding(3) var weight: texture_2d<f32>;
@group(0) @binding(4) var dissolve0: texture_2d<f32>;
@group(0) @binding(5) var dissolve1: texture_2d<f32>;
@group(0) @binding(6) var ramp: texture_2d<f32>;
@group(0) @binding(7) var filtering: sampler;
@group(0) @binding(8) var<storage,read> materials: array<array<vec4f,20>>;

@vertex fn vertex(@location(0) xyuv: vec4<f32>, @location(1) tint: vec4<f32>,
                  @location(2) edges: vec4<f32>, @builtin(instance_index) material: u32) -> Vertex {
    return Vertex(vec4(xyuv.xy, 0.0, 1.0), xyuv.zw, tint, edges, material);
}

fn wrap(x: f32, mode: u32) -> f32 {
    if mode == 1u { return fract(x); }
    if mode == 2u { return 1.-abs(2.*fract(x*0.5)-1.); }
    return clamp(x,0.,1.);
}

fn fetch(tex: texture_2d<f32>, uv: vec2f, mode: f32) -> vec4f {
    let xy = vec2f(wrap(uv.x,u32(mode)&3u),1.-wrap(uv.y,u32(mode)>>2u));
    return textureSampleLevel(tex,filtering,xy,0.);
}

fn transform_uv(uv: vec2f, st: vec4f) -> vec2f { return uv*st.xy+st.zw; }

fn dissolve(tex: texture_2d<f32>, uv: vec2f, mode: f32, mask: vec4f, alpha: f32) -> f32 {
    let amount = select(mask.x,1.-alpha,mask.z>0.);
    let border = max(mask.y,0.00001);
    let red = fetch(tex,select(uv,fract(uv),mask.w>0.),mode).r;
    return clamp((red-amount)/border+1.-round(amount+0.5),0.,1.);
}

@fragment fn shade(v: Vertex) -> @location(0) vec4<f32> {
    let dx=dpdx(v.uv);
    let dy=dpdy(v.uv);
    if v.material==0u {
        let uv = clamp(v.uv, v.edges.xy, v.edges.zw);
        let color = textureSampleGrad(sheet, filtering, uv, dx, dy);
        return color * vec4(v.tint.rgb * v.tint.a, v.tint.a);
    }
    let p = materials[v.material];
    var uv = v.uv;
    if p[14].x==0. { uv.y=1.-uv.y; }
    var flow=p[13].xy;
    if p[7].y>=0. { flow+=(fetch(flow0,transform_uv(uv,p[1]),p[7].y).rg-p[9].xy)*p[9].zw; }
    if p[7].z>=0. { flow+=(fetch(flow1,transform_uv(uv,p[2]),p[7].z).rg-p[10].xy)*p[10].zw; }
    if p[7].w>=0. { flow*=fetch(weight,transform_uv(uv,p[3]),p[7].w).r; }
    let raw=p[14].y>0.;
    var main_uv=transform_uv(uv,p[0])+flow*p[13].z*select(vec2f(1.),p[0].xy,raw);
    if p[14].z>0. { main_uv=fract(main_uv); }
    let coord=vec2f(wrap(main_uv.x,u32(p[7].x)&3u),1.-wrap(main_uv.y,u32(p[7].x)>>2u));
    let tex=textureSampleGrad(sheet,filtering,coord,dx*p[0].xy,dy*p[0].xy);
    var tint=v.tint;
    let d=flow*p[13].w;
    if p[8].x>=0. {
        tint.a*=dissolve(dissolve0,transform_uv(uv,p[4])+d*select(vec2f(1.),p[4].xy,raw),p[8].x,p[11],v.tint.a);
    }
    if p[8].y>=0. {
        tint.a*=dissolve(dissolve1,transform_uv(uv,p[5])+d*select(vec2f(1.),p[5].xy,raw),p[8].y,p[12],v.tint.a);
    }
    if p[8].z>=0. { tint*=fetch(ramp,transform_uv(uv,p[6]),p[8].z); }
    let alpha=clamp(tex.a*tint.a,0.,1.);
    return vec4f(tex.rgb*tint.rgb*alpha*(1.+p[14].w),alpha);
}

struct Strip {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) row: u32,
}

@vertex fn screen(@builtin(vertex_index) i: u32, @builtin(instance_index) row: u32) -> Strip {
    let corners = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
    return Strip(vec4(corners[i], 0., 1.), row);
}

// Filtering and blending use premultiplied pixels. GPUI wants straight BGRA.
@fragment fn output_pixel(strip: Strip) -> @location(0) vec4<f32> {
    let p = textureLoad(sheet, vec2<i32>(strip.position.xy) + vec2<i32>(0, i32(strip.row)), 0);
    return vec4(p.bgr / max(p.a, 1. / 255.), p.a);
}
