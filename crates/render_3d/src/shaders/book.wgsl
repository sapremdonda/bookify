// Book + study room renderer: one pipeline, material chosen per draw.
//   0 paper (PDF texture, two-sided)   1 cover cloth   2 paper block edges
//   3 desk top (wood + book contact shadow)   4 plaster   5 floor planks
//   6 wood / painted wood   7 fabric   8 window (outdoor sky & weather)
//   9 desk-lamp glow   10 ceiling-light glow   11 painted metal / ceramic
//
// Lighting (no shadow maps, all analytic):
//   * sun/moon: only where the ray towards it passes through the window opening,
//     which gives a soft patch of sunlight on the desk, floor and walls,
//   * skylight: the window treated as an area light,
//   * desk lamp: spot light with a soft cone,  * ceiling light: point light,
//   * ambient: sky bounce + light bounce (computed on the CPU).

struct Globals {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,    // xyz, w time (s)
    sun_dir: vec4<f32>,       // xyz towards sun/moon, w night 0..1
    sun_color: vec4<f32>,     // rgb intensity, w lightning flash
    sky_zenith: vec4<f32>,    // rgb, w cloud cover
    sky_horizon: vec4<f32>,   // rgb, w fog
    weather: vec4<f32>,       // x rain, y snow
    ambient: vec4<f32>,       // rgb, w gutter AO strength
    window_light: vec4<f32>,  // rgb skylight through the window
    window_rect: vec4<f32>,   // x0, x1, z0, z1
    window_misc: vec4<f32>,   // x glass plane y, y exposure, z detail (0 basic, 1 normal, 2 full)
    lamp_pos: vec4<f32>,      // xyz, w intensity
    lamp_color: vec4<f32>,    // rgb, w range
    lamp_dir: vec4<f32>,      // xyz, w cos(cone)
    ceil_pos: vec4<f32>,      // xyz, w intensity
    ceil_color: vec4<f32>,    // rgb, w range
    paper_tint: vec4<f32>,    // rgb, w contrast
    shadow_rows: vec4<f32>,   // turning sheet x-footprint: bottom (min,max), top (min,max)
    shadow_params: vec4<f32>, // x strength, y softness, z page height, w page width
    book_extent: vec4<f32>,   // xy cover half extents
};

const MAX_MARKS: u32 = 64u;

struct Object {
    color: vec4<f32>,
    // x material, y receives turn shadow, z back-face brightness
    params: vec4<f32>,
    // x marks on the front face, y on the back face (stored after the front ones)
    counts: vec4<f32>,
    // page-space rects (x0, y0, x1, y1; y from the top)
    marks: array<vec4<f32>, MAX_MARKS>,
    // rgb, w = kind (0 highlight, 1 search, 2 selection, 3 sticky note)
    mark_colors: array<vec4<f32>, MAX_MARKS>,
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
    @location(3) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.world = v.pos;
    o.normal = v.normal;
    o.uv = v.uv;
    o.color = v.color;
    o.clip = g.view_proj * vec4<f32>(v.pos, 1.0);
    return o;
}

// ------------------------------------------------------------------ noise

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

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    // Fewer octaves at lower quality levels.
    let octaves = 3 + i32(g.window_misc.z);
    for (var i = 0; i < octaves; i++) {
        v += a * value_noise(q);
        q = q * 2.03 + vec2<f32>(17.1, 9.2);
        a *= 0.5;
    }
    return v;
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// ------------------------------------------------------------------ lighting

// How much of a straight line from `p` towards `dir` passes through the window opening
// (soft-edged), i.e. whether the sun/moon is visible from `p`.
fn through_window(p: vec3<f32>, dir: vec3<f32>) -> f32 {
    if (dir.y <= 0.02) {
        return 0.0;
    }
    let s = (g.window_misc.x - p.y) / dir.y;
    if (s <= 0.0) {
        return 0.0;
    }
    let hit = p + dir * s;
    let soft = 0.06 + s * 0.02;
    let r = g.window_rect;
    let inside_x = smoothstep(r.x - soft, r.x + soft, hit.x) * (1.0 - smoothstep(r.y - soft, r.y + soft, hit.x));
    let inside_z = smoothstep(r.z - soft, r.z + soft, hit.z) * (1.0 - smoothstep(r.w - soft, r.w + soft, hit.z));
    // Window bars (centre mullion + transom) cast thin shadows too.
    let mx = (r.x + r.y) * 0.5;
    let tz = r.z + (r.w - r.z) * 0.68;
    let bars = smoothstep(0.03, 0.08 + s * 0.01, abs(hit.x - mx)) * smoothstep(0.03, 0.08 + s * 0.01, abs(hit.z - tz));
    return inside_x * inside_z * bars;
}

