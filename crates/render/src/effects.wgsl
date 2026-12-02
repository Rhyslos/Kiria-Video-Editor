// Picture effects as passes: each reads pictures the compositor made
// (premultiplied working values) and writes one of the same size. Effects
// work on light: in a frame made in display values the picture is turned
// into light first and back after. Sizes are shares of the picture's
// height (1080 lines is the reference), so a preview drawn smaller looks
// the same as the export.

struct Pass {
    // Which pass (x), then three of its numbers (yzw).
    kind_numbers: vec4<f32>,
    // 1 when the pictures are in linear light (x); their width and height
    // in pixels (yz); a number that changes from frame to frame (w).
    linear_size_seed: vec4<f32>,
    // A box in the picture, its left, top, right and bottom in 0-1: where
    // blur and pixelate apply (the whole picture is 0, 0, 1, 1); where the
    // picture as it came is, for mirror, rounded corners and making room.
    // For a move: its turn in radians (x) and shift (yz).
    spot: vec4<f32>,
    // Pixels per reference pixel (x): one of 1080 lines of the picture as
    // it came, before any room was made around it.
    reference: vec4<f32>,
    // The colour an outline or a shadow paints with, as light (rgb); a
    // key's screen colour as shown.
    paint: vec4<f32>,
    // A grade's numbers (pass 10): its wheels (shadows, midtones,
    // highlights, overall: red, green, blue, brightness), then exposure,
    // contrast, pivot and saturation, then the white balance's gains and
    // highlights, then shadows.
    grade: array<vec4<f32>, 7>,
    // A grade's curves, sampled at 33 even places from 0 to 1: master,
    // red, green and blue at each (used when grade[6].y is 1).
    curves: array<vec4<f32>, 33>,
    // Where a grade applies (pass 10): [0] the colour range's hue, hue
    // width, softness and whether it is on; [1] its saturation and
    // lightness from and to; [2] the mask's middle and size (shares of
    // the picture); [3] its turn (radians), feather, whether inverted, and
    // its shape (0 none, 1 ellipse, 2 rectangle).
    limits: array<vec4<f32>, 4>,
};

@group(0) @binding(0) var<uniform> it: Pass;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var source: texture_2d<f32>;
// A second picture, for passes that combine two (otherwise the first again).
@group(0) @binding(3) var other: texture_2d<f32>;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
};

@vertex
fn whole(@builtin(vertex_index) index: u32) -> Corner {
    let across = f32(index & 1u);
    let down = f32(index >> 1u);
    var out: Corner;
    out.position = vec4<f32>(across * 2.0 - 1.0, 1.0 - down * 2.0, 0.0, 1.0);
    out.at = vec2<f32>(across, down);
    return out;
}

// Pixels per reference pixel (one of 1080 lines).
fn scale() -> f32 {
    return it.reference.x;
}

fn texel() -> vec2<f32> {
    return vec2<f32>(1.0) / it.linear_size_seed.yz;
}

// Unpremultiplied light, and alpha.
fn light_of(s: vec4<f32>) -> vec4<f32> {
    var rgb = s.rgb / max(s.a, 0.00001);
    if it.linear_size_seed.x < 0.5 {
        rgb = pow(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.4));
    }
    return vec4<f32>(rgb, s.a);
}

// Back to premultiplied working values.
fn stored(rgb_in: vec3<f32>, alpha: f32) -> vec4<f32> {
    var rgb = max(rgb_in, vec3<f32>(0.0));
    if it.linear_size_seed.x < 0.5 {
        rgb = pow(min(rgb, vec3<f32>(1.0)), vec3<f32>(1.0 / 2.4));
    }
    return vec4<f32>(rgb * alpha, alpha);
}

fn sample_light(at: vec2<f32>) -> vec4<f32> {
    return light_of(textureSampleLevel(source, smooth_sampler, at, 0.0));
}

// 0: darker towards the edges in an ellipse of the picture's shape: from
// `size` of the way to an edge's middle, fully `amount` darker `softness`
// further on.
fn vignette(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let amount = it.kind_numbers.y;
    let size = it.kind_numbers.z;
    let softness = max(it.kind_numbers.w, 0.0001);
    let from_middle = length((at - vec2<f32>(0.5)) * 2.0);
    return p.rgb * (1.0 - amount * smoothstep(size, size + softness, from_middle));
}

// A whole number hashed to 0-1.
fn hash(n: u32) -> f32 {
    var x = n;
    x = (x ^ 61u) ^ (x >> 16u);
    x = x * 9u;
    x = x ^ (x >> 4u);
    x = x * 0x27d4eb2du;
    x = x ^ (x >> 15u);
    return f32(x & 0xffffffu) / 16777215.0;
}

