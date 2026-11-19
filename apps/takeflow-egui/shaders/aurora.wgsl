// Phase 1 of the pure-Rust UI: the aurora backdrop.
//
// This replaces the CSS in apps/takeflow/ui/styles.css (`.aurora`, `.blob-a/b/c`)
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