fn light(n: vec3<f32>, p: vec3<f32>, base: vec3<f32>, spec_k: f32) -> vec3<f32> {
    let view = normalize(g.camera_pos.xyz - p);
    var diffuse = g.ambient.rgb * (1.0 + g.sun_color.w * 1.5);
    var specular = vec3<f32>(0.0);

    // Sun or moon through the window.
    let l_sun = normalize(g.sun_dir.xyz);
    let sun_vis = through_window(p, l_sun);
    if (sun_vis > 0.0) {
        let ndl = max(dot(n, l_sun), 0.0);
        diffuse += g.sun_color.rgb * ndl * sun_vis;
        specular += g.sun_color.rgb * pow(max(dot(n, normalize(l_sun + view)), 0.0), 48.0) * sun_vis * 0.3;
    }

    // Skylight: the window as a soft area light.
    let r = g.window_rect;
    let wc = vec3<f32>((r.x + r.y) * 0.5, g.window_misc.x, (r.z + r.w) * 0.5);
    let to_w = wc - p;
    let dw = length(to_w);
    let lw = to_w / max(dw, 1e-3);
    let area = (r.y - r.x) * (r.w - r.z);
    let facing = max(lw.y, 0.0); // the window faces −Y into the room
    let sky = g.window_light.rgb * area * facing * (dot(n, lw) * 0.5 + 0.5) / (3.0 + dw * dw) * 1.6;
    diffuse += sky + vec3<f32>(0.25, 0.27, 0.32) * g.sun_color.w * facing;

    // Desk lamp (spot).
    let to_l = g.lamp_pos.xyz - p;
    let dl = length(to_l);
    let ll = to_l / max(dl, 1e-3);
    let cone = smoothstep(g.lamp_dir.w, g.lamp_dir.w + 0.25, dot(-ll, normalize(g.lamp_dir.xyz)));
    let lamp_att = g.lamp_pos.w * 1.7 / (1.0 + dl * dl / (g.lamp_color.w * g.lamp_color.w));
    let lamp_spill = 0.12; // light escaping the shade's sides/top
    let lamp_k = lamp_att * mix(lamp_spill, 1.0, cone);
    diffuse += g.lamp_color.rgb * lamp_k * clamp((dot(n, ll) + 0.15) / 1.15, 0.0, 1.0);
    specular += g.lamp_color.rgb * lamp_k * pow(max(dot(n, normalize(ll + view)), 0.0), 32.0) * 0.25;

    // Ceiling light.
    let to_c = g.ceil_pos.xyz - p;
    let dc = length(to_c);
    let lc = to_c / max(dc, 1e-3);
    let ceil_att = g.ceil_pos.w * 3.0 / (1.0 + dc * dc / (g.ceil_color.w * g.ceil_color.w));
    diffuse += g.ceil_color.rgb * ceil_att * clamp((dot(n, lc) + 0.1) / 1.1, 0.0, 1.0);

    return base * diffuse + specular * spec_k;
}

// ------------------------------------------------------------------ outdoors