// 1: film grain: brightness noise in cells `size` reference pixels across,
// new every frame, strongest in the middle tones as film's is.
fn grain(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let amount = it.kind_numbers.y;
    let cell = max(it.kind_numbers.z * scale(), 1.0);
    let pixel = at * it.linear_size_seed.yz;
    let c = vec2<u32>(floor(pixel / cell));
    let seed = u32(it.linear_size_seed.w);
    let n = hash(c.x * 73856093u ^ c.y * 19349663u ^ seed * 83492791u) - 0.5;
    let grey = dot(p.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let middle = 4.0 * grey * (1.0 - min(grey, 1.0));
    return p.rgb * (1.0 + n * amount * 0.8 * (0.25 + middle));
}

// 2: sharpen: the picture pushed away from a blur of its neighbours
// `radius` reference pixels away, by `amount`.
fn sharpen(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let amount = it.kind_numbers.y;
    let d = texel() * max(it.kind_numbers.z * scale(), 0.5);
    let around = (sample_light(at + vec2<f32>(d.x, 0.0)).rgb + sample_light(at - vec2<f32>(d.x, 0.0)).rgb
        + sample_light(at + vec2<f32>(0.0, d.y)).rgb + sample_light(at - vec2<f32>(0.0, d.y)).rgb) * 0.25;
    return p.rgb + (p.rgb - around) * amount * 2.0;
}

// 3: what is brighter than `threshold`, the rest black: what glows.
fn bright(p: vec4<f32>) -> vec3<f32> {
    let threshold = it.kind_numbers.y;
    let grey = dot(p.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let over = max(grey - threshold, 0.0) / max(grey, 0.00001);
    return p.rgb * over;
}

// 4 and 5: a gaussian blur `radius` reference pixels wide, across (4) or
// down (5), in 25 samples.
fn blur(at: vec2<f32>, across: bool) -> vec4<f32> {
    let radius = max(it.kind_numbers.y * scale(), 0.5);
    let step = select(vec2<f32>(0.0, texel().y), vec2<f32>(texel().x, 0.0), across) * radius / 6.0;
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    for (var i = -12; i <= 12; i++) {
        let x = f32(i) / 6.0;
        let w = exp(-0.5 * x * x * 4.0);
        // Premultiplied values blur correctly as they are.
        sum += textureSampleLevel(source, smooth_sampler, at + step * f32(i), 0.0) * w;
        weights += w;
    }
    return sum / weights;
}

// How far inside the box `at` is: 1 inside, 0 outside, softened over a
// couple of pixels at its edges.
fn inside(at: vec2<f32>) -> f32 {
    let edge = texel() * 1.5;
    let from_left = smoothstep(it.spot.x - edge.x, it.spot.x + edge.x, at.x);
    let from_right = 1.0 - smoothstep(it.spot.z - edge.x, it.spot.z + edge.x, at.x);
    let from_top = smoothstep(it.spot.y - edge.y, it.spot.y + edge.y, at.y);
    let from_bottom = 1.0 - smoothstep(it.spot.w - edge.y, it.spot.w + edge.y, at.y);
    return from_left * from_right * from_top * from_bottom;
}

// 7: the second picture (a blur of the first) inside the box, the first
// outside it.
fn within(s: vec4<f32>, at: vec2<f32>) -> vec4<f32> {
    let blurred = textureSampleLevel(other, smooth_sampler, at, 0.0);
    return mix(s, blurred, inside(at));
}

// 8: inside the box, blocks `size` reference pixels across, each the
// colour at its middle (the blocks line up with the box's corner).
fn pixelate(s: vec4<f32>, at: vec2<f32>) -> vec4<f32> {
    let cell = max(it.kind_numbers.y * scale(), 1.0) * texel();
    let from_corner = at - it.spot.xy;
    let middle = it.spot.xy + (floor(from_corner / cell) + 0.5) * cell;
    let block = textureSampleLevel(source, smooth_sampler, clamp(middle, it.spot.xy, it.spot.zw), 0.0);
    return mix(s, block, inside(at));
}

// 9: the picture moved inside its own frame: enlarged `scale` times
// about a point that stays where it is (yz of the numbers, 0-1), turned
// (spot.x, radians) and shifted (spot.yz, 0-1). What would come from
// outside the picture is see-through.
fn moved(at: vec2<f32>) -> vec4<f32> {
    let scale = max(it.kind_numbers.y, 0.01);
    let fixed = it.kind_numbers.zw;
    let turn = it.spot.x;
    // In pixels, so turning keeps the picture's shape.
    let size = it.linear_size_seed.yz;
    let d = (at - fixed) * size / scale;
    let c = cos(turn);
    let s = sin(turn);
    let back = vec2<f32>(c * d.x + s * d.y, -s * d.x + c * d.y) / size;
    let taken = fixed + back + it.spot.yz;
    let sampled = textureSampleLevel(source, smooth_sampler, taken, 0.0);
    let inside = all(taken >= vec2<f32>(0.0)) && all(taken <= vec2<f32>(1.0));
    return select(vec4<f32>(0.0), sampled, inside);
}

// 6: the second picture's light added to the first's by `amount` (glow).
fn add(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let glow = light_of(textureSampleLevel(other, smooth_sampler, at, 0.0));
    return p.rgb + glow.rgb * glow.a * it.kind_numbers.y;
}

// How bright, by BT.709's weights.
fn luma(rgb: vec3<f32>) -> f32 {
    return dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Curve `k` (0 master, 1 red, 2 green, 3 blue) at `v`, between its
// samples; past 1 it goes on as it ends.
fn curve(v: f32, k: i32) -> f32 {
    let x = clamp(v, 0.0, 1.0) * 32.0;
    let i = min(i32(floor(x)), 31);
    let f = x - f32(i);
    let y = mix(it.curves[i][k], it.curves[i + 1][k], f);
    return y + max(v - 1.0, 0.0);
}

// How far round the wheel `a` is from `b` (0 to a half).
fn hue_apart(a: f32, b: f32) -> f32 {
    let d = abs(fract(a - b + 0.5) - 0.5);
    return d;
}

// 1 inside [low, high], falling to 0 over `soft` outside it.
fn in_band(v: f32, low: f32, high: f32, soft: f32) -> f32 {
    let s = max(soft, 0.0001);
    return clamp(1.0 + min(v - low, high - v) / s, 0.0, 1.0);
}

// How much a grade applies to the light `light` at `at` (0 to 1 of the
// picture): its colour range times its mask.
fn grade_where(light: vec3<f32>, at: vec2<f32>) -> f32 {
    var weight = 1.0;
    let range = it.limits[0];
    if (range.w > 0.5) {
        let v = pow(clamp(light, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.4));
        let most = max(v.r, max(v.g, v.b));
        let least = min(v.r, min(v.g, v.b));
        let chroma = most - least;
        var hue = 0.0;
        if (chroma > 0.00001) {
            if (most == v.r) {
                hue = fract(((v.g - v.b) / chroma) / 6.0);
            } else if (most == v.g) {
                hue = ((v.b - v.r) / chroma + 2.0) / 6.0;
            } else {
                hue = ((v.r - v.g) / chroma + 4.0) / 6.0;
            }
        }
        let lightness = (most + least) / 2.0;
        let saturation = select(0.0, chroma / max(1.0 - abs(2.0 * lightness - 1.0), 0.00001), chroma > 0.00001);
        let soft = range.z * 0.25;
        let by_hue = select(clamp(1.0 + (range.y - hue_apart(hue, range.x)) / max(soft, 0.0001), 0.0, 1.0), 1.0, range.y >= 0.5);
        let sl = it.limits[1];
        weight = by_hue * in_band(saturation, sl.x, sl.y, soft) * in_band(lightness, sl.z, sl.w, soft);
    }
    return weight * mask_weight(at);
}

// How much a mask (limits rows 2 and 3) lets through at `at` (0 to 1 of
// the picture): 1 everywhere without one.
fn mask_weight(at: vec2<f32>) -> f32 {
    var weight = 1.0;
    let shape = it.limits[3];
    if (shape.w > 0.5) {
        let place = it.limits[2];
        let size = vec2<f32>(it.linear_size_seed.y, it.linear_size_seed.z);
        // In the picture's pixels, so a turn keeps the shape's proportions.
        var d = (at - place.xy) * size;
        let c = cos(-shape.x);
        let s = sin(-shape.x);
        d = vec2<f32>(c * d.x - s * d.y, s * d.x + c * d.y);
        let half = max(place.zw * size * 0.5, vec2<f32>(0.5));
        let q = abs(d) / half;
        var r = 0.0;
        if (shape.w < 1.5) {
            r = length(q);
        } else {
            r = max(q.x, q.y);
        }
        let feather = max(shape.y, 0.0001);
        var inside = clamp((1.0 - r) / feather + 0.5, 0.0, 1.0);
        if (shape.z > 0.5) {
            inside = 1.0 - inside;
        }
        weight = weight * inside;
    }
    return weight;
}

// 10: a grade's primary corrections, on light. Exposure and white balance
// as gains; highlights and shadows as stops by how bright a pixel is;
// contrast around the pivot; the wheels on display-like values (light to
// the power 1/2.4), where a wheel's push is even across the range it
// works on: shadows lift the dark end, highlights scale the bright end,
// midtones bend the middle and overall moves everything; then saturation.
fn graded(light: vec3<f32>) -> vec3<f32> {
    let shadows_w = it.grade[0];
    let midtones_w = it.grade[1];
    let highlights_w = it.grade[2];
    let overall_w = it.grade[3];
    let tone = it.grade[4];
    let balance = it.grade[5];
    let more = it.grade[6];
    var rgb = max(light, vec3<f32>(0.0)) * exp2(tone.x) * balance.rgb;
    let y = luma(rgb);
    let bright_part = smoothstep(0.18, 1.0, y);
    let dark_part = 1.0 - smoothstep(0.0, 0.18, y);
    rgb = rgb * exp2(balance.w * bright_part + more.x * dark_part);
    // Contrast: 0 leaves it, 1 is twice as hard, -1 half.
    let pivot = max(tone.z, 0.0001);
    rgb = pivot * pow(max(rgb, vec3<f32>(0.0)) / pivot, vec3<f32>(exp2(tone.y)));
    var v = pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4));
    let lift = (shadows_w.rgb + shadows_w.w) * 0.25;
    let gain = vec3<f32>(1.0) + (highlights_w.rgb + highlights_w.w) * 0.5;
    let gamma = exp2(-(midtones_w.rgb + midtones_w.w));
    let offset = (overall_w.rgb + overall_w.w) * 0.25;
    v = v * gain + lift * (vec3<f32>(1.0) - v);
    v = pow(max(v, vec3<f32>(0.0)), gamma);
    v = v + offset;
    if (more.y > 0.5) {
        v = vec3<f32>(curve(v.r, 0), curve(v.g, 0), curve(v.b, 0));
        v = vec3<f32>(curve(v.r, 1), curve(v.g, 2), curve(v.b, 3));
    }
    rgb = pow(max(v, vec3<f32>(0.0)), vec3<f32>(2.4));
    let grey = luma(rgb);
    return max(mix(vec3<f32>(grey), rgb, tone.w), vec3<f32>(0.0));
}

// 11: turned over inside the box: left for right (y of the numbers) and
// top for bottom (z).
fn mirrored(at: vec2<f32>) -> vec4<f32> {
    var taken = at;
    if it.kind_numbers.y > 0.5 {
        taken.x = it.spot.x + it.spot.z - at.x;
    }
    if it.kind_numbers.z > 0.5 {
        taken.y = it.spot.y + it.spot.w - at.y;
    }
    return textureSampleLevel(source, smooth_sampler, taken, 0.0);
}

// 12: the box's corners rounded off by `radius` (0-1 of half its shorter
// side), see-through outside the curve, its edge smoothed over a pixel.
fn rounded(s: vec4<f32>, at: vec2<f32>) -> vec4<f32> {
    let size = it.linear_size_seed.yz;
    let low = it.spot.xy * size;
    let high = it.spot.zw * size;
    let half = (high - low) * 0.5;
    let r = clamp(it.kind_numbers.y, 0.0, 1.0) * min(half.x, half.y);
    let p = abs(at * size - (low + high) * 0.5) - (half - vec2<f32>(r));
    let d = length(max(p, vec2<f32>(0.0))) + min(max(p.x, p.y), 0.0) - r;
    return s * clamp(0.5 - d, 0.0, 1.0);
}

// 13: the picture copied into a larger one, into the box; around it is
// see-through.
fn roomy(at: vec2<f32>) -> vec4<f32> {
    let taken = (at - it.spot.xy) / max(it.spot.zw - it.spot.xy, vec2<f32>(0.00001));
    let inside = all(taken >= vec2<f32>(0.0)) && all(taken <= vec2<f32>(1.0));
    return select(vec4<f32>(0.0), textureSampleLevel(source, smooth_sampler, taken, 0.0), inside);
}

// 14: a line `width` reference pixels thick of the paint colour around
// whatever the picture covers, outside it: the most it covers within that
// distance, looked for round sixteen directions.
fn outlined(s: vec4<f32>, at: vec2<f32>) -> vec4<f32> {
    let width = max(it.kind_numbers.y * scale(), 0.5);
    let steps = clamp(i32(ceil(width / 1.5)), 1, 10);
    var most = s.a;
    for (var i = 0; i < 16; i++) {
        let angle = f32(i) * 0.39269908;
        let way = vec2<f32>(cos(angle), sin(angle)) * texel();
        for (var k = 1; k <= steps; k++) {
            let far = width * f32(k) / f32(steps);
            most = max(most, textureSampleLevel(source, smooth_sampler, at + way * far, 0.0).a);
        }
    }
    let ring = stored(it.paint.rgb, most);
    return s + ring * (1.0 - s.a);
}

// 15: what the picture covers, filled with the paint colour at `amount`
// (y) and moved by the offset (zw, reference pixels): a shadow, before it
// is blurred.
fn silhouette(at: vec2<f32>) -> vec4<f32> {
    let back = at - it.kind_numbers.zw * scale() * texel();
    let inside = all(back >= vec2<f32>(0.0)) && all(back <= vec2<f32>(1.0));
    let covered = select(0.0, textureSampleLevel(source, smooth_sampler, back, 0.0).a, inside);
    return stored(it.paint.rgb, covered * clamp(it.kind_numbers.y, 0.0, 1.0));
}

// Blue-difference and red-difference of display-like values (BT.709).
fn chroma_of(v: vec3<f32>) -> vec2<f32> {
    let y = luma(v);
    return vec2<f32>((v.b - y) / 1.8556, (v.r - y) / 1.5748);
}

// 17: the screen's colour (the paint, as shown) made see-through. Colour
// is taken against brightness, so the screen's shadows count as the
// screen. A pixel's colour is measured along the screen's from grey, less
// twice how far it strays to the side, against the screen's own: 1 is the
// screen, 0 grey, below 0 another colour. What reaches 1 - 0.8 tolerance
// goes, solid again `softness` (z, up to half the scale) below; `spill`
// (w) of the screen's colour is taken off what stays, its brightness kept.
fn keyed(p: vec4<f32>) -> vec4<f32> {
    let v = pow(clamp(p.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.4));
    let screen = chroma_of(it.paint.rgb) / (luma(it.paint.rgb) + 0.1);
    let strength = max(length(screen), 0.00001);
    let way = screen / strength;
    let y = luma(v);
    let c = chroma_of(v);
    let relative = c / (y + 0.1);
    let along = dot(relative, way);
    let aside = length(relative - way * along);
    let score = (along - 2.0 * aside) / strength;
    let reach = 1.0 - 0.8 * clamp(it.kind_numbers.y, 0.0, 1.0);
    let soft = 0.5 * clamp(it.kind_numbers.z, 0.0, 1.0);
    let gone = smoothstep(reach - soft - 0.0001, reach, score);
    // The spill: the part of its colour towards the screen's, taken away.
    let kept = c - way * max(dot(c, way), 0.0) * clamp(it.kind_numbers.w, 0.0, 1.0);
    let r = y + 1.5748 * kept.y;
    let b = y + 1.8556 * kept.x;
    let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
    let light = pow(max(vec3<f32>(r, g, b), vec3<f32>(0.0)), vec3<f32>(2.4));
    return stored(light, p.a * (1.0 - gone));
}

// 18: black bars over the box leaving a shape `ratio` (y) times as wide
// as tall in its middle: above and below, or at the sides; their edges
// smoothed over a pixel.
fn letterboxed(s: vec4<f32>, at: vec2<f32>) -> vec4<f32> {
    let size = it.linear_size_seed.yz;
    let low = it.spot.xy * size;
    let high = it.spot.zw * size;
    let span = high - low;
    let ratio = max(it.kind_numbers.y, 0.01);
    var opening = span;
    if span.x / max(span.y, 1.0) < ratio {
        opening.y = span.x / ratio;
    } else {
        opening.x = span.y * ratio;
    }
    let d = abs(at * size - (low + high) * 0.5) - opening * 0.5;
    let outside = clamp(max(d.x, d.y) + 0.5, 0.0, 1.0);
    // Inside the box only: what is around it (room made) stays.
    let inbox = all(at * size >= low) && all(at * size <= high);
    let black = select(0.0, outside, inbox);
    return mix(s, vec4<f32>(0.0, 0.0, 0.0, 1.0), black);
}

// 19-22: colour looks on light, each mixed in by `amount` (y). Black and
// white is grey of the same brightness; sepia a warm brown of it; duotone
// the brightness as shown, from the paint colour (shadows) to the spot
// row's (highlights); invert the negative of the values as shown.
fn looked(p: vec4<f32>, kind: i32) -> vec3<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let grey = luma(max(p.rgb, vec3<f32>(0.0)));
    var to = vec3<f32>(grey);
    if kind == 20 {
        let brown = vec3<f32>(1.0, 0.72, 0.42);
        to = grey * brown / luma(brown);
    } else if kind == 21 {
        let t = pow(clamp(grey, 0.0, 1.0), 1.0 / 2.4);
        to = mix(it.paint.rgb, it.spot.rgb, t);
    } else if kind == 22 {
        let v = pow(clamp(p.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.4));
        to = pow(vec3<f32>(1.0) - v, vec3<f32>(2.4));
    }
    return mix(p.rgb, to, amount);
}

