// Separable Gaussian blur. Run twice (horizontal, then vertical) to stand in for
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
