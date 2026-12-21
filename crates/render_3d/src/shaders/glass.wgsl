// Liquid-glass HUD panels, drawn over the 3D scene before the UI content.
//
// Each panel is a rounded rectangle (SDF). Inside it we show the *blurred* scene,
// frosted with a tint for legibility, plus:
//   * refraction near the rim ("liquid" lens): the background is pulled along the
//     surface normal, strongest at the edge (High quality only),
//   * a specular rim light from the top-left and a faint inner edge,
//   * a soft drop shadow outside the panel.
// Mode 1 (Low) skips the blur pyramid and just tints the sharp scene heavily.

struct Globals {
    screen: vec4<f32>,  // xy size in px, z mode (1 tint, 2 blur, 3 liquid), w scale (px per point)
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var blurred: texture_2d<f32>;
@group(0) @binding(2) var sharp: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

struct Inst {
    @location(0) rect: vec4<f32>,   // x0, y0, x1, y1 in px
    @location(1) params: vec4<f32>, // radius px, dark (0/1), opacity, unused
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) px: vec2<f32>,
    @location(1) rect: vec4<f32>,
    @location(2) params: vec4<f32>,
};

@vertex
fn vs_panel(@builtin(vertex_index) vi: u32, inst: Inst) -> VsOut {
    // Quad grown by the shadow margin.
    let m = 18.0 * g.screen.w;
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let c = corners[vi];
    let lo = inst.rect.xy - vec2<f32>(m);
    let hi = inst.rect.zw + vec2<f32>(m);
    let px = mix(lo, hi, c);
    var o: VsOut;
    o.pos = vec4<f32>(px.x / g.screen.x * 2.0 - 1.0, 1.0 - px.y / g.screen.y * 2.0, 0.0, 1.0);
    o.px = px;
    o.rect = inst.rect;
    o.params = inst.params;
    return o;
}

fn sd_round_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

@fragment
fn fs_panel(in: VsOut) -> @location(0) vec4<f32> {
    let center = (in.rect.xy + in.rect.zw) * 0.5;
    let half = (in.rect.zw - in.rect.xy) * 0.5;
    let r = min(in.params.x, min(half.x, half.y));
    let p = in.px - center;
    let d = sd_round_box(p, half, r);
    let s = g.screen.w;
    let mode = g.screen.z;
    let dark = in.params.y;

    // Sample both textures up front (uniform control flow).
    let uv = in.px / g.screen.xy;
    // Surface normal from the SDF gradient (pointing outward).
    let e = 1.0;
    let grad = normalize(vec2<f32>(
        sd_round_box(p + vec2<f32>(e, 0.0), half, r) - sd_round_box(p - vec2<f32>(e, 0.0), half, r),
        sd_round_box(p + vec2<f32>(0.0, e), half, r) - sd_round_box(p - vec2<f32>(0.0, e), half, r),
    ) + vec2<f32>(1e-5));
    let bezel = 16.0 * s;
    let edge = clamp(-d / bezel, 0.0, 1.0); // 0 at the rim, 1 inside the bezel
    let lens = select(0.0, 1.0, mode > 2.5) * pow(1.0 - edge, 2.0) * 22.0 * s;
    let refr_uv = (in.px + grad * lens) / g.screen.xy;
    let back_blur = textureSample(blurred, samp, refr_uv).rgb;
    let back_sharp = textureSample(sharp, samp, uv).rgb;

    // Outside the panel: soft shadow only.
    if (d > 0.0) {
        let shadow = (1.0 - smoothstep(0.0, 16.0 * s, d)) * 0.16 * in.params.z;
        return vec4<f32>(0.0, 0.0, 0.0, shadow);
    }

    var back = select(back_blur, back_sharp, mode < 1.5);
    // Slightly richer colour through the glass, like real frosted glass.
    back = mix(vec3<f32>(luminance(back)), back, 1.12);
    let tint = mix(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.05, 0.05, 0.06), dark);
    // Low mode has no blur, so it needs a much stronger tint to keep text readable.
    let tint_amt = select(mix(0.52, 0.5, dark), mix(0.84, 0.8, dark), mode < 1.5);
    var col = mix(back, tint, tint_amt);

    // Rim light (top-left key light) and a faint inner edge line.
    let rim = pow(1.0 - edge, 4.0) * max(dot(-grad, normalize(vec2<f32>(0.55, 0.8))), 0.0);
    col += vec3<f32>(rim * mix(0.45, 0.28, dark));
    let line = (1.0 - smoothstep(0.0, 1.5 * s, -d)) * mix(0.35, 0.18, dark);
    col = mix(col, vec3<f32>(1.0), line);
    // Gentle vertical sheen.
    col += vec3<f32>(0.04 * (1.0 - (in.px.y - in.rect.y) / max(half.y * 2.0, 1.0))) * (1.0 - dark * 0.5);

    // Anti-aliased edge.
    let cover = clamp(0.5 - d, 0.0, 1.0);
    return vec4<f32>(col, cover * in.params.z);
}
