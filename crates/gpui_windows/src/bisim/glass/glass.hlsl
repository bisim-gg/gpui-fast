// Bisim's glass material (gpui::bisim::glass), on Direct3D 11.
//
// Compiled at run time, appended to the renderer's own generated shader
// source (rounded_clip_shaders.hlsl), whose rounded clip coverage
// (fast_clip_coverage, t15 and b2) the composite reuses. Nothing here is
// bound in upstream's slots but those: glass uses b4, t5 and s1.
//
// A capture reads the backdrop into a texture through an sRGB view (so the
// hardware decodes it to linear light before it filters), shrinks it by
// halves with the dual Kawase downsample, and blurs the smallest level with a
// separable Gaussian, in half floats. The composite samples the result with a
// cubic B-spline (no bilinear creases where it is magnified), bends it near
// the edge, saturates it in Oklab, encodes it back to sRGB, lights the rim,
// dithers, and replaces what is under it by its coverage (dual source
// blending: dst * (1 - coverage) + material * coverage).

cbuffer GlassParams: register(b4) {
    // Passes: 1/texture width, 1/texture height, valid width, valid height
    // of the source, in texels. Composite: the same of the blurred result.
    float4 glass_source;
    // Blur: up to 16 taps, two per vector (offset, weight, offset, weight),
    // each sampled on both sides of the centre.
    float4 glass_taps[8];
    // Blur: direction x, y; the centre's weight; the number of vectors.
    float4 glass_blur;
    // Composite: the element's rectangle (x0, y0, x1, y1), in viewport pixels.
    float4 glass_rect;
    // Composite: its corner radii (top left, top right, bottom right, bottom left).
    float4 glass_radii;
    // Composite: what is drawn, the rectangle within its content mask.
    float4 glass_clip;
    // Composite: the captured region's origin (x, y), its shrink factor, 1 / it.
    float4 glass_region;
    // Composite: saturation, opacity, bending at the edge (pixels), band width (pixels).
    // Blur: saturation, lightness and the lightness ceiling, applied by the
    // second axis.
    float4 glass_material;
    // Composite: rim strength, rim width (pixels), light direction x, y.
    float4 glass_light;
    // Composite: the viewport's width, height, and its top left in the target.
    float4 glass_viewport;
    // Composite: 1 to magnify with a cubic B-spline, else bilinear; 1 to
    // bend red and blue apart. Software adapters (WARP) get neither.
    float4 glass_quality;
};

Texture2D<float4> glass_texture: register(t5);
SamplerState glass_sampler: register(s1);

// Reflects `p` (texels) back into the valid part of the source, as CSS
// blurs mirror at the edge (no streaks, no dark fringe), and keeps a
// bilinear footprint off the texels past it, which are stale in a pooled
// texture.
float2 glass_mirror(float2 p, float2 size) {
    p = abs(p);
    p = size - abs(size - p);
    return clamp(p, 0.5, size - 0.5);
}

float4 glass_fetch(float2 p) {
    float2 q = glass_mirror(p, glass_source.zw);
    return glass_texture.SampleLevel(glass_sampler, q * glass_source.xy, 0.0);
}

float4 glass_pass_vertex(uint vertex_id: SV_VertexID): SV_Position {
    float2 uv = float2((vertex_id << 1) & 2, vertex_id & 2);
    return float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
}

// Halves the source: four bilinear taps around the centre and the centre
// itself, weighted 1:1:1:1:4 (Marius Bjornge's dual filter).
float4 glass_downsample_fragment(float4 position: SV_Position): SV_Target {
    float2 c = position.xy * 2.0;
    float4 sum = glass_fetch(c) * 4.0;
    sum += glass_fetch(c + float2(-1.0, -1.0));
    sum += glass_fetch(c + float2(1.0, -1.0));
    sum += glass_fetch(c + float2(-1.0, 1.0));
    sum += glass_fetch(c + float2(1.0, 1.0));
    return sum * 0.125;
}

float3 glass_saturate(float3 color, float saturation, float lightness, float ceiling);

