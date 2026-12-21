// Full-screen passes: present the scene image (scaled to the window) and, for the glass
// UI, a cheap blur pyramid (dual Kawase: 4 taps down, 8 taps up per level).

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> VsOut {
    // One triangle covering the screen.
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct BlurParams {
    // xy: half-texel size of the *source*, z: offset scale
    texel: vec4<f32>,
};
@group(0) @binding(2) var<uniform> blur: BlurParams;

@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(src, samp, in.uv).rgb, 1.0);
}

@fragment
fn fs_down(in: VsOut) -> @location(0) vec4<f32> {
    let o = blur.texel.xy * blur.texel.z;
    var c = textureSample(src, samp, in.uv) * 4.0;
    c += textureSample(src, samp, in.uv + vec2<f32>(-o.x, -o.y));
    c += textureSample(src, samp, in.uv + vec2<f32>(o.x, o.y));
    c += textureSample(src, samp, in.uv + vec2<f32>(o.x, -o.y));
    c += textureSample(src, samp, in.uv + vec2<f32>(-o.x, o.y));
    return c / 8.0;
}

@fragment
fn fs_up(in: VsOut) -> @location(0) vec4<f32> {
    let o = blur.texel.xy * blur.texel.z;
    var c = textureSample(src, samp, in.uv + vec2<f32>(-o.x * 2.0, 0.0));
    c += textureSample(src, samp, in.uv + vec2<f32>(-o.x, o.y)) * 2.0;
    c += textureSample(src, samp, in.uv + vec2<f32>(0.0, o.y * 2.0));
    c += textureSample(src, samp, in.uv + vec2<f32>(o.x, o.y)) * 2.0;
    c += textureSample(src, samp, in.uv + vec2<f32>(o.x * 2.0, 0.0));
    c += textureSample(src, samp, in.uv + vec2<f32>(o.x, -o.y)) * 2.0;
    c += textureSample(src, samp, in.uv + vec2<f32>(0.0, -o.y * 2.0));
    c += textureSample(src, samp, in.uv + vec2<f32>(-o.x, -o.y)) * 2.0;
    return c / 12.0;
}