// 23: red taken from `offset` (zw, reference pixels) back, blue from as
// far the other way, green where it is: stored values moved, no light
// needed.
fn split(at: vec2<f32>) -> vec4<f32> {
    let d = it.kind_numbers.zw * scale() * texel();
    let red = textureSampleLevel(source, smooth_sampler, at - d, 0.0);
    let green = textureSampleLevel(source, smooth_sampler, at, 0.0);
    let blue = textureSampleLevel(source, smooth_sampler, at + d, 0.0);
    return vec4<f32>(red.r, green.g, blue.b, max(green.a, max(red.a, blue.a)));
}

// 24: smeared `length` (y, reference pixels) along `angle` (z, radians),
// half each way: 33 samples, stored values averaged as they are.
fn smeared(at: vec2<f32>) -> vec4<f32> {
    let length = it.kind_numbers.y * scale();
    let way = vec2<f32>(cos(it.kind_numbers.z), sin(it.kind_numbers.z)) * texel() * length;
    var sum = vec4<f32>(0.0);
    for (var i = -16; i <= 16; i++) {
        sum += textureSampleLevel(source, smooth_sampler, at + way * (f32(i) / 32.0), 0.0);
    }
    return sum / 33.0;
}

// 25: smeared towards a point (zw, 0-1), `amount` (y) of the way: 33
// samples from here towards it.
fn radial(at: vec2<f32>) -> vec4<f32> {
    let towards = (it.kind_numbers.zw - at) * clamp(it.kind_numbers.y, 0.0, 1.0);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i <= 32; i++) {
        sum += textureSampleLevel(source, smooth_sampler, at + towards * (f32(i) / 32.0), 0.0);
    }
    return sum / 33.0;
}

// 26: a broken signal. Some frames glitch (more the more `often`, z), and
// in them some bands: each torn sideways by up to `amount` (y) of a fifth
// of the width, its red and blue drawn apart. The seed picks the frame's
// pattern, the same for the same frame every time.
fn glitched(at: vec2<f32>) -> vec4<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let often = clamp(it.kind_numbers.z, 0.0, 1.0);
    let seed = u32(it.linear_size_seed.w);
    let plain = textureSampleLevel(source, smooth_sampler, at, 0.0);
    if hash(seed * 2654435761u + 7u) > 0.25 + 0.75 * often {
        return plain;
    }
    // Bands of two sizes, so the tears are uneven.
    let coarse = u32(floor(at.y * 9.0));
    let fine = u32(floor(at.y * 41.0));
    let pick = hash(coarse * 7919u ^ seed * 83492791u) * hash(fine * 104729u ^ seed * 19349663u + 1u);
    if pick > 0.15 + 0.35 * often {
        return plain;
    }
    let tear = (hash(fine * 31u ^ seed * 73856093u + 3u) - 0.5) * 0.4 * amount;
    let apart = 0.012 * amount;
    let base = at + vec2<f32>(tear, 0.0);
    let red = textureSampleLevel(source, smooth_sampler, base + vec2<f32>(apart, 0.0), 0.0);
    let green = textureSampleLevel(source, smooth_sampler, base, 0.0);
    let blue = textureSampleLevel(source, smooth_sampler, base - vec2<f32>(apart, 0.0), 0.0);
    return vec4<f32>(red.r, green.g, blue.b, max(green.a, max(red.a, blue.a)));
}

// 40: a tape being rewound, `amount` (y) strong. Each of 180 lines is
// shifted sideways a little, more in a band of noise `roll` (z) of the way
// up the picture, the colours drawn apart and faded; a ◀◀ is drawn in the
// top left corner when `stamp` (w) is on. Sizes are shares of the
// picture's height, so a smaller preview looks the same.
fn rewound(at: vec2<f32>) -> vec4<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let seed = u32(it.linear_size_seed.w);
    let size = it.linear_size_seed.yz;
    let line = u32(floor(at.y * 180.0));
    let jitter = (hash(line * 2654435761u ^ seed * 97u) - 0.5) * 0.006 * amount;
    let band = 1.0 - fract(it.kind_numbers.z);
    let in_band = smoothstep(0.07, 0.0, abs(at.y - band));
    let tear = in_band * (hash(line * 131u ^ seed * 7919u + 3u) - 0.3) * 0.06 * amount;
    let base = at + vec2<f32>(jitter + tear, 0.0);
    let apart = 0.005 * amount * size.y / size.x;
    let red = textureSampleLevel(source, smooth_sampler, base + vec2<f32>(apart, 0.0), 0.0);
    let green = textureSampleLevel(source, smooth_sampler, base, 0.0);
    let blue = textureSampleLevel(source, smooth_sampler, base - vec2<f32>(apart, 0.0), 0.0);
    let c = light_of(vec4<f32>(red.r, green.g, blue.b, max(green.a, max(red.a, blue.a))));
    var rgb = mix(c.rgb, vec3<f32>(luma(max(c.rgb, vec3<f32>(0.0)))), 0.35 * amount);
    // White specks in the band, new every frame.
    let speck = hash(u32(floor(at.x * size.x / 3.0)) * 40503u ^ line * 2246822519u ^ seed * 3266489917u);
    rgb += vec3<f32>(in_band * step(0.93, speck) * amount);
    var alpha = c.a;
    if it.kind_numbers.w > 0.5 {
        // Two triangles pointing left, a share of the height across each.
        let px = at * size;
        let h = size.y;
        let tall = 0.045 * h;
        let middle = 0.08 * h;
        let left = 0.05 * h;
        var shape = 0.0;
        for (var i = 0; i < 2; i++) {
            let tip = left + f32(i) * tall * 0.9;
            let x = px.x - tip;
            let inside = min(x, tall * 0.9 - x);
            let edge = min(inside, x * 0.5 - abs(px.y - middle));
            shape = max(shape, clamp(edge + 0.5, 0.0, 1.0));
        }
        rgb = mix(rgb, vec3<f32>(1.0), shape);
        alpha = max(alpha, shape);
    }
    return stored(rgb, alpha);
}

// 41: the picture where it came (the box in `spot`) enlarged to cover the
// whole of this one, its middle kept, darkened by `dim` (y): what a
// backdrop is blurred from.
fn covered(at: vec2<f32>) -> vec4<f32> {
    let size = it.linear_size_seed.yz;
    let box_size = max(it.spot.zw - it.spot.xy, vec2<f32>(0.00001));
    let picture = box_size * size;
    let wide = picture.x / max(picture.y, 0.00001);
    let here = size.x / max(size.y, 0.00001);
    var t = at;
    if here > wide {
        t.y = 0.5 + (at.y - 0.5) * wide / here;
    } else {
        t.x = 0.5 + (at.x - 0.5) * here / wide;
    }
    // Half a pixel in from its edges, so nothing from outside it is taken.
    let edge = 0.5 / max(picture, vec2<f32>(1.0));
    let taken = it.spot.xy + clamp(t, edge, vec2<f32>(1.0) - edge) * box_size;
    let c = light_of(textureSampleLevel(source, smooth_sampler, taken, 0.0));
    return stored(c.rgb * (1.0 - clamp(it.kind_numbers.y, 0.0, 1.0)), c.a);
}

