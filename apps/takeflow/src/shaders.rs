//! The WGSL sources for `glass`, kept as Rust strings on purpose.
//!
//! They used to be `.wgsl` files loaded with `include_str!`. Living here means the
//! whole repository is Rust: one language to read, lint and count, with no shader
//! files that a language breakdown reports separately. The text is still plain
//! WGSL — `glass` hands these strings to wgpu unchanged.

/// Phase 1 of the pure-Rust UI: the aurora backdrop.
///
/// This replaces the CSS in the old Tauri stylesheet (`.aurora`, `.blob-a/b/c`)
/// with the same three radial gradients, drawn into an offscreen texture that the
/// blur pass then softens. Colours arrive already converted to linear light, so
/// nothing here has to guess at gamma.
pub const AURORA: &str = r#"// Phase 1 of the pure-Rust UI: the aurora backdrop.
//
// This replaces the CSS in the old Tauri stylesheet (`.aurora`, `.blob-a/b/c`)
// with the same three radial gradients, drawn into an offscreen texture that the
// blur pass then softens. Colours arrive already converted to linear light, so
// nothing here has to guess at gamma.

struct Params {
    size: vec2<f32>,
    _pad0: vec2<f32>,
    // xy = centre in target pixels, z = radius in pixels, w = strength
    blob: array<vec4<f32>, 3>,
    color: array<vec4<f32>, 3>,
    top: vec4<f32>,
    mid: vec4<f32>,
    bottom: vec4<f32>,
    // x = overall alpha of the backdrop, so the acrylic underneath can show
    global: vec4<f32>,
};

@group(0) @binding(0) var<uniform> p: Params;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle covers the whole target without a vertex buffer.
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(corners[index], 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    // linear-gradient(180deg, #0b1526 0%, #0a1220 52%, #070b13 100%)
    let y = clamp(frag.y / p.size.y, 0.0, 1.0);
    var rgb = p.top.rgb;
    if (y < 0.52) {
        rgb = mix(p.top.rgb, p.mid.rgb, y / 0.52);
    } else {
        rgb = mix(p.mid.rgb, p.bottom.rgb, (y - 0.52) / 0.48);
    }

    for (var i = 0; i < 3; i = i + 1) {
        let blob = p.blob[i];
        let distance = length(frag.xy - blob.xy);
        // radial-gradient(circle, colour, transparent 68%)
        let falloff = clamp(1.0 - (distance / max(blob.z, 1.0)) / 0.68, 0.0, 1.0);
        let alpha = falloff * falloff * blob.w;
        rgb = mix(rgb, p.color[i].rgb, alpha);
    }

    return vec4<f32>(rgb, p.global.x);
}
"#;

/// Separable Gaussian blur. Run twice (horizontal, then vertical) to stand in for
/// CSS `filter: blur(90px)` on the blobs and `backdrop-filter: blur(28px)` on the
/// cards. The radius is expressed in texels of the downsampled target, so the
/// same sigma covers far more screen distance than the target resolution suggests.
pub const BLUR: &str = r#"// Separable Gaussian blur. Run twice (horizontal, then vertical) to stand in for
// CSS `filter: blur(90px)` on the blobs and `backdrop-filter: blur(28px)` on the
// cards. The radius is expressed in texels of the downsampled target, so the
// same sigma covers far more screen distance than the target resolution suggests.

// Laid out to match BlurUniforms in glass.rs exactly: 32 bytes, and deliberately
// padded with plain floats so `vec3` alignment cannot round it up to 48.
struct Params {
    dir: vec2<f32>,
    texel: vec2<f32>,
    sigma: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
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

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = frag.xy * p.texel;
    let sigma = max(p.sigma, 0.5);

    var total = vec4<f32>(0.0);
    var weight_sum = 0.0;
    for (var i = -16; i <= 16; i = i + 1) {
        let offset = f32(i);
        let weight = exp(-(offset * offset) / (2.0 * sigma * sigma));
        total += textureSampleLevel(src, samp, uv + p.dir * offset * p.texel, 0.0) * weight;
        weight_sum += weight;
    }

    return total / weight_sum;
}
"#;

/// Final pass: hand the blurred backdrop to egui.
///
/// Two rules come straight out of egui-wgpu's own shader (egui.wgsl): registered
/// textures are expected to be Rgba8Unorm holding gamma-encoded values, and the
/// blend state is premultiplied (`src_factor: One`). So the linear light that the
/// blur left behind is encoded back to sRGB and premultiplied here, once.
pub const COMPOSITE: &str = r#"// Final pass: hand the blurred backdrop to egui.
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
"#;
