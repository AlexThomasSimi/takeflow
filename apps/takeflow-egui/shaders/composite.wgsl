// Final pass: hand the blurred backdrop to egui.
//
// Two rules come straight out of egui-wgpu's own shader (egui.wgsl): registered
// textures are expected to be Rgba8Unorm holding gamma-encoded values, and the
// blend state is premultiplied (`src_factor: One`). So the linear light that the
// blur left behind is encoded back to sRGB and premultiplied here, once.

// src_size / output_size. This pass draws at window resolution while reading the
// 1/6-scale blurred target, so the sample coordinate has to be scaled down or the
// whole backdrop collapses into the top-left corner.
struct Params {
    scale: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(corners[index], 0.0, 1.0);
}

fn gamma_from_linear(rgb: vec3<f32>) -> vec3<f32> {
    let below = rgb * 12.92;
    let above = 1.055 * pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(above, below, rgb < vec3<f32>(0.0031308));
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let sampled = textureSampleLevel(src, samp, frag.xy * p.scale, 0.0);
    let alpha = clamp(sampled.a, 0.0, 1.0);
    let encoded = gamma_from_linear(clamp(sampled.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    return vec4<f32>(encoded * alpha, alpha);
}