// 43: an old film, `amount` (y) strong: the frame weaving a little, faded
// towards a warm brown, its brightness flickering by `flicker` (w), darker
// at the edges, with thin scratches running down and specks of dust, as
// many as `wear` (z). Everything new each frame by the seed.
fn old_film(at_in: vec2<f32>) -> vec4<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let wear = clamp(it.kind_numbers.z, 0.0, 1.0);
    let flicker = clamp(it.kind_numbers.w, 0.0, 1.0);
    let seed = u32(it.linear_size_seed.w);
    let size = it.linear_size_seed.yz;
    let weave = (vec2<f32>(hash(seed * 7u + 1u), hash(seed * 13u + 2u)) - 0.5) * vec2<f32>(0.002, 0.004) * amount;
    let at = at_in + weave;
    let c = light_of(textureSampleLevel(source, smooth_sampler, clamp(at, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0));
    let grey = luma(max(c.rgb, vec3<f32>(0.0)));
    let brown = vec3<f32>(1.0, 0.82, 0.6);
    var rgb = mix(c.rgb, grey * brown / luma(brown) * 0.95 + vec3<f32>(0.01, 0.008, 0.005), 0.75 * amount);
    rgb *= 1.0 + (hash(seed * 31u + 5u) - 0.5) * 0.35 * flicker * amount;
    let d = at_in - vec2<f32>(0.5);
    rgb *= 1.0 - 0.6 * amount * smoothstep(0.35, 0.75, length(d * vec2<f32>(1.0, size.y / size.x) * 1.4));
    // Up to three scratches, each a thin line at a place of its own.
    for (var i = 0u; i < 3u; i++) {
        let shown = hash(seed * 97u + i * 7919u) < wear * 0.7;
        let x = hash(seed * 101u + i * 104729u + 9u);
        let width = 1.2 / size.x * scale();
        let line = 1.0 - smoothstep(0.0, width, abs(at_in.x - x));
        rgb = select(rgb, mix(rgb, vec3<f32>(0.9, 0.85, 0.75), 0.5 * line * amount), shown);
    }
    // Specks of dust: a few dark cells in a coarse grid.
    let cell = floor(at_in * size / (6.0 * scale()));
    let speck = hash(u32(cell.x) * 73856093u ^ u32(cell.y) * 19349663u ^ seed * 83492791u);
    rgb *= 1.0 - select(0.0, 0.8 * amount, speck > 1.0 - 0.004 * wear);
    return stored(rgb, c.a);
}

// 44: a video tape, `amount` (y) strong: lines wobbling sideways, the
// colour smeared to the right by `bleed` (z) and softened, a little noise,
// and a band of torn noise along the bottom as a tape's head switching.
fn taped(at: vec2<f32>) -> vec4<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let bleed = clamp(it.kind_numbers.z, 0.0, 1.0);
    let seed = u32(it.linear_size_seed.w);
    let size = it.linear_size_seed.yz;
    let line = u32(floor(at.y * size.y));
    let wobble = sin(at.y * 40.0 + f32(seed % 628u) * 0.01) * 0.0015 * amount;
    let bottom = smoothstep(0.96, 0.99, at.y);
    let torn = bottom * (hash(line * 131u ^ seed * 7u) - 0.3) * 0.05 * amount;
    let base = at + vec2<f32>(wobble + torn, 0.0);
    // The brightness a little soft, the colour much softer and late.
    let px = texel().x * scale();
    var luma_sum = 0.0;
    for (var i = -2; i <= 2; i++) {
        let s = light_of(textureSampleLevel(source, smooth_sampler, base + vec2<f32>(f32(i) * px, 0.0), 0.0));
        luma_sum += luma(max(s.rgb, vec3<f32>(0.0)));
    }
    let reach = (2.0 + 14.0 * bleed) * px;
    var colour = vec3<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let s = light_of(textureSampleLevel(source, smooth_sampler, base - vec2<f32>(f32(i) / 7.0 * reach, 0.0), 0.0));
        colour += s.rgb;
    }
    colour /= 8.0;
    let y = luma_sum / 5.0;
    let c = light_of(textureSampleLevel(source, smooth_sampler, base, 0.0));
    let smeared = colour * (y / max(luma(max(colour, vec3<f32>(0.0))), 0.0001));
    var rgb = mix(c.rgb, smeared, amount);
    rgb = mix(rgb, vec3<f32>(luma(max(rgb, vec3<f32>(0.0)))), 0.2 * amount);
    let noise = hash(u32(at.x * size.x) * 40503u ^ line * 2246822519u ^ seed * 3266489917u) - 0.5;
    rgb += vec3<f32>(noise * 0.012 * amount + bottom * amount * step(0.6, noise + 0.5) * 0.5);
    return stored(rgb, c.a);
}

// 45: an old CRT screen, `amount` (y) strong: the glass bulging by
// `curve` (z), black past its edge, scanlines and a grid of red, green and
// blue stripes, darker at the corners, and a faint bar rolling down
// `roll` (w) of the way.
fn crt(at: vec2<f32>) -> vec4<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let curve = clamp(it.kind_numbers.z, 0.0, 1.0) * amount;
    let size = it.linear_size_seed.yz;
    let d = at - vec2<f32>(0.5);
    let bent = vec2<f32>(0.5) + d * (1.0 + curve * dot(d, d));
    if any(bent < vec2<f32>(0.0)) || any(bent > vec2<f32>(1.0)) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let c = light_of(textureSampleLevel(source, smooth_sampler, bent, 0.0));
    let px = bent * size / max(scale(), 0.5);
    // Lines three reference pixels apart, and stripes of red, green, blue.
    let lines = 0.75 + 0.25 * cos(6.2831853 * px.y / 3.0);
    let stripe = u32(floor(px.x)) % 3u;
    var mask = vec3<f32>(0.75);
    if stripe == 0u {
        mask.r = 1.4;
    } else if stripe == 1u {
        mask.g = 1.4;
    } else {
        mask.b = 1.4;
    }
    var rgb = c.rgb * mix(vec3<f32>(1.0), mask * lines, amount);
    rgb *= 1.0 - amount * 0.7 * smoothstep(0.3, 0.75, length(d * vec2<f32>(1.0, size.y / size.x) * 1.3));
    let bar = 1.0 - abs(fract(at.y - it.kind_numbers.w) - 0.5) * 2.0;
    rgb *= 1.0 + 0.06 * amount * smoothstep(0.85, 1.0, bar);
    return stored(rgb, c.a);
}

// The brightness as shown at `at`, 0 to 1.
fn shown_at(at: vec2<f32>) -> f32 {
    let c = light_of(textureSampleLevel(source, smooth_sampler, at, 0.0));
    return pow(clamp(luma(max(c.rgb, vec3<f32>(0.0))), 0.0, 1.0), 1.0 / 2.4);
}

// How much the brightness as shown changes across `at`, `step` apart
// (a Sobel filter): 0 on a flat colour, about 1 on a hard edge.
fn edge_at(at: vec2<f32>, step: vec2<f32>) -> f32 {
    let tl = shown_at(at + vec2<f32>(-step.x, -step.y));
    let t = shown_at(at + vec2<f32>(0.0, -step.y));
    let tr = shown_at(at + vec2<f32>(step.x, -step.y));
    let l = shown_at(at + vec2<f32>(-step.x, 0.0));
    let r = shown_at(at + vec2<f32>(step.x, 0.0));
    let bl = shown_at(at + vec2<f32>(-step.x, step.y));
    let b = shown_at(at + vec2<f32>(0.0, step.y));
    let br = shown_at(at + vec2<f32>(step.x, step.y));
    let gx = (tr + 2.0 * r + br) - (tl + 2.0 * l + bl);
    let gy = (bl + 2.0 * b + br) - (tl + 2.0 * t + tr);
    return length(vec2<f32>(gx, gy)) * 0.25;
}

// 46: a cartoon, `amount` (y) strong: the picture smoothed, its lightness
// in five flat bands with its colours a little stronger, and dark ink
// along its edges `ink` (z) thick.
fn cartoon(at: vec2<f32>) -> vec4<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let ink = clamp(it.kind_numbers.z, 0.0, 1.0);
    let step = texel() * max(scale() * (1.0 + 2.5 * ink), 1.0);
    let c = light_of(textureSampleLevel(source, smooth_sampler, at, 0.0));
    var soft = c.rgb;
    for (var i = 0; i < 4; i++) {
        let a = f32(i) * 1.5707963 + 0.785;
        soft += light_of(textureSampleLevel(source, smooth_sampler, at + vec2<f32>(cos(a), sin(a)) * step * 1.5, 0.0)).rgb;
    }
    soft /= 5.0;
    let shown = pow(clamp(soft, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.4));
    let light = max(shown.r, max(shown.g, shown.b));
    let banded = floor(light * 5.0 + 0.5) / 5.0;
    let grey = vec3<f32>(luma(shown));
    let stronger = clamp(grey + (shown - grey) * 1.3, vec3<f32>(0.0), vec3<f32>(1.0));
    let flat = stronger * banded / max(light, 0.0001);
    let lined = clamp(edge_at(at, step) * 3.0 - 0.25, 0.0, 1.0);
    let toon = pow(clamp(flat, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.4)) * (1.0 - lined);
    return stored(mix(c.rgb, toon, amount), c.a);
}

// 47: its edges glowing in their own colours on black, `amount` (y)
// strong, `width` (z) wide: a sharp edge and a softer one wider out.
fn neon(at: vec2<f32>) -> vec4<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let width = clamp(it.kind_numbers.z, 0.0, 1.0);
    let step = texel() * max(scale() * (1.0 + 3.0 * width), 1.0);
    let c = light_of(textureSampleLevel(source, smooth_sampler, at, 0.0));
    let edge = clamp(edge_at(at, step) * 3.0, 0.0, 1.0) + 0.5 * clamp(edge_at(at, step * 3.0) * 2.0, 0.0, 1.0);
    // Its colour at full strength, as a glowing tube's.
    let most = max(c.r, max(c.g, c.b));
    let hue = select(vec3<f32>(1.0), c.rgb / max(most, 0.0001), most > 0.001);
    let glowing = pow(hue, vec3<f32>(2.0)) * edge * 2.0;
    return stored(mix(c.rgb, glowing, amount), c.a);
}