fn sky_color(d: vec3<f32>) -> vec3<f32> {
    let night = g.sun_dir.w;
    let up = clamp(d.z, 0.0, 1.0);
    var col = mix(g.sky_horizon.rgb, g.sky_zenith.rgb, pow(up, 0.55));
    let sun = normalize(g.sun_dir.xyz);
    let cloud = g.sky_zenith.w;
    let t = g.camera_pos.w;

    // Sun or moon disc + glow.
    let cosang = dot(d, sun);
    let disc_size = mix(0.9996, 0.9993, night);
    let disc = smoothstep(disc_size - 0.0002, disc_size, cosang);
    let glow = pow(max(cosang, 0.0), mix(24.0, 400.0, night)) * mix(0.5, 0.15, night);
    let body = mix(vec3<f32>(1.6, 1.4, 1.1), vec3<f32>(0.9, 0.95, 1.1), night);
    col += (body * disc + g.sun_color.rgb * glow * 0.4) * (1.0 - cloud * 0.9);

    // Stars.
    if (night > 0.3 && d.z > 0.0) {
        let sp = d.xy / (d.z + 0.3) * 220.0;
        let cell = floor(sp);
        let star = step(0.985, hash21(cell)) * smoothstep(0.35, 0.0, length(fract(sp) - 0.5));
        col += vec3<f32>(star * (night - 0.3) * 1.4 * (1.0 - cloud));
    }

    // Clouds: fbm on a plane above, drifting.
    if (d.z > 0.0) {
        let cp = d.xy / (d.z + 0.12) * 1.4 + vec2<f32>(t * 0.012, t * 0.004);
        let n = fbm(cp);
        let cover = smoothstep(1.05 - cloud * 0.9, 1.25 - cloud * 0.6, n + cloud * 0.35);
        let lit = mix(vec3<f32>(1.0), g.sun_color.rgb * 0.5 + g.sky_horizon.rgb * 0.6, 0.35);
        let cloud_col = mix(lit * mix(0.95, 0.55, cloud), vec3<f32>(0.04, 0.045, 0.06), night);
        col = mix(col, cloud_col, cover * smoothstep(0.0, 0.08, d.z));
    }

    // Distant hills, with a few lit windows at night. From the train they slide past;
    // the cabin looks out on taller mountains.
    let theme = u32(g.window_light.w + 0.5);
    let az = atan2(d.x, d.y) + select(0.0, t * 0.012, theme == 4u);
    let mountains = select(1.0, 2.6, theme == 3u);
    let hill = 0.05 + (0.045 * fbm(vec2<f32>(az * 3.0, 1.0)) + 0.02 * sin(az * 5.0)) * mountains;
    if (d.z < hill) {
        let haze = smoothstep(-0.2, hill, d.z);
        var ground = mix(season_ground(vec2<f32>(az * 4.0, d.z * 40.0)), g.sky_horizon.rgb * 0.7, haze * 0.6);
        ground *= mix(1.0, 0.08, night);
        if (night > 0.4) {
            let lp = vec2<f32>(az * 300.0, d.z * 600.0);
            let band = smoothstep(hill - 0.002, hill - 0.012, d.z) * smoothstep(hill - 0.09, hill - 0.04, d.z);
            let lights = step(0.9985, hash21(floor(lp))) * band;
            ground += vec3<f32>(1.0, 0.75, 0.4) * lights * (night - 0.4) * 2.0;
        }
        // Snow on the cabin's mountain tops.
        if (theme == 3u) {
            let cap = smoothstep(hill - 0.03, hill - 0.005, d.z) * smoothstep(0.1, 0.16, hill);
            ground = mix(ground, vec3<f32>(0.85, 0.87, 0.92) * mix(1.0, 0.1, night), cap);
        }
        col = ground;
    }
    col = scenery(d, theme, night, t, col);

    // Fog / rain haze.
    let haze_amt = clamp(g.sky_horizon.w + g.weather.x * 0.35, 0.0, 0.95);
    col = mix(col, g.sky_horizon.rgb * 0.9 + vec3<f32>(0.02), haze_amt * (1.0 - up * 0.5));
    // Lightning.
    col += vec3<f32>(0.35, 0.38, 0.45) * g.sun_color.w;
    return col;
}

