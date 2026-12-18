/// Metal source for the film renderer, appended to the visualizer's (`VizShaders.source`) so both share one set of
/// helpers (`VVertex`, `VLight`, `beamProfile`, `coneInterval`, `fullVert`, `bloomDown`, `bloomUp`, `aces`, `toSRGB`).
/// Nothing in the visualizer's source is changed.
///
/// Per sub-frame (SVRRenderer):
///   reflection  the scene from the camera mirrored in the floor, half resolution (+ its haze), mip chain
///   geometry    4× MSAA → HDR + depth; the floor reads the reflection
///   volume      half resolution beams in haze → colour, mean beam distance, ray length (for the upsample)
///   combine     HDR + depth-aware upsampled volume + aerial haze → scene colour with circle of confusion in alpha
///   depth of field  gather with the aperture's shape → added into the accumulation buffer
///   flares      lens artefacts of fixtures shining into the lens → added into the accumulation buffer
/// Per output frame: bloom chain → composite (whip blur, flash, exposure, tonemap, vignette, grain, encode).
enum SVRShaders {
    static var source: String { VizShaders.source + film }

    static let film = """

// ================================================================ film renderer

struct FUniforms {
    float4x4 viewProj;
    float4x4 invViewProj;
    float4 eye;        // xyz (this pass's eye: mirrored in the reflection pass), w time (s)
    float4 realEye;    // xyz the camera, w 1 in the reflection pass
    float4 params;     // x haze density, y light count, z sub-frame seed, w crowd density
    float4 viewport;   // w, h, 1/w, 1/h of the full frame
    float4 lens;       // x focus distance, y coc scale (px), z max coc (px), w blades
    float4 lens2;      // x kernel rotation, y sub-sample offset 0..1, z dof on, w wet floor 0..1
    float4 ambient;    // rgb bounce light, w aerial haze
    float4 camRight;   // xyz, w beat
    float4 camUp;      // xyz, w energy
    float4 camFwd;     // xyz, w flare gain
};

struct FGOut {
    float4 pos [[position]];
    float3 world;
    float3 nrm;
    float3 tint;
    uint mat [[flat]];
    int emit [[flat]];
};

constant float kRoomTop = 4.8;

inline float fIGN(float2 px) { return fract(52.9829189 * fract(dot(px, float2(0.06711056, 0.00583715)))); }
inline float fLuma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }
inline float fHash(float3 p) {
    p = fract(p * float3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.x + p.y) * p.z);
}

// A stage beam: a hot core that falls away to a soft edge (soft = where the edge fade starts, as in the visualizer).
inline float fBeam(float cd, float cosOuter, float soft) {
    float f = (1.0 - cd) / max(1.0 - cosOuter, 1e-4);
    if (f >= 1.0) return 0.0;
    return (0.35 * exp(-1.2 * f) + 1.0 * exp(-7.0 * f)) * (1.0 - smoothstep(soft, 1.0, f));
}

vertex FGOut filmGeoVert(uint vid [[vertex_id]],
                         const device VVertex* verts [[buffer(0)]],
                         constant FUniforms& u [[buffer(1)]],
                         const device float4x4* objs [[buffer(2)]]) {
    VVertex v = verts[vid];
    float4x4 m = objs[v.obj];
    float4 w = m * float4(float3(v.pos), 1);
    FGOut o;
    o.pos = u.viewProj * w;
    o.world = w.xyz;
    o.nrm = normalize((m * float4(float3(v.nrm), 0)).xyz);
    o.tint = float3(1);
    o.mat = v.mat;
    o.emit = v.emit;
    return o;
}

// ---------------------------------------------------------------- crowd

struct CVertex {
    packed_float3 pos;
    packed_float3 nrm;
    float part;      // 0 body, 1 left arm, 2 right arm, 3 head
    float pad;
};

struct CInstance {
    float4 posYaw;   // xyz feet, w yaw
    float4 p;        // x height scale, y phase 0..1, z arms-up threshold, w shade
};

inline float3 fRotX(float3 v, float a) { float c = cos(a), s = sin(a); return float3(v.x, c * v.y - s * v.z, s * v.y + c * v.z); }
inline float3 fRotY(float3 v, float a) { float c = cos(a), s = sin(a); return float3(c * v.x + s * v.z, v.y, -s * v.x + c * v.z); }

vertex FGOut filmCrowdVert(uint vid [[vertex_id]], uint iid [[instance_id]],
                           const device CVertex* verts [[buffer(0)]],
                           constant FUniforms& u [[buffer(1)]],
                           const device CInstance* inst [[buffer(2)]]) {
    CVertex v = verts[vid];
    CInstance I = inst[iid];
    float beat = u.camRight.w, e = saturate(u.camUp.w);
    float ph = I.p.y;
    float b = beat - ph * 0.07;
    float3 p = float3(v.pos), n = float3(v.nrm);
    int part = int(v.part + 0.5);
    if (part == 1 || part == 2) {
        float side = part == 1 ? -1.0 : 1.0;
        float thr = I.p.z + (part == 2 ? 0.17 * fract(ph * 7.31) : 0.0);
        float up = smoothstep(thr - 0.06, thr + 0.06, e * 0.85);
        float a = mix(0.08 + 0.12 * fract(ph * 3.7), 1.7 + 1.2 * fract(ph * 5.3), up) + up * 0.24 * sin(6.2831853 * b + ph * 4.0);
        float3 pivot = float3(side * 0.215, 1.43, 0);
        p = pivot + fRotX(p - pivot, a);
        n = fRotX(n, a);
        p.x += side * up * (0.02 + 0.3 * fract(ph * 9.1)) * (p.y - 1.43);
    }
    // weight shifts side to side every two beats, the upper body dips on the beat
    float sway = sin(3.14159265 * b + ph * 6.2831853) * (0.012 + 0.03 * e);
    p.x += sway * p.y;
    float dip = 0.5 + 0.5 * cos(6.2831853 * b);
    p.y -= (0.012 + 0.055 * e) * (0.5 + ph) * dip * dip * smoothstep(0.0, 0.9, p.y);
    if (part == 3) p.z -= 0.02 * dip * e;
    p *= I.p.x;
    p = fRotY(p, I.posYaw.w);
    n = fRotY(n, I.posYaw.w);
    float3 base = I.posYaw.xyz;
    // people make room for the camera
    float2 d = base.xz - u.realEye.xz;
    float dl = length(d);
    base.xz += d / max(dl, 1e-3) * max(0.0, 0.8 - dl) * step(u.realEye.y, 2.4);
    float3 w = base + p;
    FGOut o;
    o.pos = u.viewProj * float4(w, 1);
    o.world = w;
    o.nrm = normalize(n);
    float sh = I.p.w;
    o.tint = part == 3 ? float3(0.011, 0.009, 0.008) * (0.7 + 0.6 * sh)
                       : mix(float3(0.005, 0.005, 0.007), float3(0.018, 0.016, 0.022), sh * sh);
    o.mat = 9;
    o.emit = -1;
    return o;
}

// ---------------------------------------------------------------- surfaces

constant float4 kFAlbedo[10] = {
    float4(0.026, 0.027, 0.031, 0), // floor
    float4(0.060, 0.064, 0.076, 0), // wall
    float4(0.030, 0.032, 0.038, 0), // ceiling
    float4(0.420, 0.430, 0.460, 0), // truss
    float4(0.020, 0.020, 0.023, 0), // body
    float4(0.040, 0.040, 0.047, 0), // booth
    float4(0.015, 0.015, 0.020, 0), // lens (off)
    float4(0.016, 0.016, 0.018, 0), // speaker grill
    float4(0.030, 0.030, 0.030, 0), // led frame
    float4(0.030, 0.030, 0.035, 0)  // crowd (tinted)
};
constant float2 kFSpec[10] = {
    float2(120, 0.35), float2(6, 0.02), float2(4, 0.01), float2(48, 0.8), float2(30, 0.25),
    float2(24, 0.12), float2(160, 1.2), float2(4, 0.04), float2(20, 0.2), float2(10, 0.05)
};

struct FGBuf {
    half4 color [[color(0)]];
};

fragment FGBuf filmGeoFrag(FGOut in [[stage_in]],
                           constant FUniforms& u [[buffer(1)]],
                           const device VLight* lights [[buffer(3)]],
                           const device float4* emissive [[buffer(4)]],
                           texture2d<half> refl [[texture(0)]],
                           texture3d<float> noise [[texture(1)]]) {
    constexpr sampler ts(coord::normalized, filter::linear, mip_filter::linear, address::clamp_to_edge);
    constexpr sampler ns(coord::normalized, filter::linear, address::repeat);
    uint mi = min(in.mat, 9u);
    bool reflPass = u.realEye.w > 0.5;
    float3 P = in.world;
    if (reflPass && (mi == 0 || P.y < 0.0)) discard_fragment();
    float3 N = normalize(in.nrm);
    float3 V = normalize(u.eye.xyz - P);
    float3 albedo = kFAlbedo[mi].rgb;
    float2 sp = kFSpec[mi];
    float wet = 0, crowdShade = 1;

    if (mi == 0) {
        // polished dance floor: large tiles, faint seams, wet patches that come and go with a slow noise
        float2 g = abs(fract(P.xz * 0.5) - 0.5);
        float seam = smoothstep(0.488, 0.5, max(g.x, g.y));
        albedo *= 1.0 - 0.3 * seam;
        float pn = noise.sample(ns, float3(P.xz * 0.045, 0.37)).r * 0.65 + noise.sample(ns, float3(P.xz * 0.16, 0.71)).r * 0.35;
        float amt = u.lens2.w;
        wet = smoothstep(0.62 - 0.5 * amt, 0.80 - 0.5 * amt, pn) * step(0.001, amt);
        wet *= 1.0 - 0.7 * seam;
        // people standing on it: the floor between them is in their shade
        float cz = smoothstep(3.0, 4.0, P.z) * (1.0 - smoothstep(14.4, 15.2, P.z));
        float cx = 1.0 - smoothstep(6.9, 7.6, abs(P.x));
        crowdShade = 1.0 - 0.55 * cz * cx * saturate(u.params.w);
        sp.y *= (0.5 + 1.2 * wet) * (1.0 - 0.6 * seam);
    } else if (mi == 1) {   // walls: vertical acoustic slats
        float c = abs(N.z) > 0.5 ? P.x : P.z;
        float s = smoothstep(0.42, 0.5, abs(fract(c * 2.2) - 0.5));
        albedo *= 0.78 + 0.35 * (1.0 - s);
    } else if (mi == 7) {   // grill mesh
        float2 q = abs(N.z) > 0.5 ? P.xy : P.zy;
        float2 g = abs(fract(q * 40.0) - 0.5);
        albedo *= 0.6 + 0.6 * step(0.3, min(g.x, g.y));
    } else if (mi == 9) {
        albedo = in.tint;
    }

    float3 col = albedo * u.ambient.rgb;
    if (mi == 9) {
        // people read as silhouettes; the lit haze around them catches their edges
        float edge = pow(1.0 - saturate(dot(N, V)), 2.5);
        col += u.ambient.rgb * (0.004 + 0.03 * edge);
    }
    int n = int(u.params.y);
    float wrap = mi == 9 ? 0.35 : 0.0;
    for (int i = 0; i < n; i++) {
        VLight l = lights[i];
        float sw = l.color.w;
        if (sw <= 0.0) continue;
        float3 L = l.pos.xyz - P;
        float d2 = dot(L, L);
        float d = sqrt(d2);
        L /= d;
        float cd = dot(-L, l.dir.xyz);
        float spot = fBeam(cd, l.pos.w, l.extra.y);
        spot += 0.004 * smoothstep(-0.2, 1.0, cd);
        float ndl = (dot(N, L) + wrap) / (1.0 + wrap);
        if (ndl <= 0.0 || spot <= 0.0) continue;
        float atten = 1.0 / (0.35 + d2);
        float3 Hh = normalize(L + V);
        float spec = pow(max(dot(N, Hh), 0.0), sp.x) * sp.y * (sp.x + 8.0) / 25.0;
        // rim on people: light from behind catches their edges
        float rim = mi == 9 ? pow(1.0 - saturate(dot(N, V)), 3.0) * saturate(dot(-L, V) + 0.3) * 0.5 : 0.0;
        col += l.color.rgb * sw * spot * atten * (ndl * (albedo + spec) + rim * 0.12);
    }
    col *= crowdShade;

    if (mi == 0 && !reflPass) {
        // planar reflection, blurred by roughness: wet patches are mirrors, dry floor a soft sheen
        float2 suv = in.pos.xy * u.viewport.zw;
        float dist = distance(u.eye.xyz, P);
        float3 nn = noise.sample(ns, float3(P.xz * 0.9, 0.13)).rrr;
        float2 rip = (float2(noise.sample(ns, float3(P.xz * 0.7, 0.5)).r, nn.x) - 0.5) * 0.006 / max(dist * 0.25, 0.6);
        float nv = saturate(dot(N, V));
        float fres = 0.05 + 0.95 * pow(1.0 - nv, 4.0);
        float lod = mix(3.6, 0.6, wet) + 0.6 * saturate(dist / 14.0);
        float3 r = float3(refl.sample(ts, suv + rip * (0.3 + 0.7 * wet), level(lod)).rgb);
        float gloss = mix(0.22, 0.95, wet);
        col += r * fres * gloss * (0.55 + 0.45 * crowdShade);
    }

    if (in.emit >= 0) {
        float3 e = emissive[in.emit].rgb;
        float facing = saturate(dot(N, V));
        col += e * (0.35 + 0.65 * facing);
    }
    FGBuf o;
    o.color = half4(half3(min(col, 6e4)), 1);
    return o;
}

// ---------------------------------------------------------------- volume

inline float3 fUnproject(constant FUniforms& u, float2 uv, float z) {
    float4 p = u.invViewProj * float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0);
    return p.xyz / p.w;
}

struct FVolOut {
    half4 color [[color(0)]];   // rgb in-scatter, a mean distance of the light along the ray
    float tmax [[color(1)]];    // ray length used (depth-aware upsample)
};

fragment FVolOut filmVolFrag(FOut in [[stage_in]],
                             constant FUniforms& u [[buffer(1)]],
                             const device VLight* lights [[buffer(3)]],
                             depth2d<float> depth [[texture(0)]],
                             texture3d<float> noise [[texture(1)]]) {
    constexpr sampler ps(coord::normalized, filter::nearest, address::clamp_to_edge);
    constexpr sampler ns(coord::normalized, filter::linear, address::repeat);
    FVolOut o;
    float2 uv = in.uv;
    float4 g = depth.gather(ps, uv);
    float z = min(min(g.x, g.y), min(g.z, g.w));
    float3 eye = u.eye.xyz;
    float3 farP = fUnproject(u, uv, 1.0);
    float3 v = normalize(farP - eye);
    float tmax = z >= 1.0 ? 200.0 : distance(fUnproject(u, uv, z), eye);
    o.tmax = tmax;
    o.color = half4(0, 0, 0, half(min(tmax, 200.0)));
    float density = u.params.x;
    if (density <= 0.0) return o;
    // keep to the room's air: between the floor and the ceiling
    float tlo = 0.0, thi = tmax;
    if (abs(v.y) > 1e-5) {
        float a0 = (0.0 - eye.y) / v.y, a1 = (kRoomTop - eye.y) / v.y;
        tlo = max(tlo, min(a0, a1));
        thi = min(thi, max(a0, a1));
    } else if (eye.y < 0.0 || eye.y > kRoomTop) return o;
    if (tlo >= thi) return o;

    float time = u.eye.w;
    float jit = fIGN(in.pos.xy + float2(u.params.z * 5.588238, u.params.z * 3.1));
    float3 drift = float3(time * 0.019, time * 0.008, -time * 0.012);
    float3 drift2 = float3(-time * 0.031, time * 0.022, time * 0.017);
    float3 acc = 0;
    float wsum = 0, tsum = 0;
    int n = int(u.params.y);
    const int S = 12;
    for (int i = 0; i < n; i++) {
        VLight l = lights[i];
        float hw = l.dir.w;
        if (hw <= 0.01) continue;
        float t0, t1;
        if (!coneInterval(eye, v, l.pos.xyz, l.dir.xyz, l.pos.w, 16.0, thi, t0, t1)) continue;
        t0 = max(t0, tlo);
        if (t0 >= t1) continue;
        float dt = (t1 - t0) / float(S);
        float sum = 0, tw = 0;
        for (int k = 0; k < S; k++) {
            float t = t0 + (float(k) + jit) * dt;
            float3 x = eye + v * t;
            float3 rel = x - l.pos.xyz;
            float r2 = dot(rel, rel);
            float r = sqrt(r2);
            float cd = dot(rel, l.dir.xyz) / r;
            float prof = fBeam(cd, l.pos.w, l.extra.y);
            // haze: slow billows warped by a larger slow field, finer wisps on top
            float3 q = x * 0.13 + drift;
            float warp = noise.sample(ns, x * 0.05 + drift2 * 0.4).r;
            float h = noise.sample(ns, q + (warp - 0.5) * 0.5).r;
            float h2 = noise.sample(ns, x * 0.37 + drift2 + (warp - 0.5) * 0.3).r;
            float h3 = noise.sample(ns, x * 0.93 - drift * 2.3).r;
            float hh = smoothstep(0.25, 0.80, h * 0.56 + h2 * 0.30 + h3 * 0.14);
            float haze = 0.22 + 2.3 * hh * hh;
            haze *= 0.75 + 0.35 * smoothstep(0.0, 3.5, x.y);
            float cth = dot(rel / r, -v);
            // forward-scattering lobe (Henyey-Greenstein, g = 0.55) on an isotropic base
            float phase = 0.45 + 0.55 * (0.6975 / pow(1.3025 - 1.1 * cth, 1.5));
            float s = prof * haze * phase / (0.18 + r2);
            sum += s;
            tw += s * t;
        }
        float lw = hw * l.extra.x * sum * dt;
        acc += l.color.rgb * lw;
        float lum = fLuma(l.color.rgb) * lw;
        wsum += lum;
        tsum += lum * (sum > 0 ? tw / sum : t0);
    }
    float mean = wsum > 1e-6 ? tsum / wsum : min(tmax, 200.0);
    o.color = half4(half3(min(acc * density * 2.4, 6e4)), half(mean));
    return o;
}

// ---------------------------------------------------------------- combine (+ circle of confusion)

fragment half4 filmCombine(FOut in [[stage_in]],
                           constant FUniforms& u [[buffer(1)]],
                           texture2d<half> hdr [[texture(0)]],
                           depth2d<float> depth [[texture(1)]],
                           texture2d<half> vol [[texture(2)]],
                           texture2d<float> volT [[texture(3)]]) {
    constexpr sampler ps(coord::normalized, filter::nearest, address::clamp_to_edge);
    float2 uv = in.uv;
    float z = depth.sample(ps, uv);
    float3 eye = u.eye.xyz;
    float3 farP = fUnproject(u, uv, 1.0);
    float3 v = normalize(farP - eye);
    float tFull = z >= 1.0 ? 200.0 : distance(fUnproject(u, uv, z), eye);
    // depth-aware 2×2 upsample of the half-resolution volume
    float2 vs = float2(vol.get_width(), vol.get_height());
    float2 st = uv * vs - 0.5;
    float2 f = fract(st);
    float2 base = (floor(st) + 0.5) / vs;
    float3 vsum = 0; float msum = 0, wsum = 0;
    for (int k = 0; k < 4; k++) {
        float2 o = float2(k & 1, k >> 1);
        float2 tuv = base + o / vs;
        float bw = (o.x > 0.5 ? f.x : 1.0 - f.x) * (o.y > 0.5 ? f.y : 1.0 - f.y);
        float tm = volT.sample(ps, tuv).r;
        float w = (bw + 0.02) / (0.02 + abs(tm - tFull) / max(tFull, 0.1));
        half4 c = vol.sample(ps, tuv);
        vsum += float3(c.rgb) * w; msum += float(c.a) * w; wsum += w;
    }
    float3 vc = vsum / wsum;
    float mean = msum / wsum;
    float3 c = float3(hdr.sample(ps, uv).rgb);
    // aerial haze: distance fades into the room's bounce colour
    float T = z >= 1.0 ? 1.0 : exp(-u.ambient.w * min(tFull, 60.0));
    c = c * T + u.ambient.rgb * 0.5 * (1.0 - T);
    float lv = fLuma(vc), lc = fLuma(c);
    float tEff = mix(tFull, min(mean, tFull), lv / (lv + lc + 1e-4));
    float zv = tEff * max(dot(v, u.camFwd.xyz), 0.05);
    float coc = u.lens2.z > 0.5 ? clamp(u.lens.y * (zv - u.lens.x) / max(zv, 0.05), -u.lens.z, u.lens.z) : 0.0;
    return half4(half3(min(c + vc, 6e4)), half(coc));
}

// max |coc| per 16×16 tile, then spread over the kernel's reach
fragment float filmCocTile(FOut in [[stage_in]], texture2d<half> scene [[texture(0)]]) {
    uint2 o = uint2(in.pos.xy) * 16;
    uint w = scene.get_width(), h = scene.get_height();
    float m = 0;
    for (uint y = 0; y < 16; y += 2) {
        for (uint x = 0; x < 16; x += 2) {
            uint2 p = min(o + uint2(x, y), uint2(w - 1, h - 1));
            m = max(m, abs(float(scene.read(p).a)));
        }
    }
    return m;
}

fragment float filmCocSpread(FOut in [[stage_in]], texture2d<float> tiles [[texture(0)]]) {
    int2 p = int2(in.pos.xy);
    int w = tiles.get_width(), h = tiles.get_height();
    float m = 0;
    for (int y = -3; y <= 3; y++) {
        for (int x = -3; x <= 3; x++) {
            int2 q = clamp(p + int2(x, y), int2(0), int2(w - 1, h - 1));
            float c = tiles.read(uint2(q)).r;
            // a tile only matters here if its blur can reach this far
            if (c > (max(abs(x), abs(y)) - 1) * 16.0) m = max(m, c);
        }
    }
    return m;
}

// Depth of field: gather over the aperture's shape. The spiral turns with every sub-frame, so the accumulated
// frame has (taps × sub-frames) samples per pixel without per-pixel noise.
fragment half4 filmDof(FOut in [[stage_in]],
                       constant FUniforms& u [[buffer(1)]],
                       texture2d<half> scene [[texture(0)]],
                       texture2d<float> tiles [[texture(1)]],
                       constant float& weight [[buffer(0)]]) {
    constexpr sampler ps(coord::normalized, filter::nearest, address::clamp_to_edge);
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    float2 uv = in.uv;
    half4 c0 = scene.sample(ps, uv);
    float R = tiles.sample(ps, uv).r;
    if (u.lens2.z < 0.5 || R < 0.75) return half4(half3(float3(c0.rgb) * weight), 1);
    float coc0 = float(c0.a), a0 = abs(coc0);
    const int TAPS = 56;
    float3 acc = float3(c0.rgb);
    float tot = 1.0;
    float blades = u.lens.w;
    float seg = blades >= 3.0 ? 6.2831853 / blades : 0.0;
    for (int i = 0; i < TAPS; i++) {
        float fi = (float(i) + u.lens2.y) / float(TAPS);
        float r = sqrt(fi);
        float th = float(i) * 2.39996323 + u.lens2.x;
        float shape = 1.0;
        if (seg > 0.0) {
            float a = fmod(th + 100.0 * seg, seg) - 0.5 * seg;
            shape = cos(0.5 * seg) / cos(a);
        }
        float rpx = r * R * shape;
        float2 off = float2(cos(th), sin(th)) * rpx * u.viewport.zw;
        half4 s = scene.sample(ls, uv + off);
        float sc = abs(float(s.a));
        if (float(s.a) > coc0) sc = min(sc, a0 * 2.0);   // what lies behind can't smear over sharper things in front
        float m = smoothstep(rpx - 1.0, rpx + 1.0, sc);
        acc += mix(acc / tot, float3(s.rgb), m);
        tot += 1.0;
    }
    return half4(half3(acc / tot * weight), 1);
}

// ---------------------------------------------------------------- lens flares

struct FSprite {
    float4 pos;    // xyz, cos(beam half-angle)
    float4 color;  // rgb, unused
    float4 dir;    // xyz beam direction, w unused
};

struct FlOut {
    float4 pos [[position]];
    float2 uv;
    float3 color;
    float kind [[flat]];
    float aux [[flat]];
};

vertex FlOut filmFlareVert(uint vid [[vertex_id]], uint iid [[instance_id]],
                           const device FSprite* sprites [[buffer(0)]],
                           constant FUniforms& u [[buffer(1)]],
                           depth2d<float> depth [[texture(0)]]) {
    constexpr sampler ps(coord::normalized, filter::nearest, address::clamp_to_edge);
    const uint E = 6;
    uint li = iid / E, e = iid % E;
    FSprite s = sprites[li];
    FlOut o;
    o.pos = float4(2, 2, 2, 1); o.uv = 0; o.color = 0; o.kind = 0; o.aux = 0;
    float4 cp = u.viewProj * float4(s.pos.xyz, 1);
    if (cp.w <= 0.1) return o;
    float3 ndc = cp.xyz / cp.w;
    float2 suv = float2(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    float vis = 0;
    for (int k = 0; k < 5; k++) {
        float2 d = k == 0 ? float2(0) : float2((k & 1) ? 1.5 : -1.5, (k & 2) ? 1.5 : -1.5);
        float2 q = suv + d * u.viewport.zw;
        float inb = step(0.0, q.x) * step(q.x, 1.0) * step(0.0, q.y) * step(q.y, 1.0);
        vis += inb * step(ndc.z - 0.0006, depth.sample(ps, q, level(0)));
    }
    vis /= 5.0;
    if (vis <= 0.0) return o;
    float3 toEye = u.eye.xyz - s.pos.xyz;
    float dist = length(toEye);
    toEye /= dist;
    float cd = dot(toEye, s.dir.xyz);
    // looking down the barrel is bright; from the side only the lens' face glints
    float into = fBeam(cd, s.pos.w, 0.2) + 0.10 * pow(saturate(cd), 3.0) + 0.01 * smoothstep(-0.2, 1.0, cd);
    float3 col = s.color.rgb * vis * into * u.camFwd.w / (1.0 + dist * dist * 0.012);
    float lum = max(col.r, max(col.g, col.b));
    if (lum < 0.004) return o;
    float aspect = u.viewport.x / u.viewport.y;
    float2 c = float2((vid & 1) ? 1.0 : -1.0, (vid & 2) ? 1.0 : -1.0);
    float2 center = ndc.xy;
    float2 hs;
    float grow = 0.55 + 0.45 * saturate(pow(lum, 0.3));
    if (e == 0) { hs = float2(0.16) * grow; o.kind = 0; col *= 0.55; }
    else if (e == 1) { hs = float2(0.42) * grow; o.kind = 1; col *= 0.30; }
    else if (e == 2) { hs = float2(1.1 * aspect, 0.035) * grow; o.kind = 2; col *= float3(0.35, 0.55, 1.0) * 0.22; }
    else {
        float gs[3] = { -0.42, 0.36, -1.25 };
        float sz[3] = { 0.07, 0.035, 0.16 };
        float3 tn[3] = { float3(0.5, 1.0, 0.7), float3(1.0, 0.6, 0.4), float3(0.5, 0.6, 1.0) };
        center = ndc.xy * gs[e - 3];
        hs = float2(sz[e - 3]);
        o.kind = 3; o.aux = float(e);
        // ghosts fade when the source leaves the centre of the lens
        col *= tn[e - 3] * 0.018 * smoothstep(1.3, 0.2, length(ndc.xy));
    }
    o.pos = float4(center + c * float2(hs.x / aspect, hs.y), 0, 1);
    o.uv = c;
    o.color = col;
    return o;
}

fragment half4 filmFlareFrag(FlOut in [[stage_in]], constant FUniforms& u [[buffer(1)]], constant float& weight [[buffer(0)]]) {
    float2 uv = in.uv;
    float r = length(uv);
    float a = 0;
    float blades = max(u.lens.w, 4.0);
    if (in.kind < 0.5) {
        a = exp(-r * r * 26.0) * 1.6 + exp(-r * 5.5) * 0.22;
        a *= 1.0 - smoothstep(0.8, 1.0, r);
    } else if (in.kind < 1.5) {
        // diffraction spikes: two per blade pair, sharper for odd counts
        float th = atan2(uv.y, uv.x);
        float spikes = fmod(blades, 2.0) > 0.5 ? blades * 2.0 : blades;
        float s = pow(abs(cos(th * spikes * 0.5 + 0.6)), 90.0);
        a = s * pow(saturate(1.0 - r), 2.5) / (0.06 + r * 3.0) * 0.5;
    } else if (in.kind < 2.5) {
        a = exp(-abs(uv.y) * 3.5) * pow(saturate(1.0 - abs(uv.x)), 3.0) * (1.0 - smoothstep(0.7, 1.0, abs(uv.y)));
    } else {
        // ghost: the aperture's polygon, brighter at the rim
        float seg = 6.2831853 / blades;
        float th = atan2(uv.y, uv.x) + 0.3;
        float pr = r * cos(fmod(th + 100.0 * seg, seg) - 0.5 * seg) / cos(0.5 * seg);
        a = (1.0 - smoothstep(0.82, 0.9, pr)) * (0.35 + 0.65 * smoothstep(0.4, 0.88, pr));
    }
    return half4(half3(in.color * a * weight), 1);
}

// ---------------------------------------------------------------- bloom prefilter + composite

fragment half4 filmBloomPrefilter(FOut in [[stage_in]], texture2d<half> src [[texture(0)]]) {
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    float2 ts = 1.0 / float2(src.get_width(), src.get_height());
    float3 c = 0; float w = 0;
    for (int k = 0; k < 4; k++) {
        float2 o = float2((k & 1) ? 0.5 : -0.5, (k & 2) ? 0.5 : -0.5);
        float3 s = float3(src.sample(ls, in.uv + ts * o).rgb);
        // weight down single very bright texels so tiny highlights don't flicker in the bloom
        float k2 = 1.0 / (1.0 + fLuma(s) * 0.25);
        c += s * k2; w += k2;
    }
    c /= w;
    float l = max(c.r, max(c.g, c.b));
    c *= min(1.0, 60.0 / max(l, 1e-4));
    return half4(half3(c), 1);
}

struct FPost {
    float4 a;   // x exposure (linear), y bloom, z veiling glare, w tonemap (0 AgX, 1 ACES)
    float4 b;   // x vignette, y grain, z frame seed, w dither step (1/255 or 1/1023; 0 = none)
    float4 c;   // x whip blur (frame widths), y whip slide, z whip dir x, w whip dir y
    float4 d;   // x flash 0..1, y aspect, z grain scale, w unused
};

inline float3 fAgx(float3 v) {
    const float3x3 m = float3x3(float3(0.842479062253094, 0.0423282422610123, 0.0423756549057051),
                                float3(0.0784335999999992, 0.878468636469772, 0.0784336),
                                float3(0.0792237451477643, 0.0791661274605434, 0.879142973793104));
    const float minEv = -12.47393, maxEv = 4.026069;
    v = m * max(v, 0.0);
    v = clamp(log2(max(v, 1e-10)), minEv, maxEv);
    v = (v - minEv) / (maxEv - minEv);
    float3 x2 = v * v, x4 = x2 * x2;
    v = 15.5 * x4 * x2 - 40.14 * x4 * v + 31.96 * x4 - 6.868 * x2 * v + 0.4298 * x2 + 0.1191 * v - 0.00232;
    // a punchier look for stage light: more contrast and saturation than the base curve
    float l = fLuma(v);
    v = pow(max(v, 0.0), float3(1.32));
    l = fLuma(v);
    v = l + 1.45 * (v - l);
    const float3x3 inv = float3x3(float3(1.19687900512017, -0.0528968517574562, -0.0529716355144438),
                                  float3(-0.0980208811401368, 1.15190312990417, -0.0980434501171241),
                                  float3(-0.0990297440797205, -0.0989611768448433, 1.15107367264116));
    v = inv * v;
    return pow(saturate(v), float3(2.2));   // back to linear display light
}

inline float fGrain(float2 p, float seed) {
    float2 i = floor(p), f = fract(p);
    float a = fHash(float3(i, seed)), b = fHash(float3(i + float2(1, 0), seed));
    float c = fHash(float3(i + float2(0, 1), seed)), d = fHash(float3(i + float2(1, 1), seed));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fragment half4 filmComposite(FOut in [[stage_in]],
                             constant FPost& p [[buffer(0)]],
                             texture2d<half> acc [[texture(0)]],
                             texture2d<half> bloom [[texture(1)]],
                             texture2d<half> veil [[texture(2)]]) {
    constexpr sampler ms(coord::normalized, filter::linear, address::mirrored_repeat);
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    float2 uv = in.uv;
    float2 wdir = float2(p.c.z, -p.c.w * p.d.y);   // screen y is down; lengths are in frame widths
    float2 buv = uv + wdir * p.c.y;
    float3 c;
    if (p.c.x > 0.0005) {
        // whip pan: a long directional blur in linear light
        float3 s = 0;
        const int N = 32;
        float j = fIGN(in.pos.xy);
        for (int k = 0; k < N; k++) {
            float t = (float(k) + j) / float(N) - 0.5;
            s += float3(acc.sample(ms, buv + wdir * p.c.x * t).rgb);
        }
        c = s / float(N);
    } else {
        c = float3(acc.sample(ms, buv).rgb);
    }
    c += float3(bloom.sample(ms, buv).rgb) * p.a.y;
    // veiling glare: light scattered inside the lens lifts the whole frame a little towards the bright sources
    c += float3(veil.sample(ls, uv).rgb) * p.a.z;
    c *= p.a.x;
    // natural vignette
    float2 q = (uv - 0.5) * float2(p.d.y, 1.0);
    float r2 = dot(q, q) / (0.25 * (p.d.y * p.d.y + 1.0));
    c *= 1.0 - p.b.x * 0.6 * smoothstep(0.15, 1.15, r2);
    // flash to white: exposure blows out, then the frame is white
    float fl = p.d.x;
    c = c * (1.0 + fl * fl * 24.0) + fl * fl * fl * 3.0;
    float3 m = p.a.w > 0.5 ? aces(c) : fAgx(c);
    m = mix(m, float3(1.0), smoothstep(0.75, 1.0, fl));
    m = toSRGB(saturate(m));
    if (p.b.y > 0.0) {
        // grain: strongest in the mid-tones, fine, new every frame
        float2 gp = in.pos.xy * p.d.z;
        float g = fGrain(gp, p.b.z) + fGrain(gp * 0.5 + 17.0, p.b.z + 3.0) * 0.5 - 0.75;
        float l = fLuma(m);
        m += g * p.b.y * 0.06 * (0.25 + 1.4 * l * (1.0 - l) * 2.0);
    }
    if (p.b.w > 0.0) {
        float n = fIGN(in.pos.xy + p.b.z * 7.0);
        m += (n - 0.5) * p.b.w;
    }
    return half4(half3(saturate(m)), 1);
}

// Y′CbCr BT.709 video range, 10 bits in the top of 16.
fragment float filmToLuma(FOut in [[stage_in]], texture2d<half> rgb [[texture(0)]]) {
    float3 c = float3(rgb.read(uint2(in.pos.xy)).rgb);
    float y = dot(c, float3(0.2126, 0.7152, 0.0722));
    float code = 64.0 + 876.0 * saturate(y);
    return (floor(code + 0.5) * 64.0) / 65535.0;
}

fragment float2 filmToChroma(FOut in [[stage_in]], texture2d<half> rgb [[texture(0)]], constant float2& sub [[buffer(0)]]) {
    uint2 o = uint2(float2(uint2(in.pos.xy)) * sub);
    uint w = rgb.get_width(), h = rgb.get_height();
    float3 c = 0; float n = 0;
    for (uint y = 0; y < uint(sub.y); y++) {
        for (uint x = 0; x < uint(sub.x); x++) {
            c += float3(rgb.read(min(o + uint2(x, y), uint2(w - 1, h - 1))).rgb); n += 1.0;
        }
    }
    c /= n;
    float yy = dot(c, float3(0.2126, 0.7152, 0.0722));
    float cb = (c.b - yy) / 1.8556, cr = (c.r - yy) / 1.5748;
    float2 code = 512.0 + 896.0 * clamp(float2(cb, cr), -0.5, 0.5);
    return (floor(code + 0.5) * 64.0) / 65535.0;
}

// plain copy with a weight (accumulating a second scene, debugging)
fragment half4 filmCopy(FOut in [[stage_in]], texture2d<half> src [[texture(0)]], constant float& weight [[buffer(0)]]) {
    constexpr sampler ls(coord::normalized, filter::linear, address::clamp_to_edge);
    return half4(half3(float3(src.sample(ls, in.uv).rgb) * weight), 1);
}
"""
}