// 48: as a heat camera: brightness as shown from dark blue through purple,
// red and yellow to white; or (`night`, z) as night vision: green, brighter,
// with noise new each frame and dark round the edge. Mixed in by `amount` (y).
fn heat(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let v = pow(clamp(luma(max(p.rgb, vec3<f32>(0.0))), 0.0, 1.0), 1.0 / 2.4);
    var to = vec3<f32>(0.0);
    if it.kind_numbers.z > 0.5 {
        let size = it.linear_size_seed.yz;
        let seed = u32(it.linear_size_seed.w);
        let noise = hash(u32(at.x * size.x) * 73856093u ^ u32(at.y * size.y) * 19349663u ^ seed * 83492791u) - 0.5;
        let lit = clamp(v * 1.6 + noise * 0.15, 0.0, 1.0);
        let d = (at - vec2<f32>(0.5)) * vec2<f32>(size.x / size.y, 1.0);
        let round = 1.0 - smoothstep(0.42, 0.55, length(d));
        to = pow(vec3<f32>(0.15, 1.0, 0.25) * lit * round, vec3<f32>(2.4));
    } else {
        let stops = array<vec3<f32>, 6>(
            vec3<f32>(0.0, 0.0, 0.15),
            vec3<f32>(0.25, 0.0, 0.55),
            vec3<f32>(0.8, 0.0, 0.45),
            vec3<f32>(1.0, 0.35, 0.0),
            vec3<f32>(1.0, 0.85, 0.0),
            vec3<f32>(1.0, 1.0, 1.0),
        );
        let x = v * 5.0;
        let i = min(u32(floor(x)), 4u);
        let shown = mix(stops[i], stops[i + 1u], x - f32(i));
        to = pow(shown, vec3<f32>(2.4));
    }
    return mix(p.rgb, to, amount);
}

// 49: brightness as shown made colours: the paint colour at the darkest,
// the spot's (a second colour) half way and the first limit row's at the
// brightest, all light; mixed in by `amount` (y).
fn gradient_map(p: vec4<f32>) -> vec3<f32> {
    let v = pow(clamp(luma(max(p.rgb, vec3<f32>(0.0))), 0.0, 1.0), 1.0 / 2.4);
    let low = pow(max(it.paint.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4));
    let mid = pow(max(it.spot.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4));
    let high = pow(max(it.limits[0].rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4));
    let shown = select(mix(mid, high, v * 2.0 - 1.0), mix(low, mid, v * 2.0), v < 0.5);
    return mix(p.rgb, pow(shown, vec3<f32>(2.4)), clamp(it.kind_numbers.y, 0.0, 1.0));
}

// 50: grey but for colours whose hue is within `width` (w) of `hue` (z),
// both 0-1 round from red, softly at the edge of the range; colours with
// little colour in them go grey too. Mixed in by `amount` (y).
fn popped(p: vec4<f32>) -> vec3<f32> {
    let c = pow(clamp(p.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.4));
    let most = max(c.r, max(c.g, c.b));
    let least = min(c.r, min(c.g, c.b));
    let chroma = most - least;
    var h = 0.0;
    if chroma > 0.0001 {
        if most == c.r {
            h = fract(((c.g - c.b) / chroma) / 6.0 + 1.0);
        } else if most == c.g {
            h = ((c.b - c.r) / chroma + 2.0) / 6.0;
        } else {
            h = ((c.r - c.g) / chroma + 4.0) / 6.0;
        }
    }
    let away = abs(fract(h - it.kind_numbers.z + 0.5) - 0.5);
    let width = max(it.kind_numbers.w, 0.001);
    let kept = (1.0 - smoothstep(width, width * 1.5 + 0.02, away)) * smoothstep(0.05, 0.2, chroma / max(most, 0.0001));
    let grey = vec3<f32>(luma(max(p.rgb, vec3<f32>(0.0))));
    return mix(p.rgb, mix(grey, p.rgb, kept), clamp(it.kind_numbers.y, 0.0, 1.0));
}

// 51: turned `angle` (y, radians) round the upright line `pivot` (z, 0-1
// across), seen in perspective by an eye two picture heights in front of
// its middle, darker by `shade` (w) as it faces away. Measured in picture
// heights; what it doesn't cover is see-through.
fn turned(at: vec2<f32>) -> vec4<f32> {
    let size = it.linear_size_seed.yz;
    let wide = size.x / size.y;
    let angle = it.kind_numbers.y;
    let pivot = it.kind_numbers.z;
    let eye = vec3<f32>(0.5 * wide, 0.0, -2.0);
    let screen = vec3<f32>(at.x * wide, at.y - 0.5, 0.0);
    let axis = vec3<f32>(pivot * wide, 0.0, 0.0);
    let along = vec3<f32>(cos(angle), 0.0, sin(angle));
    let normal = vec3<f32>(-sin(angle), 0.0, cos(angle));
    let ray = screen - eye;
    let facing = dot(normal, ray);
    if abs(facing) < 0.00001 {
        return vec4<f32>(0.0);
    }
    let far = dot(normal, axis - eye) / facing;
    if far <= 0.0 {
        return vec4<f32>(0.0);
    }
    let hit = eye + ray * far;
    let s = dot(hit - axis, along);
    let taken = vec2<f32>(pivot + s / wide, hit.y + 0.5);
    let inside = all(taken >= vec2<f32>(0.0)) && all(taken <= vec2<f32>(1.0));
    if !inside {
        return vec4<f32>(0.0);
    }
    let c = light_of(textureSampleLevel(source, smooth_sampler, taken, 0.0));
    let darker = 1.0 - clamp(it.kind_numbers.w, 0.0, 1.0) * abs(sin(angle));
    return stored(c.rgb * darker, c.a);
}

// Two numbers 0-1 from a cell of a grid and a seed.
fn hash2(cell: vec2<f32>, seed: u32) -> vec2<f32> {
    let n = u32(i32(cell.x) + 4096) * 73856093u ^ u32(i32(cell.y) + 4096) * 19349663u ^ seed * 83492791u;
    return vec2<f32>(hash(n), hash(n ^ 0x9e3779b9u));
}

// 53: particles drifting over the picture, `style` (y): 0 snow, 1 rain,
// 2 confetti, 3 sparks, 4 embers, 5 dust; `amount` (z) of the cells of
// three grids (the nearer, the larger and faster) hold one, moving at
// `speed` (w), `time` (spot.x) seconds in. Measured in picture heights, so
// the same at any size.
fn particles(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let style = i32(round(it.kind_numbers.y));
    let amount = clamp(it.kind_numbers.z, 0.0, 1.0);
    let speed = 0.2 + 1.8 * clamp(it.kind_numbers.w, 0.0, 1.0);
    let t = it.spot.x;
    let size = it.linear_size_seed.yz;
    let pos = vec2<f32>(at.x * size.x / size.y, at.y);
    var rgb = p.rgb;
    for (var layer = 0; layer < 3; layer++) {
        let near = f32(layer);
        let cell_size = 0.06 + 0.04 * near;
        var way = vec2<f32>(0.0, 1.0);
        var pace = 0.12 + 0.08 * near;
        if style == 1 {
            way = vec2<f32>(-0.15, 1.0);
            pace = 1.2 + 0.4 * near;
        } else if style == 3 {
            way = vec2<f32>(0.1, -1.0);
            pace = 0.35 + 0.15 * near;
        } else if style == 4 {
            way = vec2<f32>(0.05, -1.0);
            pace = 0.08 + 0.04 * near;
        } else if style == 5 {
            way = vec2<f32>(0.6, 0.2);
            pace = 0.02 + 0.01 * near;
        }
        let moved = pos - way * t * pace * speed;
        let cell = floor(moved / cell_size);
        let local = fract(moved / cell_size);
        let seed = u32(layer * 17 + style * 101 + 7);
        let pick = hash2(cell, seed);
        if pick.x > amount {
            continue;
        }
        var centre = hash2(cell, seed + 3u) * 0.6 + vec2<f32>(0.2);
        // Snow and confetti sway as they fall.
        if style == 0 || style == 2 {
            centre.x += 0.2 * sin(t * 1.5 + pick.y * 6.2831853);
        }
        var d = (local - centre) * cell_size;
        var colour = vec3<f32>(1.0);
        var radius = 0.004 + 0.003 * near;
        var add = false;
        var shown = 1.0;
        if style == 1 {
            d.y *= 0.12;
            radius = 0.0015 + 0.0008 * near;
            colour = vec3<f32>(0.6, 0.7, 0.85);
            shown = 0.5;
        } else if style == 2 {
            let turn = t * (2.0 + 3.0 * pick.y) + pick.y * 6.2831853;
            let r = vec2<f32>(cos(turn) * d.x - sin(turn) * d.y, sin(turn) * d.x + cos(turn) * d.y);
            d = vec2<f32>(r.x, r.y * 2.5);
            let palette = array<vec3<f32>, 5>(
                vec3<f32>(1.0, 0.15, 0.2),
                vec3<f32>(1.0, 0.8, 0.0),
                vec3<f32>(0.1, 0.6, 1.0),
                vec3<f32>(0.2, 0.85, 0.3),
                vec3<f32>(0.9, 0.3, 1.0),
            );
            colour = palette[u32(pick.y * 5.0) % 5u];
            radius = 0.006 + 0.003 * near;
            // Square corners: the larger of the two.
            d = vec2<f32>(max(abs(d.x), abs(d.y)), 0.0);
        } else if style == 3 {
            colour = vec3<f32>(8.0, 4.0, 1.0);
            radius = 0.003 + 0.0015 * near;
            add = true;
            shown = 0.5 + 0.5 * sin(t * 20.0 + pick.y * 40.0);
        } else if style == 4 {
            colour = vec3<f32>(3.0, 0.9, 0.15);
            radius = 0.003 + 0.002 * near;
            add = true;
            shown = 0.6 + 0.4 * sin(t * 6.0 + pick.y * 30.0);
        } else if style == 5 {
            colour = vec3<f32>(1.0, 0.95, 0.85);
            radius = 0.0012 + 0.0008 * near;
            shown = 0.35;
        }
        let soft = 1.0 - smoothstep(radius * 0.5, radius, length(d));
        let a = soft * shown;
        if add {
            rgb += colour * a;
        } else {
            rgb = mix(rgb, colour, a);
        }
    }
    return rgb;
}