// What each room looks out on, in front of the hills: a street of shops and flats
// (café), pine forest (cabin), telegraph poles and fields rushing by (train).
fn scenery(d: vec3<f32>, theme: u32, night: f32, t: f32, col_in: vec3<f32>) -> vec3<f32> {
    var col = col_in;
    let az = atan2(d.x, d.y);
    if (theme == 2u) {
        // Buildings across the street.
        let block = floor(az * 9.0);
        let h = 0.18 + 0.22 * hash21(vec2<f32>(block, 3.0));
        if (d.z < h) {
            let tint = vec3<f32>(0.55, 0.38, 0.3) * (0.7 + 0.5 * hash21(vec2<f32>(block, 7.0)));
            var facade = tint * mix(luminance(g.sky_horizon.rgb) * 1.3 + 0.05, 0.05, night);
            let cell = vec2<f32>(fract(az * 9.0) * 6.0, d.z * 26.0);
            let win = step(0.25, fract(cell.x)) * step(fract(cell.x), 0.75) * step(0.3, fract(cell.y)) * step(fract(cell.y), 0.8);
            let lit = step(0.55, hash21(floor(cell) + vec2<f32>(block * 13.0, 1.0)));
            let glass = mix(g.sky_horizon.rgb * 0.5, vec3<f32>(1.0, 0.78, 0.45) * lit * 1.4, night);
            facade = mix(facade, glass, win * step(0.04, d.z));
            // Pavement and road at the bottom.
            facade = mix(facade, vec3<f32>(0.3, 0.3, 0.32) * mix(1.0, 0.15, night), step(d.z, 0.04));
            col = facade;
        }
    } else if (theme == 3u) {
        // Pine trees: rows of jagged triangles near the horizon.
        let x = az * 40.0;
        let i = floor(x);
        let fx = abs(fract(x) - 0.5) * 2.0;
        let tree_h = 0.07 + 0.08 * hash21(vec2<f32>(i, 5.0));
        let top = tree_h * (1.0 - fx);
        if (d.z < top) {
            let snow = g.weather.w * step(0.5, fract(d.z * 60.0 + fx * 3.0));
            var tree = vec3<f32>(0.05, 0.11, 0.07) * (0.6 + luminance(g.sky_horizon.rgb)) * mix(1.0, 0.15, night);
            tree = mix(tree, vec3<f32>(0.8, 0.82, 0.86) * mix(1.0, 0.12, night), snow * 0.6);
            col = tree;
        }
    } else if (theme == 4u) {
        // Telegraph poles flick past, with wires dipping between them.
        let x = az * 2.2 + t * 0.7;
        let px = fract(x);
        let pole = smoothstep(0.012, 0.004, abs(px - 0.5)) * step(d.z, 0.32);
        let sag = 0.27 - 0.04 * sin(px * 3.14159);
        let wire = smoothstep(0.0025, 0.0, abs(d.z - sag)) + smoothstep(0.0025, 0.0, abs(d.z - sag + 0.03));
        let dark = vec3<f32>(0.08, 0.07, 0.06) * mix(1.0, 0.3, night);
        col = mix(col, dark, clamp(pole + wire * 0.7, 0.0, 1.0));
        // The near embankment blurs by.
        if (d.z < 0.02) {
            let streak = value_noise(vec2<f32>(az * 30.0 + t * 8.0, d.z * 40.0));
            col = season_ground(vec2<f32>(az * 4.0 + t, 3.0)) * (0.6 + 0.3 * streak) * mix(1.0, 0.12, night);
        }
    }
    return col;
}

// Hillside colour through the year (weather.z: 0 spring, 1 summer, 2 autumn, 3 winter),
// whitened by lying snow (weather.w).
fn season_ground(p: vec2<f32>) -> vec3<f32> {
    let s = g.weather.z;
    let spring = vec3<f32>(0.13, 0.21, 0.08);
    let summer = vec3<f32>(0.1, 0.16, 0.06);
    let patches = fbm(p * 1.7);
    let autumn = mix(vec3<f32>(0.24, 0.12, 0.04), vec3<f32>(0.3, 0.2, 0.05), patches);
    let winter = vec3<f32>(0.11, 0.1, 0.09);
    let k = fract(s);
    var c: vec3<f32>;
    if (s < 1.0) {
        c = mix(spring, summer, k);
    } else if (s < 2.0) {
        c = mix(summer, autumn, k);
    } else if (s < 3.0) {
        c = mix(autumn, winter, k);
    } else {
        c = mix(winter, spring, k);
    }
    let snow = clamp(g.weather.w * (0.75 + 0.5 * patches), 0.0, 1.0);
    return mix(c, vec3<f32>(0.78, 0.8, 0.85), snow);
}