// One axis of a Gaussian, each tap a bilinear sample standing for two texels;
// the second axis also saturates, lightens or deepens, and keeps it under the
// ceiling (glass_material.xyz), in straight colour.
float4 glass_blur_fragment(float4 position: SV_Position): SV_Target {
    float2 direction = glass_blur.xy;
    float4 sum = glass_fetch(position.xy) * glass_blur.z;
    uint vectors = (uint)glass_blur.w;
    [loop] for (uint i = 0; i < vectors; ++i) {
        float4 tap = glass_taps[i];
        sum += (glass_fetch(position.xy + direction * tap.x)
            + glass_fetch(position.xy - direction * tap.x)) * tap.y;
        if (tap.w > 0.0) {
            sum += (glass_fetch(position.xy + direction * tap.z)
                + glass_fetch(position.xy - direction * tap.z)) * tap.w;
        }
    }
    bool changes = abs(glass_material.x - 1.0) > 0.001 || abs(glass_material.y - 1.0) > 0.001
        || glass_material.z < 0.999;
    if (changes && sum.a > 0.0) {
        sum.rgb = glass_saturate(sum.rgb / sum.a, glass_material.x, glass_material.y,
            glass_material.z) * sum.a;
    }
    return sum;
}

// The blurred backdrop at `p` (texels of the result), smooth where it is
// magnified: a cubic B-spline from four bilinear taps (Sigg and Hadwiger).
float4 glass_smooth(float2 p) {
    float2 t = p - 0.5;
    float2 f = frac(t);
    float2 base = floor(t) + 0.5;
    float2 f2 = f * f;
    float2 f3 = f2 * f;
    float2 w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    float2 w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    float2 w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    float2 w3 = f3 / 6.0;
    float2 g0 = w0 + w1;
    float2 g1 = w2 + w3;
    float2 h0 = base - 1.0 + w1 / g0;
    float2 h1 = base + 1.0 + w3 / g1;
    return g0.y * (g0.x * glass_fetch(float2(h0.x, h0.y)) + g1.x * glass_fetch(float2(h1.x, h0.y)))
        + g1.y * (g0.x * glass_fetch(float2(h0.x, h1.y)) + g1.x * glass_fetch(float2(h1.x, h1.y)));
}

// The blurred backdrop under viewport pixel `p`: a cubic B-spline where it
// is magnified four times or more, a bilinear tap where less.
float4 glass_backdrop(float2 p) {
    float2 texel = (p - glass_region.xy) * glass_region.w;
    if (glass_quality.x > 0.5) {
        return glass_smooth(texel);
    }
    return glass_fetch(texel);
}

float3 glass_linear_to_oklab(float3 c) {
    float l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    float m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    float s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    l = pow(max(l, 0.0), 1.0 / 3.0);
    m = pow(max(m, 0.0), 1.0 / 3.0);
    s = pow(max(s, 0.0), 1.0 / 3.0);
    return float3(
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s);
}

float3 glass_oklab_to_linear(float3 c) {
    float l = c.x + 0.3963377774 * c.y + 0.2158037573 * c.z;
    float m = c.x - 0.1055613458 * c.y - 0.0638541728 * c.z;
    float s = c.x - 0.0894841775 * c.y - 1.2914855480 * c.z;
    l = l * l * l;
    m = m * m * m;
    s = s * s * s;
    return float3(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s);
}

bool glass_in_gamut(float3 c) {
    return all(c >= -0.0005) && all(c <= 1.0005);
}

// Oklab lightness `l` kept at or below `ceiling`: left alone up to a knee
// at 0.6 of it, then brought towards the ceiling along an exponential that
// meets the straight part with the same slope, so no band shows.
float glass_ceiling(float l, float ceiling) {
    if (ceiling >= 0.999) {
        return l;
    }
    float knee = 0.6 * ceiling;
    if (l <= knee) {
        return l;
    }
    float room = max(ceiling - knee, 0.0001);
    return knee + room * (1.0 - exp(-(l - knee) / room));
}

// Scales `color`'s lightness by `lightness`, keeps it under `ceiling`, and
// scales its chroma by `saturation`, in Oklab, so hues hold and a deepened
// colour keeps its chroma; a colour the full scale would take out of sRGB is
// scaled as far as it stays in.
float3 glass_saturate(float3 color, float saturation, float lightness, float ceiling) {
    float3 lab = glass_linear_to_oklab(color);
    lab.x = glass_ceiling(lab.x * lightness, ceiling);
    float3 full = glass_oklab_to_linear(float3(lab.x, lab.yz * saturation));
    if (glass_in_gamut(full)) {
        return full;
    }
    float low = 0.0;
    float high = saturation;
    [loop] for (uint i = 0; i < 6; ++i) {
        float middle = 0.5 * (low + high);
        if (glass_in_gamut(glass_oklab_to_linear(float3(lab.x, lab.yz * middle)))) {
            low = middle;
        } else {
            high = middle;
        }
    }
    return saturate(glass_oklab_to_linear(float3(lab.x, lab.yz * low)));
}