// 54: smudges on the lens, lit by the picture's light around them: a few
// soft blobs and streaks at places of their own, brighter where the
// picture near them is bright, `amount` (y) strong.
fn dirty(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let size = it.linear_size_seed.yz;
    let pos = vec2<f32>(at.x * size.x / size.y, at.y);
    var smudge = 0.0;
    for (var i = 0u; i < 14u; i++) {
        let c = hash2(vec2<f32>(f32(i), 3.0), 41u) * vec2<f32>(size.x / size.y, 1.0);
        let r = 0.05 + 0.15 * hash(i * 7919u + 3u);
        let stretch = vec2<f32>(1.0, 0.5 + hash(i * 104729u + 5u));
        let d = length((pos - c) * stretch) / r;
        smudge += (1.0 - smoothstep(0.3, 1.0, d)) * (0.3 + 0.7 * hash(i * 31u + 1u));
    }
    smudge = clamp(smudge, 0.0, 1.0);
    // The light around: the picture at eight places nearby, far apart.
    var light = vec3<f32>(0.0);
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.7853982;
        let near = clamp(at + vec2<f32>(cos(a), sin(a)) * 0.12, vec2<f32>(0.0), vec2<f32>(1.0));
        light += light_of(textureSampleLevel(source, smooth_sampler, near, 0.0)).rgb;
    }
    light /= 8.0;
    return p.rgb + smudge * light * amount * 1.5;
}

// 55: rays of light streaming from the bright parts of the picture away
// from `at` (zw): the picture's light above a threshold gathered along the
// line towards it, fading, added by `amount` (y).
fn rays(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    let towards = it.kind_numbers.zw - at;
    var sum = vec3<f32>(0.0);
    var weight = 1.0;
    for (var i = 0; i < 32; i++) {
        let taken = at + towards * (f32(i) / 32.0) * 0.8;
        let c = light_of(textureSampleLevel(source, smooth_sampler, taken, 0.0)).rgb;
        let bright = max(c - vec3<f32>(0.5), vec3<f32>(0.0));
        sum += bright * weight;
        weight *= 0.95;
    }
    return p.rgb + sum / 8.0 * amount * vec3<f32>(1.0, 0.92, 0.8);
}

// How far `q` is from the segment from `a` to `b`, and how far along it
// (0-1) the nearest point is.
fn segment(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let ab = b - a;
    let t = clamp(dot(q - a, ab) / max(dot(ab, ab), 0.000001), 0.0, 1.0);
    return vec2<f32>(length(q - a - ab * t), t);
}

// 56: a callout in the paint colour: `shape` (y) 0 a ring round the point
// (spot.xy), 1 a box round it, 2 an arrow coming in to it from the lower
// left; `size` (z) a share of the picture's height; only `drawn` (w) of its
// line drawn, from its start. Measured in picture heights, with a soft
// edge of a pixel.
fn callout(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let size = it.linear_size_seed.yz;
    let wide = size.x / size.y;
    let q = vec2<f32>(at.x * wide, at.y);
    let c = vec2<f32>(it.spot.x * wide, it.spot.y);
    let r = max(it.kind_numbers.z, 0.01) * 0.5;
    let drawn = clamp(it.kind_numbers.w, 0.0, 1.0);
    let width = max(r * 0.08, 0.004);
    let pixel = 1.0 / size.y;
    var away = 1.0e9;
    let shape = i32(round(it.kind_numbers.y));
    if shape == 0 {
        let d = q - c;
        let turned = fract(atan2(d.x, -d.y) / 6.2831853 + 1.0);
        if turned <= drawn {
            away = abs(length(d) - r);
        }
    } else if shape == 1 {
        let corners = array<vec2<f32>, 5>(
            c + vec2<f32>(-r * 1.4, -r),
            c + vec2<f32>(r * 1.4, -r),
            c + vec2<f32>(r * 1.4, r),
            c + vec2<f32>(-r * 1.4, r),
            c + vec2<f32>(-r * 1.4, -r),
        );
        // The four sides, each a quarter of the way round.
        for (var i = 0; i < 4; i++) {
            let side = segment(q, corners[i], corners[i + 1]);
            if (f32(i) + side.y) / 4.0 <= drawn {
                away = min(away, side.x);
            }
        }
    } else {
        let tail = c + vec2<f32>(-r * 2.0, r * 1.6);
        let shaft = segment(q, tail, c);
        if shaft.y <= drawn {
            away = shaft.x;
        }
        // The head once the shaft is all but there.
        if drawn > 0.85 {
            let back = normalize(tail - c) * r * 0.6;
            let side = vec2<f32>(-back.y, back.x) * 0.6;
            away = min(away, segment(q, c, c + back + side).x);
            away = min(away, segment(q, c, c + back - side).x);
        }
    }
    let ink = clamp((width - away) / pixel + 0.5, 0.0, 1.0);
    return mix(p.rgb, it.paint.rgb, ink);
}

// 57: a bar along the bottom (or the top, z) as thick as a fortieth of the
// picture's height, `done` (y) of it filled in the paint colour from the
// left, the rest a dark track.
fn progress(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let thick = 0.025;
    let from_edge = select(1.0 - at.y, at.y, it.kind_numbers.z > 0.5);
    if from_edge > thick {
        return p.rgb;
    }
    let filled = at.x <= clamp(it.kind_numbers.y, 0.0, 1.0);
    return select(mix(p.rgb, vec3<f32>(0.0), 0.5), it.paint.rgb, filled);
}

// Whether the seven segments of digit `d` (0-9) light segment `s`: a top,
// b top right, c bottom right, d bottom, e bottom left, f top left, g middle.
fn segment_lit(d: u32, s: u32) -> bool {
    let masks = array<u32, 10>(0x3fu, 0x06u, 0x5bu, 0x4fu, 0x66u, 0x6du, 0x7du, 0x07u, 0x7fu, 0x6fu);
    return (masks[d % 10u] >> s & 1u) == 1u;
}

// How far `q` (in a digit's own units: one wide, two tall, its middle at
// the origin) is from the lit segments of `d`.
fn digit(q: vec2<f32>, d: u32) -> f32 {
    let ends = array<vec4<f32>, 7>(
        vec4<f32>(-0.4, -0.9, 0.4, -0.9),
        vec4<f32>(0.5, -0.8, 0.5, -0.1),
        vec4<f32>(0.5, 0.1, 0.5, 0.8),
        vec4<f32>(-0.4, 0.9, 0.4, 0.9),
        vec4<f32>(-0.5, 0.1, -0.5, 0.8),
        vec4<f32>(-0.5, -0.8, -0.5, -0.1),
        vec4<f32>(-0.4, 0.0, 0.4, 0.0),
    );
    var away = 1.0e9;
    for (var s = 0u; s < 7u; s++) {
        if segment_lit(d, s) {
            away = min(away, segment(q, ends[s].xy, ends[s].zw).x);
        }
    }
    return away;
}

// 58: minutes and seconds of `seconds` (y), rounded up, as four lit
// digits and a colon in the paint colour on a dark plate, its middle at
// spot.xy, `size` (z) of the picture's height tall.
fn timer(p: vec4<f32>, at: vec2<f32>) -> vec3<f32> {
    let size = it.linear_size_seed.yz;
    let wide = size.x / size.y;
    let tall = max(it.kind_numbers.z, 0.02);
    let unit = tall / 2.6;
    let q = (vec2<f32>(at.x * wide, at.y) - vec2<f32>(it.spot.x * wide, it.spot.y)) / unit;
    // The plate, then the digits: 1.5 units apart, the colon between.
    let plate = abs(q) - vec2<f32>(3.9, 1.3);
    if max(plate.x, plate.y) > 0.0 {
        return p.rgb;
    }
    let total = u32(ceil(max(it.kind_numbers.y, 0.0)));
    let minutes = min(total / 60u, 99u);
    let secs = total % 60u;
    let digits = array<u32, 4>(minutes / 10u, minutes % 10u, secs / 10u, secs % 10u);
    let places = array<f32, 4>(-3.0, -1.6, 1.6, 3.0);
    var away = 1.0e9;
    for (var i = 0; i < 4; i++) {
        away = min(away, digit((q - vec2<f32>(places[i], 0.0)) * vec2<f32>(1.0, 1.0), digits[i]));
    }
    away = min(away, length(q - vec2<f32>(0.0, -0.45)) - 0.08);
    away = min(away, length(q - vec2<f32>(0.0, 0.45)) - 0.08);
    let pixel = 1.0 / (size.y * unit);
    let ink = clamp((0.12 - away) / pixel + 0.5, 0.0, 1.0);
    let behind = mix(p.rgb, vec3<f32>(0.0), 0.65);
    return mix(behind, it.paint.rgb, ink);
}

// A five-pointed star `r` from its middle to its points, its inner corners
// `inner` of the way: the distance to its edge, below none inside.
fn star(p_in: vec2<f32>, r: f32, inner: f32) -> f32 {
    let k1 = vec2<f32>(0.809016994375, -0.587785252292);
    let k2 = vec2<f32>(-k1.x, k1.y);
    var p = vec2<f32>(abs(p_in.x), p_in.y);
    p -= 2.0 * max(dot(k1, p), 0.0) * k1;
    p -= 2.0 * max(dot(k2, p), 0.0) * k2;
    p.x = abs(p.x);
    p.y -= r;
    let ba = inner * vec2<f32>(-k1.y, k1.x) - vec2<f32>(0.0, 1.0);
    let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}

// A heart about one tall, its tip at the origin, y up: the distance to its
// edge, below none inside.
fn heart(p_in: vec2<f32>) -> f32 {
    let p = vec2<f32>(abs(p_in.x), p_in.y);
    if p.y + p.x > 1.0 {
        return length(p - vec2<f32>(0.25, 0.75)) - 0.35355339;
    }
    let a = p - vec2<f32>(0.0, 1.0);
    let b = p - 0.5 * max(p.x + p.y, 0.0);
    return sqrt(min(dot(a, a), dot(b, b))) * sign(p.x - p.y);
}