// Falling rain streaks / snow flakes outside, seen through the glass (a few depth layers).
fn precipitation(gp: vec2<f32>, d: vec3<f32>, t: f32) -> vec3<f32> {
    var acc = vec3<f32>(0.0);
    let rain = g.weather.x;
    let snow = g.weather.y;
    let light_lvl = luminance(g.sky_horizon.rgb) + 0.05 + g.sun_color.w;
    let layers = 1 + i32(g.window_misc.z);
    for (var k = 0; k < layers; k++) {
        let depth = 1.0 + f32(k) * 1.7;
        let p = gp * (6.0 / depth) + d.xz * depth * 0.4;
        if (rain > 0.0) {
            let q = vec2<f32>(p.x * 7.0 + p.y * 0.35, p.y * 0.7 + t * (9.0 / depth));
            let col = floor(q.x);
            let streak = step(0.92, hash21(vec2<f32>(col, floor(q.y + hash21(vec2<f32>(col, 3.0)) * 7.0))));
            let fx = abs(fract(q.x) - 0.5);
            acc += vec3<f32>(streak * smoothstep(0.08, 0.0, fx) * rain * 0.35 * light_lvl / depth);
        }
        if (snow > 0.0) {
            let drift = vec2<f32>(sin(t * 0.7 + f32(k)) * 0.4, t * (0.9 / depth));
            let q = p * 3.0 + drift;
            let cell = floor(q);
            let h = hash21(cell + f32(k) * 13.0);
            let centre = vec2<f32>(0.5 + 0.35 * sin(h * 40.0 + t), 0.5 + 0.35 * cos(h * 27.0));
            let flake = step(0.55, h) * smoothstep(0.12 / depth + 0.04, 0.0, length(fract(q) - centre));
            acc += vec3<f32>(flake * snow * (0.6 + light_lvl) / depth);
        }
    }
    return acc;
}

// Autumn leaves or spring blossom drifting past on dry days: colour and coverage.
fn drifting(gp: vec2<f32>, t: f32) -> vec4<f32> {
    let s = g.weather.z;
    let autumn = clamp(1.0 - abs(s - 2.0) * 1.5, 0.0, 1.0);
    let spring = clamp(1.0 - min(abs(s), abs(s - 4.0)) * 2.0, 0.0, 1.0);
    let amt = max(autumn, spring) * (1.0 - g.weather.x) * (1.0 - g.weather.y) * (1.0 - g.sun_dir.w * 0.7);
    if (amt < 0.01) {
        return vec4<f32>(0.0);
    }
    let q = gp * vec2<f32>(1.3, 1.3) + vec2<f32>(t * 0.3 + sin(t * 0.4) * 0.6, t * 0.4);
    let cell = floor(q);
    let h = hash21(cell + vec2<f32>(5.0, 9.0));
    let wob = vec2<f32>(sin(t * 2.3 + h * 30.0), cos(t * 1.7 + h * 21.0)) * 0.18;
    let c = fract(q) - vec2<f32>(0.5) - wob;
    let leaf = step(0.7, h) * smoothstep(0.075, 0.045, length(c * vec2<f32>(1.0, 1.6 + 0.8 * sin(t * 3.0 + h * 9.0))));
    let col = mix(vec3<f32>(0.95, 0.72, 0.8), mix(vec3<f32>(0.55, 0.16, 0.03), vec3<f32>(0.7, 0.42, 0.05), h), autumn);
    let light = 0.25 + luminance(g.sky_horizon.rgb) * 0.9;
    return vec4<f32>(col * light, leaf * amt);
}

// Raindrops sitting on / running down the glass.
fn glass_drops(gp: vec2<f32>, t: f32) -> f32 {
    let rain = g.weather.x;
    if (rain <= 0.0 || g.window_misc.z < 0.5) {
        return 0.0;
    }
    let q = gp * vec2<f32>(9.0, 6.0);
    let cell = floor(q);
    let h = hash21(cell);
    let run = fract(t * 0.05 * (0.3 + h) + h);
    let centre = vec2<f32>(0.2 + 0.6 * hash21(cell + 7.0), 1.0 - run);
    let drop = smoothstep(0.14, 0.05, length((fract(q) - centre) * vec2<f32>(1.0, 0.7)));
    return drop * step(0.45, h) * rain;
}

fn window_view(p: vec3<f32>) -> vec3<f32> {
    let d = normalize(p - g.camera_pos.xyz);
    let t = g.camera_pos.w;
    let gp = vec2<f32>(p.x, p.z);
    var col = sky_color(d);
    col += precipitation(gp, d, t);
    let leaves = drifting(gp, t);
    col = mix(col, leaves.rgb, leaves.a);
    // Drops refract a brighter, blurred view and catch the room light.
    let drops = glass_drops(gp, t);
    col = mix(col, sky_color(normalize(d + vec3<f32>(0.0, 0.0, 0.08))) * 1.3 + g.lamp_color.rgb * g.lamp_pos.w * 0.05, drops * 0.7);
    // Each drop holds a tiny bright point of the lamp (and ceiling light), strongest at
    // night when there is little light outside to compete.
    if (drops > 0.0) {
        let sparkle = glass_drops(gp + vec2<f32>(0.012, -0.018), t) * drops;
        let room_light = g.lamp_color.rgb * g.lamp_pos.w * 1.4 + g.ceil_color.rgb * g.ceil_pos.w * 0.5;
        col += room_light * pow(sparkle, 3.0) * (0.35 + g.sun_dir.w);
    }
    // Faint reflection of the lit room on the glass at night.
    col += (g.ambient.rgb * 0.4 + g.lamp_color.rgb * g.lamp_pos.w * 0.03) * g.sun_dir.w;
    return col;
}