float3 glass_linear_to_srgb(float3 c) {
    c = saturate(c);
    float3 low = c * 12.92;
    float3 high = 1.055 * pow(c, 1.0 / 2.4) - 0.055;
    return float3(
        c.r <= 0.0031308 ? low.r : high.r,
        c.g <= 0.0031308 ? low.g : high.g,
        c.b <= 0.0031308 ? low.b : high.b);
}

// The rounded rectangle's signed distance at `p` (negative inside), and the
// outward normal of its nearest edge.
float glass_shape(float2 p, out float2 normal) {
    float2 center = 0.5 * (glass_rect.xy + glass_rect.zw);
    float2 half_size = 0.5 * (glass_rect.zw - glass_rect.xy);
    float2 d = p - center;
    float radius = d.x < 0.0
        ? (d.y < 0.0 ? glass_radii.x : glass_radii.w)
        : (d.y < 0.0 ? glass_radii.y : glass_radii.z);
    radius = clamp(radius, 0.0, min(half_size.x, half_size.y));
    float2 q = abs(d) - half_size + radius;
    float2 side = float2(d.x < 0.0 ? -1.0 : 1.0, d.y < 0.0 ? -1.0 : 1.0);
    if (q.x > 0.0 && q.y > 0.0) {
        normal = normalize(q) * side;
    } else if (q.x > q.y) {
        normal = float2(side.x, 0.0);
    } else {
        normal = float2(0.0, side.y);
    }
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

struct GlassFragmentInput {
    float4 position: SV_Position;
};

struct GlassFragmentOutput {
    float4 color: SV_Target0;
    float4 coverage: SV_Target1;
};

GlassFragmentInput glass_composite_vertex(uint vertex_id: SV_VertexID) {
    float2 unit = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    float2 p = lerp(glass_clip.xy, glass_clip.zw, unit);
    GlassFragmentInput output;
    output.position = float4(p / glass_viewport.xy * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return output;
}

GlassFragmentOutput glass_composite_fragment(GlassFragmentInput input) {
    float2 p = input.position.xy - glass_viewport.zw;
    float2 normal;
    float distance = glass_shape(p, normal);
    float coverage = saturate(0.5 - distance)
        * fast_clip_coverage(input.position.xy)
        * glass_material.y;
    if (coverage <= 0.0) {
        discard;
    }

    // Bending: near the edge the backdrop is read from further out, along
    // the edge's normal, as a convex rim refracts it; strongest at the edge,
    // gone a band's width in. Red bends a little more than blue.
    float inside = max(-distance, 0.0);
    float band = max(glass_material.w, 0.0001);
    float into_band = saturate(inside / band);
    float falloff = (1.0 - into_band) * (1.0 - into_band);
    float bend = glass_material.z * falloff;
    float4 backdrop;
    if (bend > 0.25 && glass_quality.y > 0.5) {
        float4 green = glass_backdrop(p + normal * bend);
        float red = glass_fetch((p + normal * bend * 1.08 - glass_region.xy) * glass_region.w).r;
        float blue = glass_fetch((p + normal * bend * 0.92 - glass_region.xy) * glass_region.w).b;
        backdrop = float4(red, green.g, blue, green.a);
    } else {
        backdrop = glass_backdrop(p + normal * bend);
    }

    float alpha = backdrop.a;
    float3 color = alpha > 0.0 ? backdrop.rgb / alpha : float3(0.0, 0.0, 0.0);
    color = glass_linear_to_srgb(color);

    // The rim: a pixel of light along the edge, brightest where the edge
    // faces the light and a little where it faces away (light through the
    // glass), and a soft sheen just inside the lit edge.
    float2 light = glass_light.zw;
    float facing = dot(normal, light);
    float lit = pow(saturate(facing), 1.5) + 0.4 * pow(saturate(-facing), 2.0);
    float rim_width = max(glass_light.y, 0.0001);
    float rim_band = 1.0 - smoothstep(0.0, rim_width, inside);
    float rim = glass_light.x * rim_band * (0.22 + 0.78 * lit);
    float sheen = glass_light.x * 0.10 * falloff * saturate(facing);
    color = lerp(color, float3(1.0, 1.0, 1.0), saturate(rim + sheen));

    // Half a level of noise, so the smooth gradients of the blur do not band.
    float noise = frac(52.9829189 * frac(dot(input.position.xy, float2(0.06711056, 0.00583715))));
    color += (noise - 0.5) / 255.0;

    GlassFragmentOutput output;
    output.color = float4(color * alpha, alpha) * coverage;
    output.coverage = float4(0.0, 0.0, 0.0, coverage);
    return output;
}
