// Metal source for the 3D stage, compiled at runtime (no offline metal compiler without Xcode).
//
// Passes per frame (VizRenderer):
//   1. geometry  4× MSAA (memoryless) → HDR colour + depth (min-resolved). Room, truss, booth, fixture bodies lit
//      per pixel by every cone light (pools on floor, walls, ceiling; glossy floor highlights), emissive lenses and
//      LED segments, then additive lens-glow sprites (depth tested).
//   2. volume    half resolution: per pixel, analytic ray ∩ cone interval for each light, clipped by scene depth,
//      integrated with jittered samples through animated 3D haze noise with forward-scattering phase.
//   3. bloom     prefilter (HDR + volume) → 6-level down/up chain.
//   4. composite HDR + volume + bloom → exposure, ACES, sRGB, vignette, dither → drawable.
enum VizShaders {
    static let source = """
#include <metal_stdlib>
using namespace metal;

struct VVertex {
    packed_float3 pos;
    packed_float3 nrm;
    ushort obj;
    ushort mat;
    int emit;
};

struct VUniforms {
    float4x4 viewProj;
    float4x4 invViewProj;
    float4 eye;        // xyz, time (s)
    float4 params;     // x plan 0..1, y haze density, z light count, w exposure
    float4 viewport;   // full w, h, half w, h
    float4 params2;    // x bloom strength, y frame index, z sprite plan, w unused
    float4 ambient;    // rgb bounce light, w how dark the stage is (1 = nothing lit … 0)
    float4 camRight;   // xyz
    float4 camUp;      // xyz
};

struct VLight {
    float4 pos;    // xyz, cos(outer half-angle)
    float4 dir;    // xyz, haze weight
    float4 color;  // rgb (intensity applied), surface weight
    float4 extra;  // x beam density gain, y edge softness, z unused, w unused
};

struct VSprite {
    float4 pos;    // xyz, size (m)
    float4 color;  // rgb, kind (0 glow, 1 plan disc)
    float4 dir;    // xyz beam dir, w unused
};

// ---------------------------------------------------------------- geometry

struct GOut {
    float4 pos [[position]];
    float3 world;
    float3 nrm;
    uint mat [[flat]];
    int emit [[flat]];
};

vertex GOut geoVert(uint vid [[vertex_id]],
                    const device VVertex* verts [[buffer(0)]],
                    constant VUniforms& u [[buffer(1)]],
                    const device float4x4* objs [[buffer(2)]]) {
    VVertex v = verts[vid];
    float4x4 m = objs[v.obj];
    float4 w = m * float4(float3(v.pos), 1);
    GOut o;
    o.pos = u.viewProj * w;
    o.world = w.xyz;
    o.nrm = normalize((m * float4(float3(v.nrm), 0)).xyz);
    o.mat = v.mat;
    o.emit = v.emit;
    return o;
}

// albedo rgb, shininess, specular
constant float4 kAlbedo[9] = {
    float4(0.030, 0.032, 0.038, 0), // floor
    float4(0.080, 0.085, 0.100, 0), // wall
    float4(0.040, 0.042, 0.050, 0), // ceiling
    float4(0.520, 0.530, 0.560, 0), // truss
    float4(0.022, 0.022, 0.025, 0), // body
    float4(0.050, 0.050, 0.058, 0), // booth
    float4(0.015, 0.015, 0.020, 0), // lens (off)
    float4(0.018, 0.018, 0.020, 0), // speaker grill
    float4(0.030, 0.030, 0.030, 0)  // led frame
};
constant float2 kSpec[9] = {
    float2(90, 0.55), float2(6, 0.02), float2(4, 0.01), float2(40, 0.7), float2(30, 0.25),
    float2(24, 0.12), float2(160, 1.2), float2(4, 0.04), float2(20, 0.2)
};

// soft: where the edge fade starts (0.8 = crisp spot edge, 0 = wash fading from the centre)
inline float beamProfile(float cd, float cosOuter, float soft) {
    float f = (1.0 - cd) / max(1.0 - cosOuter, 1e-4);   // ~ (θ/θouter)²
    if (f >= 1.0) return 0.0;
    return exp(-1.1 * f) * (1.0 - smoothstep(soft, 1.0, f));
}

struct GBuf {
    half4 color [[color(0)]];
};

fragment GBuf geoFrag(GOut in [[stage_in]],
                      bool front [[front_facing]],
                      constant VUniforms& u [[buffer(1)]],
                      const device VLight* lights [[buffer(3)]],
                      const device float4* emissive [[buffer(4)]]) {
    uint mi = min(in.mat, 8u);
    float3 P = in.world;
    float3 N = normalize(in.nrm);
    float3 V = normalize(u.eye.xyz - P);
    float3 albedo = kAlbedo[mi].rgb;
    float2 sp = kSpec[mi];
    float plan = u.params.x;

    // procedural detail
    if (mi == 0) {          // floor: large dark tiles with faint seams, slight wetness variation
        float2 g = abs(fract(P.xz * 0.5) - 0.5);
        float seam = smoothstep(0.485, 0.5, max(g.x, g.y));
        albedo *= 1.0 - 0.35 * seam;
        sp.y *= 1.0 - 0.6 * seam;
    } else if (mi == 1) {   // walls: vertical acoustic slats
        float c = abs(N.z) > 0.5 ? P.x : P.z;
        float s = smoothstep(0.42, 0.5, abs(fract(c * 2.2) - 0.5));
        albedo *= 0.8 + 0.35 * (1.0 - s);
    } else if (mi == 7) {   // grill mesh
        float2 q = abs(N.z) > 0.5 ? P.xy : P.zy;
        float2 g = abs(fract(q * 40.0) - 0.5);
        albedo *= 0.6 + 0.6 * step(0.3, min(g.x, g.y));
    }

    float3 col = albedo * u.ambient.rgb;
    // [rig] Fixtures are black boxes in a dark room: a faint cool fill and rim so an unlit rig can be read. It goes as
    // the stage lights up, and never reaches the room itself.
    if (mi == 4 || mi == 6 || mi == 8) {
        float rim = 1.0 - saturate(dot(N, V));
        col += float3(0.024, 0.027, 0.036) * (0.75 + 0.45 * N.y + 0.9 * rim * rim * rim) * u.ambient.w;
    }
    int n = int(u.params.z);
    float ceil = mi == 2 ? 0.3 : 1.0;   // [rig] a matt black ceiling: no bright disc floating above the faded beam
    for (int i = 0; i < n; i++) {
        VLight l = lights[i];
        float sw = l.color.w * ceil;
        if (sw <= 0.0) continue;
        float3 L = l.pos.xyz - P;
        float d2 = dot(L, L);
        float d = sqrt(d2);
        L /= d;
        float cd = dot(-L, l.dir.xyz);
        float spot = beamProfile(cd, l.pos.w, l.extra.y);
        // a little spill so the fixture's own surroundings catch light
        spot += 0.004 * smoothstep(-0.2, 1.0, cd);
        float ndl = dot(N, L);
        if (ndl <= 0.0 || spot <= 0.0) continue;
        float atten = 1.0 / (0.35 + d2);
        float3 Hh = normalize(L + V);
        float spec = pow(max(dot(N, Hh), 0.0), sp.x) * sp.y * (sp.x + 8.0) / 25.0;
        col += l.color.rgb * sw * spot * atten * ndl * (albedo + spec);
    }

    if (in.emit >= 0) {
        float3 e = emissive[in.emit].rgb;
        // LED panels look brighter face-on
        float facing = saturate(dot(N, V));
        col += e * (0.35 + 0.65 * facing);
    }

    // plan view: 1 m grid on the floor
    if (mi == 0 && plan > 0.01) {
        float2 g = abs(fract(P.xz + 0.5) - 0.5) / fwidth(P.xz);
        float line = 1.0 - smoothstep(0.0, 1.2, min(g.x, g.y));
        col += float3(0.10, 0.25, 0.65) * line * 0.06 * plan;
    }
    GBuf o;
    o.color = half4(half3(min(col, 6e4)), 1);
    return o;
}

// ---------------------------------------------------------------- sprites (lens glow / plan discs)

struct SOut {
    float4 pos [[position]];
    float2 uv;
    float3 color;
    float kind [[flat]];
};

vertex SOut spriteVert(uint vid [[vertex_id]], uint iid [[instance_id]],
                       const device VSprite* sprites [[buffer(0)]],
                       constant VUniforms& u [[buffer(1)]]) {
    VSprite s = sprites[iid];
    float2 c = float2((vid & 1) ? 1.0 : -1.0, (vid & 2) ? 1.0 : -1.0);
    float3 toEye = normalize(u.eye.xyz - s.pos.xyz);
    float facing = dot(toEye, s.dir.xyz);
    float vis = s.color.w > 0.5 ? 1.0 : (0.12 + 0.88 * smoothstep(-0.3, 0.95, facing));
    float size = s.pos.w * (s.color.w > 0.5 ? 1.0 : (0.55 + 0.45 * vis));
    float3 w = s.pos.xyz + toEye * (s.color.w > 0.5 ? 3.0 : 0.22)
             + (u.camRight.xyz * c.x * size * (s.color.w > 0.5 ? 1.0 : 1.6)) + (u.camUp.xyz * c.y * size);
    SOut o;
    o.pos = u.viewProj * float4(w, 1);
    o.uv = c;
    o.color = s.color.rgb * vis;
    o.kind = s.color.w;
    return o;
}

fragment half4 spriteFrag(SOut in [[stage_in]]) {
    float2 uv = in.uv;
    if (in.kind > 0.5) {               // plan disc: filled with the fixture's colour, hairline ring
        float r = length(uv);
        if (r > 1.0) discard_fragment();
        float ring = smoothstep(0.80, 0.86, r) * (1.0 - smoothstep(0.94, 1.0, r));
        float fill = 1.0 - smoothstep(0.74, 0.80, r);
        float3 c = in.color * fill * 1.4 + float3(0.55, 0.75, 1.0) * ring * 0.35;
        return half4(half3(c), 1);
    }
    uv.x /= 1.6;
    float r2 = dot(uv, uv);
    float core = exp(-r2 * 40.0) * 2.2;
    float halo = exp(-sqrt(r2) * 6.0) * 0.35;
    float streak = exp(-abs(in.uv.y) * 38.0) * exp(-abs(in.uv.x) * 2.2) * 0.22;
    float a = (core + halo + streak) * (1.0 - smoothstep(0.85, 1.0, max(abs(in.uv.x), abs(in.uv.y))));
    return half4(half3(in.color * a), 1);
}

// ---------------------------------------------------------------- fullscreen helpers

struct FOut {
    float4 pos [[position]];
    float2 uv;
};

vertex FOut fullVert(uint vid [[vertex_id]]) {
    float2 p = float2((vid << 1) & 2, vid & 2);
    FOut o;
    o.pos = float4(p * 2.0 - 1.0, 0, 1);
    o.uv = float2(p.x, 1.0 - p.y);
    return o;
}

// ---------------------------------------------------------------- volume (beams in haze)

// Interval [t0, t1] of the ray o + t·v inside the forward cone (apex p, axis d, cos half-angle c), 0 ≤ axial ≤ range,
// 0 ≤ t ≤ tmax. Returns false when empty.
inline bool coneInterval(float3 o, float3 v, float3 p, float3 d, float c, float range, float tmax,
                         thread float& t0, thread float& t1) {
    float3 co = o - p;
    float vd = dot(v, d), cod = dot(co, d);
    // slab 0 ≤ cod + t·vd ≤ range
    float lo = 0.0, hi = tmax;
    if (abs(vd) < 1e-6) {
        if (cod < 0.0 || cod > range) return false;
    } else {
        float a0 = (0.0 - cod) / vd, a1 = (range - cod) / vd;
        lo = max(lo, min(a0, a1));
        hi = min(hi, max(a0, a1));
    }
    if (lo >= hi) return false;
    float c2 = c * c;
    float A = vd * vd - c2;
    float B = 2.0 * (vd * cod - c2 * dot(v, co));
    float C = cod * cod - c2 * dot(co, co);
    float disc = B * B - 4.0 * A * C;
    if (abs(A) < 1e-7) {
        // linear: B t + C ≥ 0
        if (abs(B) < 1e-9) { if (C < 0.0) return false; }
        else if (B > 0.0) lo = max(lo, -C / B);
        else hi = min(hi, -C / B);
    } else if (disc < 0.0) {
        if (A < 0.0) return false;      // never inside
        // A > 0: inside the double cone everywhere; slab keeps the forward nappe
    } else {
        float sq = sqrt(disc);
        float r0 = (-B - sq) / (2.0 * A), r1 = (-B + sq) / (2.0 * A);
        float ra = min(r0, r1), rb = max(r0, r1);
        if (A < 0.0) {
            lo = max(lo, ra); hi = min(hi, rb);
        } else {
            // outside [ra, rb]: two pieces, at most one on the forward nappe inside the slab
            float l1 = lo, h1 = min(hi, ra);
            float l2 = max(lo, rb), h2 = hi;
            bool ok1 = h1 > l1 && (cod + 0.5 * (l1 + h1) * vd) > 0.0;
            bool ok2 = h2 > l2 && (cod + 0.5 * (l2 + h2) * vd) > 0.0;
            if (ok1 && (!ok2 || (h1 - l1) >= (h2 - l2))) { lo = l1; hi = h1; }
            else if (ok2) { lo = l2; hi = h2; }
            else return false;
        }
    }
    if (lo >= hi) return false;
    t0 = lo; t1 = hi;
    return true;
}

inline float3 unproject(constant VUniforms& u, float2 uv, float z) {
    float4 p = u.invViewProj * float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0);
    return p.xyz / p.w;
}

fragment half4 volFrag(FOut in [[stage_in]],
                       constant VUniforms& u [[buffer(1)]],
                       const device VLight* lights [[buffer(3)]],
                       depth2d<float> depth [[texture(0)]],
                       texture3d<float> noise [[texture(1)]]) {
    constexpr sampler ps(coord::normalized, filter::nearest, address::clamp_to_edge);
    constexpr sampler ns(coord::normalized, filter::linear, address::repeat);
    float density = u.params.y * (1.0 - u.params.x);
    if (density <= 0.0) return half4(0);
    float2 uv = in.uv;
    float4 g = depth.gather(ps, uv);
    float z = min(min(g.x, g.y), min(g.z, g.w));
    float3 eye = u.eye.xyz;
    float3 farP = unproject(u, uv, 1.0);
    float3 v = normalize(farP - eye);
    float tmax = z >= 1.0 ? 200.0 : distance(unproject(u, uv, z), eye);
    float time = u.eye.w;
    // interleaved gradient noise jitter (changes each frame; the chain below hides it)
    float2 px = in.pos.xy + float2(u.params2.y * 5.588238, u.params2.y * 3.1);
    float jit = fract(52.9829189 * fract(dot(px, float2(0.06711056, 0.00583715))));
    float3 drift = float3(time * 0.021, time * 0.009, -time * 0.013);
    float3 acc = 0;
    int n = int(u.params.z);
    const int S = 9;
    for (int i = 0; i < n; i++) {
        VLight l = lights[i];
        float hw = l.dir.w;
        if (hw <= 0.0) continue;
        float t0, t1;
        if (!coneInterval(eye, v, l.pos.xyz, l.dir.xyz, l.pos.w, 9.0, tmax, t0, t1)) continue;
        float dt = (t1 - t0) / float(S);
        float sum = 0;
        for (int k = 0; k < S; k++) {
            float t = t0 + (float(k) + jit) * dt;
            float3 x = eye + v * t;
            float3 rel = x - l.pos.xyz;
            float r2 = dot(rel, rel);
            float r = sqrt(r2);
            float cd = dot(rel, l.dir.xyz) / r;
            float prof = beamProfile(cd, l.pos.w, l.extra.y);
            float h = noise.sample(ns, x * 0.16 + drift).r;
            float hh = smoothstep(0.2, 0.85, h);
            float haze = 0.6 + 1.2 * hh * hh;
            // [rig] Haze lies low and thins out under the ceiling, and swallows light on the way: a beam fades into the
            // dark instead of ending in a disc where it meets the ceiling (or its 9 m range).
            float up = saturate((x.y - 1.4) * (1.0 / 3.1));
            haze *= (1.0 - up * up * (3.0 - 2.0 * up)) * saturate((9.0 - r) * 0.4);
            float cth = dot(rel / r, -v);
            float phase = 0.5 + 0.5 * (0.84 / pow(1.16 - 0.8 * cth, 1.5));
            sum += prof * haze * phase / (0.18 + r2);
        }
        acc += l.color.rgb * hw * l.extra.x * sum * dt;
    }
    return half4(half3(min(acc * density, 6e4)), 1);
}

// ---------------------------------------------------------------- bloom

fragment half4 bloomPrefilter(FOut in [[stage_in]],
                              texture2d<half> hdr [[texture(0)]],
                              texture2d<half> vol [[texture(1)]]) {
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    float2 ts = 1.0 / float2(hdr.get_width(), hdr.get_height());
    float3 c = 0;
    c += float3(hdr.sample(ls, in.uv + ts * float2(-0.5, -0.5)).rgb);
    c += float3(hdr.sample(ls, in.uv + ts * float2(0.5, -0.5)).rgb);
    c += float3(hdr.sample(ls, in.uv + ts * float2(-0.5, 0.5)).rgb);
    c += float3(hdr.sample(ls, in.uv + ts * float2(0.5, 0.5)).rgb);
    c *= 0.25;
    c += float3(vol.sample(ls, in.uv).rgb);
    // tame single bright pixels (fireflies) without a hard threshold
    float l = max(c.r, max(c.g, c.b));
    c *= min(1.0, 40.0 / max(l, 1e-4));
    return half4(half3(c), 1);
}

fragment half4 bloomDown(FOut in [[stage_in]], texture2d<half> src [[texture(0)]]) {
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    float2 ts = 1.0 / float2(src.get_width(), src.get_height());
    float2 uv = in.uv;
    float3 a = float3(src.sample(ls, uv + ts * float2(-2, -2)).rgb);
    float3 b = float3(src.sample(ls, uv + ts * float2(0, -2)).rgb);
    float3 c = float3(src.sample(ls, uv + ts * float2(2, -2)).rgb);
    float3 d = float3(src.sample(ls, uv + ts * float2(-2, 0)).rgb);
    float3 e = float3(src.sample(ls, uv).rgb);
    float3 f = float3(src.sample(ls, uv + ts * float2(2, 0)).rgb);
    float3 g = float3(src.sample(ls, uv + ts * float2(-2, 2)).rgb);
    float3 h = float3(src.sample(ls, uv + ts * float2(0, 2)).rgb);
    float3 i = float3(src.sample(ls, uv + ts * float2(2, 2)).rgb);
    float3 j = float3(src.sample(ls, uv + ts * float2(-1, -1)).rgb);
    float3 k = float3(src.sample(ls, uv + ts * float2(1, -1)).rgb);
    float3 l = float3(src.sample(ls, uv + ts * float2(-1, 1)).rgb);
    float3 m = float3(src.sample(ls, uv + ts * float2(1, 1)).rgb);
    float3 o = e * 0.125 + (a + c + g + i) * 0.03125 + (b + d + f + h) * 0.0625 + (j + k + l + m) * 0.125;
    return half4(half3(o), 1);
}

fragment half4 bloomUp(FOut in [[stage_in]], texture2d<half> src [[texture(0)]], constant float& weight [[buffer(0)]]) {
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    float2 ts = 1.0 / float2(src.get_width(), src.get_height());
    float2 uv = in.uv;
    float3 o = 0;
    o += float3(src.sample(ls, uv + ts * float2(-1, -1)).rgb) * 1.0;
    o += float3(src.sample(ls, uv + ts * float2(0, -1)).rgb) * 2.0;
    o += float3(src.sample(ls, uv + ts * float2(1, -1)).rgb) * 1.0;
    o += float3(src.sample(ls, uv + ts * float2(-1, 0)).rgb) * 2.0;
    o += float3(src.sample(ls, uv).rgb) * 4.0;
    o += float3(src.sample(ls, uv + ts * float2(1, 0)).rgb) * 2.0;
    o += float3(src.sample(ls, uv + ts * float2(-1, 1)).rgb) * 1.0;
    o += float3(src.sample(ls, uv + ts * float2(0, 1)).rgb) * 2.0;
    o += float3(src.sample(ls, uv + ts * float2(1, 1)).rgb) * 1.0;
    return half4(half3(o / 16.0 * weight), 1);
}

// ---------------------------------------------------------------- composite

inline float3 aces(float3 x) {
    const float a = 2.51, b = 0.03, c = 2.43, d = 0.59, e = 0.14;
    return saturate((x * (a * x + b)) / (x * (c * x + d) + e));
}

// [redfix] Never less saturated than the light: per-channel ACES lets a clipping red stop while its small blue /
// green keep climbing (a bright red or crimson rig turned pink / magenta); tone-mapping the brightest channel and
// scaling the colour keeps the hue but lifts dim channels out of the toe (a red-lit truss read grey). Each channel
// takes the lower of the two: the brightest channel is the same in both, the others never catch up with it.
inline float3 tonemap(float3 x) {
    float m = max(max(x.r, x.g), x.b);
    if (m <= 1e-6) return float3(0.0);
    return min(aces(x), x * (aces(float3(m)).x / m));
}

inline float3 toSRGB(float3 c) {
    return select(1.055 * pow(c, 1.0 / 2.4) - 0.055, c * 12.92, c <= 0.0031308);
}

fragment half4 compositeFrag(FOut in [[stage_in]],
                             constant VUniforms& u [[buffer(1)]],
                             texture2d<half> hdr [[texture(0)]],
                             texture2d<half> vol [[texture(1)]],
                             texture2d<half> bloom [[texture(2)]]) {
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    constexpr sampler ps(coord::normalized, filter::nearest, address::clamp_to_edge);
    float2 uv = in.uv;
    float3 c = float3(hdr.sample(ps, uv).rgb);
    float2 vt = 1.0 / float2(vol.get_width(), vol.get_height());
    float3 vb = float3(vol.sample(ls, uv + vt * float2(-0.6, -0.6)).rgb) + float3(vol.sample(ls, uv + vt * float2(0.6, -0.6)).rgb)
              + float3(vol.sample(ls, uv + vt * float2(-0.6, 0.6)).rgb) + float3(vol.sample(ls, uv + vt * float2(0.6, 0.6)).rgb);
    c += vb * 0.25;
    c += float3(bloom.sample(ls, uv).rgb) * u.params2.x;
    c *= u.params.w;
    // subtle vignette
    float2 q = uv - 0.5;
    c *= 1.0 - 0.32 * dot(q, q) * 2.0;
    float3 m = tonemap(max(c, 0.0));
    m = toSRGB(m);
    // dither (kills banding in dark haze gradients)
    float n = fract(52.9829189 * fract(dot(in.pos.xy, float2(0.06711056, 0.00583715))));
    m += (n - 0.5) / 255.0;
    return half4(half3(m), 1);
}
"""
}