// ------------------------------------------------------------------ book helpers

fn turn_shadow(world: vec3<f32>) -> f32 {
    let strength = g.shadow_params.x;
    if (strength <= 0.0) {
        return 1.0;
    }
    let t = clamp(world.y / g.shadow_params.z + 0.5, 0.0, 1.0);
    let lo = mix(g.shadow_rows.x, g.shadow_rows.z, t);
    let hi = mix(g.shadow_rows.y, g.shadow_rows.w, t);
    let d = max(lo - world.x, world.x - hi);
    let soft = g.shadow_params.y;
    var occ: f32;
    if (d > 0.0) {
        occ = 0.65 * (1.0 - smoothstep(0.0, soft, d));
    } else {
        occ = mix(0.65, 1.0, smoothstep(0.0, soft * 1.5, -d));
    }
    return 1.0 - strength * occ;
}

// Highlights, search matches, the live selection and sticky notes, painted on the paper.
fn apply_marks(paper: vec3<f32>, uv_in: vec2<f32>, is_front: bool) -> vec3<f32> {
    var c = paper;
    let nf = u32(obj.counts.x + 0.5);
    let nb = u32(obj.counts.y + 0.5);
    let first = select(nf, 0u, is_front);
    let count = select(nb, nf, is_front);
    // The back face's page image is mirrored.
    let uv = select(vec2<f32>(1.0 - uv_in.x, uv_in.y), uv_in, is_front);
    for (var i = 0u; i < count; i++) {
        let r = obj.marks[first + i];
        let m = obj.mark_colors[first + i];
        let kind = u32(m.w + 0.5);
        // Ink bleeds a little past the glyph boxes, like a real highlighter.
        let pad = select(vec2<f32>(0.002, 0.003), vec2<f32>(0.0), kind == 3u);
        let inside = uv.x >= r.x - pad.x && uv.x <= r.z + pad.x && uv.y >= r.y - pad.y && uv.y <= r.w + pad.y;
        if (!inside) {
            continue;
        }
        switch kind {
            // On dark-ink pages a multiply would vanish: glow instead.
            case 0u: { c = mix(c * m.rgb, c * 0.7 + m.rgb * 0.32, g.window_misc.w); }
            case 1u: { c = mix(mix(c, c * m.rgb, 0.85), c * 0.6 + m.rgb * 0.4, g.window_misc.w); }
            case 2u: { c = mix(c, m.rgb, 0.35); }
            default: {
                // Sticky note: paper colour, a darker band at the top, faint ruled lines.
                let lv = (uv.y - r.y) / max(r.w - r.y, 1e-4);
                var note = m.rgb;
                note *= mix(0.86, 1.0, smoothstep(0.0, 0.16, lv));
                let rule = fract(lv * 7.0);
                note *= 1.0 - 0.12 * (1.0 - smoothstep(0.0, 0.07, abs(rule - 0.5))) * step(0.22, lv);
                c = note;
            }
        }
    }
    return c;
}

fn sd_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}