// 42: how much of the picture at `at` shows inside shape `shape` (y)
// `done` (z) of the way to covering it all, softened over a pixel or two.
// Measured from the middle in halves of the picture's height, y up.
fn shaped(at: vec2<f32>) -> f32 {
    let size = it.linear_size_seed.yz;
    let shape = i32(round(it.kind_numbers.y));
    let done = clamp(it.kind_numbers.z, 0.0, 1.0);
    if done >= 1.0 {
        return 1.0;
    }
    if done <= 0.0 {
        return 0.0;
    }
    let half = 0.5 * size.y;
    let p = vec2<f32>((at.x - 0.5) * size.x, (0.5 - at.y) * size.y) / half;
    let pixel = 1.5 / half;
    // How far out a corner is.
    let corner = length(vec2<f32>(size.x / size.y, 1.0));
    var inside = 0.0;
    switch shape {
        case 0: {
            inside = done * corner - length(p);
        }
        case 1: {
            // Round from the top, clockwise: the hand at `done` of a turn.
            let turned = fract(atan2(p.x, p.y) / 6.2831853 + 1.0);
            inside = (done - turned) * length(p) * 6.2831853;
        }
        case 2: {
            let blind = fract(at.y * 10.0);
            inside = (done - blind) * size.y / 10.0 / half;
        }
        case 3: {
            inside = done * size.x / size.y - abs(p.x);
        }
        case 4: {
            inside = -star(p, done * corner * 2.6, 0.45);
        }
        case 5: {
            let grow = done * corner * 2.2;
            inside = -heart(p / grow + vec2<f32>(0.0, 0.55)) * grow;
        }
        case 7: {
            // An ink blot: a circle with a ragged edge that spreads.
            let a = atan2(p.y, p.x);
            let ragged = 0.18 * sin(a * 5.0 + 1.3) + 0.12 * sin(a * 9.0 + 0.4) + 0.07 * sin(a * 17.0 + 2.1);
            let speck = hash(u32(floor(at.x * size.x / 3.0)) * 73856093u ^ u32(floor(at.y * size.y / 3.0)) * 19349663u);
            inside = done * corner * 1.4 * (1.0 + ragged) - length(p) + (speck - 0.5) * 0.04;
        }
        default: {
            inside = done * (size.x / size.y + 1.0) - abs(p.x) - abs(p.y);
        }
    }
    return clamp(inside / pixel + 0.5, 0.0, 1.0);
}

// 27: bent as through a lens by `bend` (y, -1 to 1). Measured in pixels
// from the middle, a corner 1 away: the corners stay put and the middle is
// taken from up to 0.4 nearer (bulging) or further (pinched). What would
// come from outside the picture is see-through.
fn lensed(at: vec2<f32>) -> vec4<f32> {
    let size = it.linear_size_seed.yz;
    let d = (at - vec2<f32>(0.5)) * size;
    let corner = length(size * 0.5);
    let r2 = dot(d, d) / (corner * corner);
    let factor = 1.0 - 0.4 * clamp(it.kind_numbers.y, -1.0, 1.0) * (1.0 - r2);
    let taken = vec2<f32>(0.5) + d * factor / size;
    let inside = all(taken >= vec2<f32>(0.0)) && all(taken <= vec2<f32>(1.0));
    return select(vec4<f32>(0.0), textureSampleLevel(source, smooth_sampler, taken, 0.0), inside);
}

// 28: repeated `across` (y) times across and down.
fn tiled(at: vec2<f32>) -> vec4<f32> {
    let n = max(round(it.kind_numbers.y), 1.0);
    return textureSampleLevel(source, smooth_sampler, fract(at * n), 0.0);
}

// 29: mirrored round the middle in `wedges` (y) wedges turned `turn` (z,
// radians): each wedge is the first, every other one mirrored, so the
// edges meet. In pixels, so the wedges keep their angles.
fn kaleidoscope(at: vec2<f32>) -> vec4<f32> {
    let size = it.linear_size_seed.yz;
    let d = (at - vec2<f32>(0.5)) * size;
    let wedge = 6.2831853 / max(round(it.kind_numbers.y), 2.0);
    let turn = it.kind_numbers.z;
    var a = atan2(d.y, d.x) - turn;
    a = a - wedge * floor(a / wedge);
    if a > wedge * 0.5 {
        a = wedge - a;
    }
    a = a + turn;
    let taken = vec2<f32>(0.5) + vec2<f32>(cos(a), sin(a)) * length(d) / size;
    return textureSampleLevel(source, smooth_sampler, taken, 0.0);
}

// 30-32: looks on light. Posterise: `shades` (y) shades of each colour,
// as shown. Halftone: dots `size` (y, reference pixels) apart on a grid
// turned 45 degrees, each the colour at its middle on black, its area that
// colour's brightness as shown, mixed in by `amount` (z). Scanlines: dark
// lines `size` (z, reference pixels) apart, `amount` (y) dark at their
// middle, smoothly in between.
fn printed(p: vec4<f32>, at: vec2<f32>, kind: i32) -> vec3<f32> {
    if kind == 30 {
        let n = max(round(it.kind_numbers.y), 2.0) - 1.0;
        let v = pow(clamp(p.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.4));
        return pow(round(v * n) / n, vec3<f32>(2.4));
    }
    if kind == 31 {
        let size = it.linear_size_seed.yz;
        let cell = max(it.kind_numbers.y * scale(), 2.0);
        let px = at * size;
        // Into the turned grid, to the dot's middle, and back.
        let turned = vec2<f32>(px.x + px.y, px.y - px.x) * 0.70710678 / cell;
        let middle_turned = (floor(turned) + vec2<f32>(0.5)) * cell;
        let middle = vec2<f32>(middle_turned.x - middle_turned.y, middle_turned.x + middle_turned.y) * 0.70710678;
        let colour = light_of(textureSampleLevel(source, smooth_sampler, middle / size, 0.0));
        let shown = pow(clamp(luma(colour.rgb), 0.0, 1.0), 1.0 / 2.4);
        // The dot covers about as much of its cell as the colour is bright.
        let radius = sqrt(shown / 3.14159265) * cell;
        let inked = clamp(radius - length(px - middle) + 0.5, 0.0, 1.0);
        return mix(p.rgb, colour.rgb * inked, clamp(it.kind_numbers.z, 0.0, 1.0));
    }
    let apart = max(it.kind_numbers.z * scale(), 2.0);
    let y = at.y * it.linear_size_seed.z;
    let wave = 0.5 + 0.5 * cos(6.2831853 * y / apart);
    return p.rgb * (1.0 - clamp(it.kind_numbers.y, 0.0, 1.0) * wave);
}

// 33-36: light and action on light, in pixels so shapes keep their
// proportions. A light leak: two soft blobs of the paint colour added in,
// sliding along the top and the bottom as `phase` (z) goes from 0 to 1. A
// lens flare: a bright core at its point (zw), a streak across, and rings
// on the line from it through the middle. Speed lines: in 240 slices of
// the turn round their point (zw), a third of them, picked by the frame's
// seed, white from a random distance out to the edge, faint near its
// start. An impact frame: white above `threshold` (y), black below, the
// other way round with `invert` (z).
fn lit(p: vec4<f32>, at: vec2<f32>, kind: i32) -> vec3<f32> {
    let size = it.linear_size_seed.yz;
    let px = at * size;
    let tall = size.y;
    let amount = clamp(it.kind_numbers.y, 0.0, 1.0);
    if kind == 33 {
        let phase = it.kind_numbers.z;
        let one = vec2<f32>(fract(phase) * 1.4 - 0.2, 0.0) * size;
        let two = vec2<f32>(1.2 - fract(phase + 0.37) * 1.4, 1.0) * size;
        let reach = 0.55 * tall;
        let glow = exp(-dot(px - one, px - one) / (reach * reach)) + 0.8 * exp(-dot(px - two, px - two) / (reach * reach));
        return p.rgb + it.paint.rgb * glow * amount * 1.5;
    }
    if kind == 34 {
        let light = it.kind_numbers.zw * size;
        let d = px - light;
        let core = exp(-dot(d, d) / pow(0.04 * tall, 2.0)) * 4.0 + exp(-length(d) / (0.12 * tall)) * 0.6;
        let streak = exp(-abs(d.y) / (0.006 * tall)) * exp(-abs(d.x) / (0.45 * tall)) * 1.2;
        var rings = 0.0;
        let middle = size * 0.5;
        for (var i = 1; i <= 3; i++) {
            let along = light + (middle - light) * (0.6 * f32(i));
            let r = length(px - along);
            let ring = 0.03 * tall * f32(i);
            rings += exp(-pow((r - ring) / (0.008 * tall), 2.0)) * 0.25 + exp(-r * r / pow(ring * 0.6, 2.0)) * 0.12;
        }
        let warm = vec3<f32>(1.0, 0.85, 0.6);
        return p.rgb + (vec3<f32>(core + streak) + warm * rings) * amount;
    }
    if kind == 35 {
        let centre = it.kind_numbers.zw * size;
        let d = px - centre;
        let slice = u32(floor((atan2(d.y, d.x) / 6.2831853 + 0.5) * 240.0));
        let seed = u32(it.linear_size_seed.w);
        let shown = hash(slice * 2654435761u ^ seed * 40503u + 11u) < 0.35 * (0.3 + amount);
        let corner = length(max(centre, size - centre));
        let start = (0.35 + 0.55 * hash(slice * 7919u ^ seed * 31337u + 5u) * (1.2 - amount)) * corner;
        let r = length(d);
        let streak = select(0.0, smoothstep(start, start + 0.15 * corner, r), shown && r > start);
        return mix(p.rgb, vec3<f32>(1.0), streak * 0.9);
    }
    let shown = pow(clamp(luma(max(p.rgb, vec3<f32>(0.0))), 0.0, 1.0), 1.0 / 2.4);
    var white = shown > it.kind_numbers.y;
    if it.kind_numbers.z > 0.5 {
        white = !white;
    }
    return select(vec3<f32>(0.0), vec3<f32>(1.0), white);
}

