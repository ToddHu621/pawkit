// Pawkit 实时折射液态玻璃着色器（WGSL / wgpu 24，按需仅在 LiquidGlass + wgpu 路径激活）。

struct GlassUniforms {
    rect_size_radius_refract: vec4<f32>, // xy = size_px, z = radius_px, w = refract_strength
    tint_rgba: vec4<f32>,                // rgb = glass tint, a = tint opacity
    light_params: vec4<f32>,             // xy = normalized light pos, z = presence, w = alpha
};

@group(0) @binding(0)
var<uniform> u: GlassUniforms;

@group(0) @binding(1)
var backdrop_tex: texture_2d<f32>;

@group(0) @binding(2)
var backdrop_samp: sampler;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    var positions = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let p = positions[vid];
    var out: VertexOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    // NDC Y 向上，屏幕纹理 UV Y 向下
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn sd_rounded_box(p: vec2<f32>, half_size: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half_size + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn sample_frosted(uv: vec2<f32>, texel: vec2<f32>) -> vec3<f32> {
    let c0 = textureSample(backdrop_tex, backdrop_samp, clamp(uv, vec2<f32>(0.005), vec2<f32>(0.995))).rgb;
    let c1 = textureSample(backdrop_tex, backdrop_samp, clamp(uv + vec2<f32>(texel.x, 0.0), vec2<f32>(0.005), vec2<f32>(0.995))).rgb;
    let c2 = textureSample(backdrop_tex, backdrop_samp, clamp(uv - vec2<f32>(texel.x, 0.0), vec2<f32>(0.005), vec2<f32>(0.995))).rgb;
    let c3 = textureSample(backdrop_tex, backdrop_samp, clamp(uv + vec2<f32>(0.0, texel.y), vec2<f32>(0.005), vec2<f32>(0.995))).rgb;
    let c4 = textureSample(backdrop_tex, backdrop_samp, clamp(uv - vec2<f32>(0.0, texel.y), vec2<f32>(0.005), vec2<f32>(0.995))).rgb;
    return c0 * 0.36 + (c1 + c2 + c3 + c4) * 0.16;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let size = max(u.rect_size_radius_refract.xy, vec2<f32>(2.0, 2.0));
    let radius = clamp(u.rect_size_radius_refract.z, 1.0, min(size.x, size.y) * 0.5);
    let refract_str = u.rect_size_radius_refract.w;
    let half_size = size * 0.5;
    let local_p = (in.uv - vec2<f32>(0.5, 0.5)) * size;
    let dist = sd_rounded_box(local_p, half_size, radius);

    // 抗锯齿圆角遮罩
    let mask = clamp(0.5 - dist, 0.0, 1.0);
    let out_alpha = mask * clamp(u.light_params.w, 0.0, 1.0);
    if (out_alpha <= 0.003) {
        discard;
    }

    // 边缘折射透镜带（贴近胶囊边缘时平滑偏折底片 UV 并带极轻微色散）
    let rim_w = clamp(radius * 0.65, 6.0, 18.0);
    let edge_band = clamp(1.0 - (-dist) / rim_w, 0.0, 1.0);
    let normal_dir = normalize(local_p + vec2<f32>(0.0001, 0.0001));
    let refract_uv_offset = -normal_dir * (refract_str * edge_band * edge_band) / size;
    let base_uv = in.uv + refract_uv_offset;
    let disp = normal_dir * (0.0022 * edge_band);
    let texel = vec2<f32>(2.2, 2.2) / size;

    let r_col = sample_frosted(base_uv + disp, texel).r;
    let g_col = sample_frosted(base_uv, texel).g;
    let b_col = sample_frosted(base_uv - disp, texel).b;
    let refracted = vec3<f32>(r_col, g_col, b_col);

    // 与液态玻璃底色融合，并叠加光标/环境光驱动的微菲涅尔高光
    let tinted = mix(refracted, u.tint_rgba.rgb, clamp(u.tint_rgba.a, 0.08, 0.85));
    let light_vec = in.uv - u.light_params.xy;
    let light_falloff = exp(-dot(light_vec, light_vec) * 4.2) * u.light_params.z;
    let fresnel = pow(edge_band, 2.2) * (0.20 + 0.24 * light_falloff);
    let final_rgb = clamp(tinted + vec3<f32>(fresnel), vec3<f32>(0.0), vec3<f32>(1.0));

    // 预乘 Alpha 输出适配透明交换链
    return vec4<f32>(final_rgb * out_alpha, out_alpha);
}