// ------------------------------------------------------------------ fragment

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    // Sample both page textures up front: sampling must stay in uniform control flow.
    let front_c = textureSample(tex_front, samp, in.uv);
    let back_c = textureSample(tex_back, samp, vec2<f32>(1.0 - in.uv.x, in.uv.y));

    let material = u32(obj.params.x + 0.5);
    var n = normalize(in.normal);
    if (!is_front) {
        n = -n;
    }
    let page_w = g.shadow_params.w;
    let tint = in.color.rgb * obj.color.rgb;
    var base = tint;
    var spec_k = 0.0;
    var occlusion = 1.0;
    var emissive = vec3<f32>(0.0);
    let w = in.world;

    switch material {
        case 0u: {
            if (obj.params.w > 0.5) {
                // Cover art: the first page printed on the cover, as it is.
                base = front_c.rgb * 0.97;
                spec_k = 0.25;
                break;
            }
            var c = select(back_c.rgb * obj.params.z, front_c.rgb, is_front);
            c = mix(vec3<f32>(0.5), c, g.paper_tint.w) + (1.0 - g.paper_tint.w) * 0.25;
            base = c * g.paper_tint.rgb;
            if (g.window_misc.z > 0.5) {
                base *= 0.985 + 0.03 * value_noise(in.uv * vec2<f32>(380.0, 520.0));
            }
            let ink = g.window_misc.w;
            if (ink > 0.001) {
                // Dark ink: flip lightness but keep colour, then map onto warm
                // near-black paper with soft cream ink.
                let l = dot(base, vec3<f32>(0.2126, 0.7152, 0.0722));
                let flipped = clamp(base - vec3<f32>(l) + vec3<f32>(1.0 - l), vec3<f32>(0.0), vec3<f32>(1.0));
                let dark = mix(vec3<f32>(0.035, 0.032, 0.03), vec3<f32>(0.78, 0.72, 0.62), flipped);
                base = mix(base, dark, ink);
            }
            base = apply_marks(base, in.uv, is_front);
            let spine_d = length(vec2<f32>(w.x, w.z * 0.5));
            occlusion = mix(1.0 - g.ambient.w, 1.0, smoothstep(0.0, 0.14 * page_w, spine_d));
            occlusion *= mix(0.93, 1.0, smoothstep(0.0, 0.03, page_w - abs(w.x)));
            spec_k = 0.15;
        }
        case 1u: {
            let p = w.xy * 900.0;
            let weave = 0.5 + 0.5 * sin(p.x) * sin(p.y);
            base = tint * (0.86 + 0.1 * weave + 0.12 * value_noise(w.xy * 18.0));
            let wear = obj.params.w;
            if (wear > 0.001) {
                // Well-read books: rubbed, paler corners and edges, and a few scuffs.
                let ext = g.book_extent.xy;
                let edge = min(ext.x - abs(w.x), ext.y - abs(w.y));
                let corner = length(max(abs(w.xy) - ext + vec2<f32>(0.06), vec2<f32>(0.0)));
                let rub = (1.0 - smoothstep(0.0, 0.025, edge)) * 0.6 + smoothstep(0.0, 0.05, corner);
                let scuff = smoothstep(0.62, 0.85, value_noise(w.xy * 23.0 + vec2<f32>(7.0)));
                let pale = base * 0.55 + vec3<f32>(0.2, 0.18, 0.15);
                base = mix(base, pale, clamp(wear * (rub * 0.8 + scuff * 0.35), 0.0, 0.85));
            }
            spec_k = 0.1;
        }
        case 2u: {
            let layers = value_noise(vec2<f32>(w.z * 2600.0, (w.x + w.y) * 3.0));
            base = tint * (0.82 + 0.16 * layers);
            occlusion = mix(0.75, 1.0, smoothstep(-0.02, 0.01, w.z));
        }
        case 3u: {
            // Desk top: wood grain + soft contact shadow around the book.
            let grain = value_noise(vec2<f32>(w.x * 1.5, w.y * 30.0));
            let streak = value_noise(vec2<f32>(w.x * 0.4, w.y * 4.0));
            base = tint * (0.8 + 0.25 * grain + 0.2 * streak);
            // A shut book only covers the right half (w = how shut, 0..1).
            let shut = g.book_extent.w * 0.5;
            let ext = g.book_extent.xy;
            let sd = sd_box(w.xy - vec2<f32>(ext.x * shut, 0.0), vec2<f32>(ext.x * (1.0 - shut), ext.y));
            occlusion = select(1.0, mix(0.35, 1.0, smoothstep(-0.01, 0.14, sd)), n.z > 0.5);
            spec_k = 0.25;
        }
        case 4u: {
            // Plaster: faint mottling; darker in corners.
            base = tint * vec3<f32>(0.86, 0.83, 0.77) * (0.96 + 0.05 * value_noise(w.xz * 3.0 + w.yy));
        }
        case 5u: {
            // Floor planks running along Y.
            let plank_w = 0.7;
            let row = floor(w.x / plank_w);
            let along = w.y + hash21(vec2<f32>(row, 1.0)) * 13.0;
            let seg = floor(along / 5.0);
            let shade = 0.82 + 0.3 * hash21(vec2<f32>(row, seg));
            let grain = value_noise(vec2<f32>(w.x * 12.0, along * 0.8));
            let seam = smoothstep(0.0, 0.03, fract(w.x / plank_w)) * smoothstep(0.0, 0.02, fract(along / 5.0));
            base = vec3<f32>(0.5, 0.32, 0.18) * tint * shade * (0.85 + 0.25 * grain) * mix(0.55, 1.0, seam);
            spec_k = 0.3;
        }
        case 6u: {
            let grain = value_noise(vec2<f32>((w.x + w.y) * 2.0, w.z * 18.0));
            base = vec3<f32>(0.42, 0.27, 0.16) * tint * (0.85 + 0.25 * grain);
            spec_k = 0.2;
        }
        case 7u: {
            let weave = 0.92 + 0.08 * value_noise((w.xy + w.zz) * 60.0);
            base = tint * weave;
        }
        case 8u: {
            // The window shows the outdoors directly (unlit, emissive). Exposure applies
            // partially, so a sunny window still glows when your eyes are adapted indoors.
            let outside = window_view(w) * pow(g.window_misc.y, 0.5);
            return vec4<f32>(outside / (1.0 + luminance(outside) * 0.25), 1.0);
        }
        case 9u: {
            let glow = g.lamp_color.rgb * g.lamp_pos.w;
            base = vec3<f32>(0.9, 0.88, 0.82);
            emissive = glow * 3.0;
        }
        case 10u: {
            base = vec3<f32>(0.95);
            emissive = g.ceil_color.rgb * g.ceil_pos.w * 2.5;
        }
        case 12u: {
            // Fire: flickering orange, hotter (yellower) low down.
            let t = g.camera_pos.w;
            let flick = 0.65 + 0.35 * value_noise(vec2<f32>(t * 6.0 + w.y * 3.0, w.z * 4.0 - t * 5.0));
            let hot = clamp(1.0 - (w.z - g.book_extent.z) * 0.6, 0.0, 1.0);
            base = vec3<f32>(0.1);
            emissive = mix(vec3<f32>(1.0, 0.3, 0.05), vec3<f32>(1.0, 0.75, 0.3), hot) * flick * 3.0;
        }
        default: {
            base = tint;
            spec_k = 0.6;
        }
    }

    if (obj.params.y > 0.5) {
        occlusion *= turn_shadow(w);
    }
    // Contact darkening near the floor (cheap ambient occlusion for furniture legs, walls).
    let floor_z = g.book_extent.z;
    occlusion *= mix(0.7, 1.0, smoothstep(0.0, 0.8, w.z - floor_z));

    var lit = (light(n, w, base, spec_k) * occlusion + emissive) * g.window_misc.y;
    // Gentle tone mapping so sunlight patches and lamp hot-spots roll off.
    lit = lit / (1.0 + luminance(lit) * 0.35) * 1.2;
    return vec4<f32>(lit, 1.0);
}

