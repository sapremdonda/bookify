// Book renderer: one pipeline, material chosen per draw.
//   0 = page paper (PDF texture, two-sided: front / back)
//   1 = cover cloth
//   2 = paper block edges
//   3 = desk

struct Globals {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,     // xyz towards the light, w diffuse intensity
    light_color: vec4<f32>,   // rgb, w specular strength
    ambient: vec4<f32>,       // rgb, w gutter AO strength
    paper_tint: vec4<f32>,    // rgb multiply for page images, w contrast
    lamp: vec4<f32>,          // xyz position, w intensity
    lamp_color: vec4<f32>,    // rgb, w range
    shadow_rows: vec4<f32>,   // turning sheet x-footprint: bottom (min,max), top (min,max)
    shadow_params: vec4<f32>, // x strength, y softness, z page height, w page width
    book_extent: vec4<f32>,   // xy cover half extents, z cover thickness, w unused
};

struct Object {
    color: vec4<f32>,
    // x material, y receives turn shadow, z back-face brightness, w unused
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var samp: sampler;
@group(1) @binding(0) var<uniform> obj: Object;
@group(2) @binding(0) var tex_front: texture_2d<f32>;
@group(3) @binding(0) var tex_back: texture_2d<f32>;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.world = v.pos;
    o.normal = v.normal;
    o.uv = v.uv;
    o.clip = g.view_proj * vec4<f32>(v.pos, 1.0);
    return o;
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn shade(n: vec3<f32>, world: vec3<f32>, base: vec3<f32>, spec_k: f32) -> vec3<f32> {
    let l = normalize(g.light_dir.xyz);
    // Wrapped diffuse: paper scatters light, so faces turned slightly away aren't black.
    let ndl = dot(n, l);
    let diff = clamp((ndl + 0.25) / 1.25, 0.0, 1.0) * g.light_dir.w;
    let view = normalize(g.camera_pos.xyz - world);
    let h = normalize(l + view);
    let spec = pow(max(dot(n, h), 0.0), 24.0) * g.light_color.w * spec_k;

    let to_lamp = g.lamp.xyz - world;
    let dist = length(to_lamp);
    let ll = to_lamp / max(dist, 1e-4);
    let range = g.lamp_color.w;
    let atten = g.lamp.w / (1.0 + (dist * dist) / (range * range));
    let lamp = clamp((dot(n, ll) + 0.2) / 1.2, 0.0, 1.0) * atten * g.lamp_color.rgb;

    return base * (g.ambient.rgb + g.light_color.rgb * diff + lamp) + g.light_color.rgb * spec;
}

// Soft shadow the turning sheet casts on the pages beneath it (1 = unshadowed).
// Analytic: uses the sheet's X footprint on its bottom and top rows (computed on the CPU)
// rather than a shadow map, so it costs a few ALU ops and never aliases.
// TODO(shader polish): replace with a small shadow map rendered from the key light (or a
// screen-space contact shadow) so curled corners cast correctly shaped shadows.
fn turn_shadow(world: vec3<f32>) -> f32 {
    let strength = g.shadow_params.x;
    if (strength <= 0.0) {
        return 1.0;
    }
    let t = clamp(world.y / g.shadow_params.z + 0.5, 0.0, 1.0);
    let lo = mix(g.shadow_rows.x, g.shadow_rows.z, t);
    let hi = mix(g.shadow_rows.y, g.shadow_rows.w, t);
    let d = max(lo - world.x, world.x - hi); // < 0 underneath the sheet
    let soft = g.shadow_params.y;
    var occ: f32;
    if (d > 0.0) {
        occ = 0.65 * (1.0 - smoothstep(0.0, soft, d));        // penumbra outside
    } else {
        occ = mix(0.65, 1.0, smoothstep(0.0, soft * 1.5, -d)); // umbra underneath
    }
    return 1.0 - strength * occ;
}

fn sd_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    // Sample both page textures up front: texture sampling must stay in uniform control flow.
    let front_c = textureSample(tex_front, samp, in.uv);
    let back_c = textureSample(tex_back, samp, vec2<f32>(1.0 - in.uv.x, in.uv.y));

    let material = u32(obj.params.x + 0.5);
    var n = normalize(in.normal);
    if (!is_front) {
        n = -n;
    }
    let page_w = g.shadow_params.w;
    var base = obj.color.rgb;
    var spec_k = 0.0;
    var occlusion = 1.0;

    switch material {
        case 0u: {
            var c = select(back_c.rgb * obj.params.z, front_c.rgb, is_front);
            // Night mode: compress contrast so black text on bright paper is easier on the eyes.
            // TODO(shader polish): optional true "inverted" night mode (light text on dark
            // paper) that keeps images un-inverted, e.g. by detecting saturated regions.
            let paper = g.paper_tint.rgb;
            c = mix(vec3<f32>(0.5), c, g.paper_tint.w) + (1.0 - g.paper_tint.w) * 0.25;
            base = c * paper;
            // Subtle paper fibre.
            let fibre = value_noise(in.uv * vec2<f32>(380.0, 520.0));
            base *= 0.985 + 0.03 * fibre;
            // Spine crease: pages darken as they curve into the gutter.
            let spine_d = length(vec2<f32>(in.world.x, in.world.z * 0.5));
            let crease = smoothstep(0.0, 0.14 * page_w, spine_d);
            occlusion = mix(1.0 - g.ambient.w, 1.0, crease);
            // Faint darkening along the fore-edge.
            let edge_d = page_w - abs(in.world.x);
            occlusion *= mix(0.93, 1.0, smoothstep(0.0, 0.03, edge_d));
            spec_k = 1.0;
        }
        case 1u: {
            // Book cloth: fine weave + mottling.
            let p = in.world.xy * 900.0;
            let weave = 0.5 + 0.5 * sin(p.x) * sin(p.y);
            let mottle = value_noise(in.world.xy * 18.0);
            base = obj.color.rgb * (0.86 + 0.1 * weave + 0.12 * mottle);
            spec_k = 0.4;
        }
        case 2u: {
            // Stacked sheets seen edge-on: fine horizontal striations.
            let layers = value_noise(vec2<f32>(in.world.z * 2600.0, (in.world.x + in.world.y) * 3.0));
            base = obj.color.rgb * (0.82 + 0.16 * layers);
            occlusion = mix(0.75, 1.0, smoothstep(0.0, 0.01, in.world.z));
        }
        default: {
            // Desk: long wood-like streaks + soft contact shadow around the book.
            let grain = value_noise(vec2<f32>(in.world.x * 1.5, in.world.y * 30.0));
            let streak = value_noise(vec2<f32>(in.world.x * 0.4, in.world.y * 4.0));
            base = obj.color.rgb * (0.8 + 0.25 * grain + 0.2 * streak);
            let sd = sd_box(in.world.xy, g.book_extent.xy);
            occlusion = mix(0.35, 1.0, smoothstep(-0.01, 0.14, sd));
        }
    }

    if (obj.params.y > 0.5) {
        occlusion *= turn_shadow(in.world);
    }

    let lit = shade(n, in.world, base, spec_k) * occlusion;
    return vec4<f32>(lit, 1.0);
}