// 37: only what is brighter, as shown, than 1 - `done` (y) stays, over an
// edge `softness` (z) wide: at 0 nothing shows, at 1 all of it, the
// brightest parts first.
fn revealed(p: vec4<f32>) -> vec4<f32> {
    let soft = max(it.kind_numbers.z, 0.001);
    let shown = pow(clamp(luma(max(p.rgb, vec3<f32>(0.0))), 0.0, 1.0), 1.0 / 2.4);
    let line = (1.0 - it.kind_numbers.y) * (1.0 + soft);
    let kept = clamp((shown + soft - line) / soft, 0.0, 1.0);
    return stored(p.rgb, p.a * kept);
}

// 38: smeared along a movement (motion blur). `back` (kind_numbers.yzw,
// spot.xyz: a, b, c, d, e, f) takes this place to where what is here was
// when the shutter opened; 24 samples along the way, none from outside
// the picture.
fn motion(at: vec2<f32>) -> vec4<f32> {
    let a = it.kind_numbers.yzw;
    let b = it.spot.xyz;
    let was = vec2<f32>(a.x * at.x + a.y * at.y + b.y, a.z * at.x + b.x * at.y + b.z);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 24; i++) {
        let taken = mix(at, was, f32(i) / 23.0);
        let inside = all(taken >= vec2<f32>(0.0)) && all(taken <= vec2<f32>(1.0));
        sum += select(vec4<f32>(0.0), textureSampleLevel(source, smooth_sampler, taken, 0.0), inside);
    }
    return sum / 24.0;
}

// A smooth noise 0-1 over the plane, one value a unit apart, eased
// between.
fn soft_noise(q: vec2<f32>, seed: u32) -> f32 {
    let c = floor(q);
    let f = fract(q);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(c, seed).x;
    let b = hash2(c + vec2<f32>(1.0, 0.0), seed).x;
    let d = hash2(c + vec2<f32>(0.0, 1.0), seed).x;
    let e = hash2(c + vec2<f32>(1.0, 1.0), seed).x;
    return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
}

// 59: the picture pushed about, `style` (y): 0 in waves, 1 in rings from
// a point, 2 swirled round it, 3 bulging out from it (pinched in when
// `amount` is negative), 4 shimmering as over hot ground, 5 through
// frosted glass, 6 drifting. `amount` (z), `size` (w), and the speed,
// point and time in the third row (spot). Worked out in pixels against
// the picture's height, so it looks the same at any size; taken from
// inside the picture, so its edges stay and nothing is see-through.
fn warped(at: vec2<f32>) -> vec4<f32> {
    let style = i32(round(it.kind_numbers.y));
    let amount = it.kind_numbers.z;
    let size = it.kind_numbers.w;
    let speed = it.spot.x;
    let time = it.spot.w;
    let px = it.linear_size_seed.yz;
    let h = px.y;
    let p = at * px;
    let c = it.spot.yz * px;
    let d = p - c;
    let r = length(d);
    var taken_from = p;
    if style == 0 {
        let wave = mix(0.05, 0.8, size) * h;
        let phase = time * speed * 8.0;
        let push = vec2<f32>(
            sin(6.2831853 * p.y / wave + phase),
            0.35 * sin(6.2831853 * p.x / (wave * 1.3) + phase * 0.8),
        );
        taken_from = p + push * amount * 0.03 * h;
    } else if style == 1 {
        let apart = mix(0.02, 0.3, size) * h;
        let ring = sin(6.2831853 * r / apart - time * speed * 12.0);
        let fade = 1.0 / (1.0 + r / (0.5 * h));
        taken_from = p + d / max(r, 0.001) * ring * amount * 0.02 * h * fade;
    } else if style == 2 {
        let t = clamp(1.0 - r / max(size * h, 1.0), 0.0, 1.0);
        let a = amount * 6.2831853 * t * t;
        let cs = cos(a);
        let sn = sin(a);
        taken_from = c + vec2<f32>(d.x * cs - d.y * sn, d.x * sn + d.y * cs);
    } else if style == 3 {
        // Taken from nearer the point to swell (or further to pinch),
        // most at it and smoothly less to the radius, never folding over.
        let t = clamp(r / max(size * h, 1.0), 0.0, 1.0);
        taken_from = c + d * (1.0 - 0.8 * amount * (1.0 - t) * (1.0 - t));
    } else if style == 4 {
        let q = vec2<f32>(
            p.x / (mix(0.01, 0.08, size) * h),
            p.y / (mix(0.02, 0.15, size) * h) + time * speed * 4.0,
        );
        let n = vec2<f32>(soft_noise(q, 3u), soft_noise(q, 11u)) - 0.5;
        taken_from = p + n * amount * 0.012 * h;
    } else if style == 5 {
        let grain = max(mix(1.0, 6.0, size) * scale(), 1.0);
        let tick = floor(time * speed * 12.0);
        let j = hash2(floor(p / grain) + vec2<f32>(tick * 31.0, 0.0), 7u) - 0.5;
        taken_from = p + j * amount * 0.04 * h;
    } else {
        let q = p / (mix(0.1, 0.6, size) * h) + vec2<f32>(0.5, 0.3) * time * speed;
        let n = vec2<f32>(soft_noise(q, 5u), soft_noise(q, 13u)) - 0.5;
        taken_from = p + n * amount * 0.08 * h;
    }
    let taken = clamp(taken_from / px, vec2<f32>(0.0), vec2<f32>(1.0));
    return textureSampleLevel(source, smooth_sampler, taken, 0.0);
}

// 60: the picture an effect made (source) mixed with the one before it
// (other) by its mask, placed in shares of the picture as it came (spot:
// where that is now, left, top, right and bottom).
fn masked(at: vec2<f32>) -> vec4<f32> {
    let after = textureSampleLevel(source, smooth_sampler, at, 0.0);
    let before = textureSampleLevel(other, smooth_sampler, at, 0.0);
    let local = (at - it.spot.xy) / max(it.spot.zw - it.spot.xy, vec2<f32>(0.00001));
    return mix(before, after, mask_weight(local));
}

@fragment
fn effect(in: Corner) -> @location(0) vec4<f32> {
    let kind = i32(round(it.kind_numbers.x));
    if kind == 9 {
        return moved(in.at);
    }
    if kind == 38 {
        return motion(in.at);
    }
    if kind == 11 {
        return mirrored(in.at);
    }
    if kind == 13 {
        return roomy(in.at);
    }
    if kind == 15 {
        return silhouette(in.at);
    }
    if kind == 23 {
        return split(in.at);
    }
    if kind == 24 {
        return smeared(in.at);
    }
    if kind == 25 {
        return radial(in.at);
    }
    if kind == 26 {
        return glitched(in.at);
    }
    if kind == 40 {
        return rewound(in.at);
    }
    if kind == 41 {
        return covered(in.at);
    }
    if kind == 43 {
        return old_film(in.at);
    }
    if kind == 46 {
        return cartoon(in.at);
    }
    if kind == 51 {
        return turned(in.at);
    }
    if kind == 52 {
        let scale = max(it.kind_numbers.yz, vec2<f32>(0.001));
        let taken = vec2<f32>(0.5) + (in.at - vec2<f32>(0.5)) / scale;
        let inside = all(taken >= vec2<f32>(0.0)) && all(taken <= vec2<f32>(1.0));
        return select(vec4<f32>(0.0), textureSampleLevel(source, smooth_sampler, taken, 0.0), inside);
    }
    if kind == 47 {
        return neon(in.at);
    }
    if kind == 44 {
        return taped(in.at);
    }
    if kind == 45 {
        return crt(in.at);
    }
    if kind == 42 {
        return textureSampleLevel(source, smooth_sampler, in.at, 0.0) * shaped(in.at);
    }
    if kind == 59 {
        return warped(in.at);
    }
    if kind == 60 {
        return masked(in.at);
    }
    if kind == 27 {
        return lensed(in.at);
    }
    if kind == 28 {
        return tiled(in.at);
    }
    if kind == 29 {
        return kaleidoscope(in.at);
    }
    if kind == 18 {
        return letterboxed(textureSampleLevel(source, smooth_sampler, in.at, 0.0), in.at);
    }
    if kind == 12 || kind == 14 || kind == 16 {
        let s = textureSampleLevel(source, smooth_sampler, in.at, 0.0);
        if kind == 12 {
            return rounded(s, in.at);
        }
        if kind == 14 {
            return outlined(s, in.at);
        }
        // 16: the picture over the second one (its shadow).
        let under = textureSampleLevel(other, smooth_sampler, in.at, 0.0);
        return s + under * (1.0 - s.a);
    }
    if kind == 7 || kind == 8 {
        // Mixing premultiplied values as they are: no light needed.
        let s = textureSampleLevel(source, smooth_sampler, in.at, 0.0);
        return select(pixelate(s, in.at), within(s, in.at), kind == 7);
    }
    if kind == 4 || kind == 5 {
        let blurred = blur(in.at, kind == 4);
        // Blurring is done on the stored values: a blur in display values
        // would darken, so frames in display values only glow roughly.
        return blurred;
    }
    let p = sample_light(in.at);
    var rgb = p.rgb;
    switch kind {
        case 0: { rgb = vignette(p, in.at); }
        case 1: { rgb = grain(p, in.at); }
        case 2: { rgb = sharpen(p, in.at); }
        case 3: { rgb = bright(p); }
        case 6: { rgb = add(p, in.at); }
        case 10: { rgb = mix(p.rgb, graded(p.rgb), grade_where(p.rgb, in.at)); }
        case 17: { return keyed(p); }
        case 37: { return revealed(p); }
        case 19, 20, 21, 22: { rgb = looked(p, kind); }
        case 30, 31, 32: { rgb = printed(p, in.at, kind); }
        case 33, 34, 35, 36: { rgb = lit(p, in.at, kind); }
        case 48: { rgb = heat(p, in.at); }
        case 49: { rgb = gradient_map(p); }
        case 50: { rgb = popped(p); }
        case 53: { rgb = particles(p, in.at); }
        case 54: { rgb = dirty(p, in.at); }
        case 55: { rgb = rays(p, in.at); }
        case 56: { rgb = callout(p, in.at); }
        case 57: { rgb = progress(p, in.at); }
        case 58: { rgb = timer(p, in.at); }
        case 39: { rgb = mix(p.rgb, it.paint.rgb, clamp(it.kind_numbers.y, 0.0, 1.0)); }
        default: {}
    }
    return stored(rgb, p.a);
}