// Steam rising from the mug: soft, drifting wisps (obj.params.w = how hot the tea is).
@fragment
fn fs_steam(in: VsOut) -> @location(0) vec4<f32> {
    let t = g.camera_pos.w;
    let uv = in.uv;
    let phase = in.color.r * 7.0;
    let heat = obj.params.w;
    let sway = sin(uv.y * 5.0 - t * 1.2 + phase) * 0.14 * uv.y + sin(t * 0.5 + phase) * 0.05 * uv.y;
    let x = uv.x - 0.5 + sway;
    let n = fbm(vec2<f32>(x * 3.5 + phase, uv.y * 2.4 - t * 0.45));
    let core = smoothstep(0.3, 0.02, abs(x)) * (1.0 - uv.y * 0.5);
    let fade = smoothstep(0.0, 0.1, uv.y) * (1.0 - smoothstep(0.35, 0.95, uv.y));
    let a = clamp(core * fade * smoothstep(0.3, 0.72, n) * heat * 0.8, 0.0, 0.6);
    let light = g.ambient.rgb * 3.0 + g.lamp_color.rgb * g.lamp_pos.w * 0.45
        + g.window_light.rgb * 0.5 + g.ceil_color.rgb * g.ceil_pos.w * 0.3;
    var col = (vec3<f32>(0.85) * light + vec3<f32>(0.04)) * g.window_misc.y;
    col = col / (1.0 + luminance(col) * 0.35) * 1.2;
    return vec4<f32>(col, a);
}
