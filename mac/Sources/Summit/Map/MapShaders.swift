// Metal shader source for the map, compiled at runtime (no offline `metal` compiler without Xcode).
// Port of galaxy.js (VERT / FRAG_CORE / FRAG_HALO) plus rings, GPU label layout and the map backdrop.
// Every point's position is computed on the GPU from three layouts (transition start, flat map, 3D) and two blend
// factors, so space changes and 2D↔3D morph with no per-frame CPU work; labels are placed and collision-culled by a
// compute kernel, so the main thread does no per-frame label layout.

enum MapShaders {
    static let source = #"""
#include <metal_stdlib>
using namespace metal;

struct Uniforms {
    float4x4 viewProj;
    float4x4 view;
    float2 res;        // drawable pixels
    float2 viewPt;     // view size in points
    float trans;       // layout transition (eased) 0 = from, 1 = target
    float morph;       // 0 = flat map, 1 = 3D
    float styleT;      // colour / alpha transition (eased)
    float dotPx;       // base dot size in pixels (dot × pixel ratio)
    float zoom;        // point size factor from zoom
    float ref;         // camera distance (perspective size reference)
    float glow;
    float time;
    float zoomLevel;   // fit distance / distance (1 = whole map)
    float dt;          // seconds since the last frame
    float scale;       // backing scale (px per pt)
    float labelCount;
};

struct LabelInfo {
    uint start; uint count; float minZoom; float maxZoom;
    float4 uv;
    float2 sizePt; float2 padPt;
    float4 color;
};

struct LabelState { float2 center; float opacity; float seen; };

struct Ring { uint index; float radius; float width; float kind; float4 color; };

static inline float3 pointPos(uint i, device const float4* pF, device const float4* p2, device const float4* p3,
                              constant Uniforms& u) {
    float3 t = mix(p2[i].xyz, p3[i].xyz, u.morph);
    return mix(pF[i].xyz, t, u.trans);
}

// ---- backdrop: the .mapbg gradient (faint violet top-right, faint cyan bottom-left) ----
struct BgOut { float4 pos [[position]]; };
vertex BgOut bgVert(uint vid [[vertex_id]]) {
    float2 p = float2((vid << 1) & 2, vid & 2);
    BgOut o; o.pos = float4(p * 2.0 - 1.0, 0.0, 1.0); return o;
}
fragment float4 bgFrag(BgOut in [[stage_in]], constant Uniforms& u [[buffer(0)]]) {
    float2 pt = in.pos.xy / u.scale;
    float3 base = float3(2.0, 4.0, 10.0) / 255.0;
    float t1 = length((pt - float2(0.82 * u.viewPt.x, -0.10 * u.viewPt.y)) / float2(1100.0, 620.0));
    float a1 = 0.10 * max(0.0, 1.0 - t1 / 0.6);
    base = mix(base, float3(168.0, 116.0, 255.0) / 255.0, a1);
    float t2 = length((pt - float2(-0.10 * u.viewPt.x, 1.10 * u.viewPt.y)) / float2(900.0, 600.0));
    float a2 = 0.07 * max(0.0, 1.0 - t2 / 0.6);
    base = mix(base, float3(124.0, 200.0, 255.0) / 255.0, a2);
    // tiny dither against banding
    float n = fract(sin(dot(in.pos.xy, float2(12.9898, 78.233))) * 43758.5453);
    base += (n - 0.5) / 255.0;
    return float4(base, 1.0);
}

// ---- stars ----
struct PointOut {
    float4 pos [[position]];
    float size [[point_size]];
    float3 color;
    float alpha;
    float px;          // drawn size in pixels (the edge stays about one pixel at any zoom)
};

vertex PointOut pointVert(uint vid [[vertex_id]],
                          constant Uniforms& u [[buffer(0)]],
                          device const float4* pF [[buffer(1)]],
                          device const float4* p2 [[buffer(2)]],
                          device const float4* p3 [[buffer(3)]],
                          device const float4* styleFrom [[buffer(4)]],
                          device const float4* styleTo [[buffer(5)]],
                          device const float* sizes [[buffer(6)]],
                          constant float& halo [[buffer(7)]]) {
    float3 p = pointPos(vid, pF, p2, p3, u);
    float4 mv = u.view * float4(p, 1.0);
    float persp = mix(1.0, clamp(u.ref / max(-mv.z, 1e-4), 0.35, 2.6), u.morph);
    float4 s = mix(styleFrom[vid], styleTo[vid], u.styleT);
    PointOut o;
    o.pos = u.viewProj * float4(p, 1.0);
    o.size = max(1.0, u.dotPx * sizes[vid] * u.zoom * persp * (halo > 0.5 ? 3.2 : 1.0));
    o.px = o.size;
    o.color = s.rgb;
    o.alpha = s.a;
    return o;
}

fragment float4 coreFrag(PointOut in [[stage_in]], float2 pc [[point_coord]]) {
    float r = length(pc - 0.5);
    float a = smoothstep(0.5, 0.5 - min(0.14, 1.4 / in.px), r);   // [swshell] was 14 % of the dot: soft when zoomed in
    if (a <= 0.0) discard_fragment();
    float3 c = mix(in.color, float3(1.0), smoothstep(0.26, 0.0, r) * 0.35);   // hot centre
    return float4(c, a * in.alpha);
}

fragment float4 haloFrag(PointOut in [[stage_in]], float2 pc [[point_coord]], constant Uniforms& u [[buffer(0)]]) {
    float r = length(pc - 0.5) * 2.0;
    float a = exp(-r * r * 5.0) * u.glow * in.alpha * in.alpha;
    if (a < 0.004) discard_fragment();
    return float4(in.color * a, a);
}

// ---- rings (open track, neighbours, selected rows, hover, now playing) ----
struct RingOut {
    float4 pos [[position]];
    float size [[point_size]];
    float4 color;
    float radiusPx;
    float widthPx;
    float sizePx;
    float glow;
    float scale;
    float cross;
};

vertex RingOut ringVert(uint vid [[vertex_id]],
                        constant Uniforms& u [[buffer(0)]],
                        device const float4* pF [[buffer(1)]],
                        device const float4* p2 [[buffer(2)]],
                        device const float4* p3 [[buffer(3)]],
                        device const Ring* rings [[buffer(4)]]) {
    Ring r = rings[vid];
    float3 p = pointPos(r.index, pF, p2, p3, u);
    float radius = r.radius, alpha = r.color.a, glow = 0.0;
    if (r.kind > 0.5 && r.kind < 1.5) {           // now-playing pulse ("ping" 1.6 s)
        float ph = fract(u.time / 1.6);
        radius *= mix(1.0, 2.6, ph);
        alpha *= 0.8 * (1.0 - ph);
    } else if (r.kind > 2.5) {                     // the open track: ring + crosshair ticks + soft halo
        glow = 1.0;
    } else if (r.kind > 1.5) {                     // now-playing ring: soft glow
        glow = 1.0;
    }
    float cross = r.kind > 2.5 ? 1.0 : 0.0;
    RingOut o;
    o.pos = u.viewProj * float4(p, 1.0);
    float sizePx = (radius + r.width + (cross > 0.5 ? 18.0 : glow > 0.5 ? 12.0 : 3.0)) * 2.0 * u.scale;
    o.size = sizePx;
    o.sizePx = sizePx;
    o.radiusPx = radius * u.scale;
    o.widthPx = r.width * u.scale;
    o.color = float4(r.color.rgb, alpha);
    o.glow = glow;
    o.scale = u.scale;
    o.cross = cross;
    return o;
}

fragment float4 ringFrag(RingOut in [[stage_in]], float2 pc [[point_coord]]) {
    float d = length(pc - 0.5) * in.sizePx;
    float e = abs(d - in.radiusPx);
    float a = 1.0 - smoothstep(in.widthPx * 0.5 - 0.6, in.widthPx * 0.5 + 0.6, e);
    if (in.glow > 0.5) {
        float g = exp(-pow(max(e - in.widthPx * 0.5, 0.0) / (4.0 * in.scale), 2.0)) * 0.45;
        a = max(a, g * 0.6);
    }
    if (in.cross > 0.5) {                          // four ticks outside the ring: N, E, S, W
        float2 v = (pc - 0.5) * in.sizePx;
        float2 av = abs(v);
        float along = max(av.x, av.y), across = min(av.x, av.y);
        float r0 = in.radiusPx + 3.0 * in.scale, r1 = in.radiusPx + 15.0 * in.scale;
        float t = (1.0 - smoothstep(0.7 * in.scale, 1.3 * in.scale, across))
                * smoothstep(r0 - 0.6, r0 + 0.6, along) * (1.0 - smoothstep(r1 - 0.6, r1 + 0.6, along));
        a = max(a, t);
    }
    a *= in.color.a;
    if (a < 0.003) discard_fragment();
    return float4(in.color.rgb * a, a);
}

// ---- labels: placed, culled and faded on the GPU ----
kernel void labelLayout(constant Uniforms& u [[buffer(0)]],
                        device const float4* pF [[buffer(1)]],
                        device const float4* p2 [[buffer(2)]],
                        device const float4* p3 [[buffer(3)]],
                        device const LabelInfo* info [[buffer(4)]],
                        device const uint* members [[buffer(5)]],
                        device LabelState* st [[buffer(6)]],
                        uint tid [[thread_index_in_threadgroup]],
                        uint tcount [[threads_per_threadgroup]]) {
    threadgroup float2 centers[256];
    threadgroup uchar cand[256];
    threadgroup uchar vis[256];
    threadgroup float4 taken[256];
    uint n = min(uint(u.labelCount), 256u);
    for (uint k = tid; k < n; k += tcount) {
        LabelInfo L = info[k];
        uchar ok = 0;
        float2 c = float2(0.0);
        if (u.zoomLevel >= L.minZoom && u.zoomLevel < L.maxZoom) {
            float2 sum = float2(0.0);
            uint m = 0;
            for (uint q = 0; q < L.count; q++) {
                uint i = members[L.start + q];
                float4 c4 = u.viewProj * float4(pointPos(i, pF, p2, p3, u), 1.0);
                if (c4.w <= 1e-5) continue;
                sum += float2((c4.x / c4.w + 1.0) * 0.5 * u.viewPt.x, (1.0 - c4.y / c4.w) * 0.5 * u.viewPt.y);
                m++;
            }
            if (m > 0) {
                c = sum / float(m);
                ok = (c.x > -100.0 && c.y > -40.0 && c.x < u.viewPt.x + 100.0 && c.y < u.viewPt.y + 40.0) ? 1 : 0;
            }
        }
        centers[k] = c;
        cand[k] = ok;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (tid == 0) {   // greedy: higher priority first; a label overlapping an already placed one hides
        uint nt = 0;
        for (uint k = 0; k < n; k++) {
            vis[k] = 0;
            if (!cand[k]) continue;
            float2 h = info[k].sizePt * 0.5 + float2(4.0, 2.0);
            float4 b = float4(centers[k] - h, centers[k] + h);
            bool hit = false;
            for (uint j = 0; j < nt; j++) {
                float4 t = taken[j];
                if (b.x < t.z && b.z > t.x && b.y < t.w && b.w > t.y) { hit = true; break; }
            }
            if (!hit) { taken[nt++] = b; vis[k] = 1; }
        }
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    float k = 1.0 - exp(-u.dt / 0.09);
    for (uint q = tid; q < n; q += tcount) {
        LabelState s = st[q];
        if (cand[q]) { s.center = centers[q]; s.seen = 1.0; }
        float target = vis[q] ? 1.0 : 0.0;
        s.opacity += (target - s.opacity) * k;
        if (abs(target - s.opacity) < 0.003) s.opacity = target;
        st[q] = s;
    }
}

struct LabelOut {
    float4 pos [[position]];
    float2 uv;
    float3 color;
    float opacity;
};

vertex LabelOut labelVert(uint vid [[vertex_id]], uint iid [[instance_id]],
                          constant Uniforms& u [[buffer(0)]],
                          device const LabelInfo* info [[buffer(4)]],
                          device const LabelState* st [[buffer(6)]]) {
    const float2 corners[6] = { float2(0, 0), float2(1, 0), float2(0, 1), float2(1, 0), float2(1, 1), float2(0, 1) };
    LabelInfo L = info[iid];
    LabelState s = st[iid];
    float2 c = corners[vid];
    float2 q = L.sizePt + 2.0 * L.padPt;
    float2 originPx = round((s.center - q * 0.5) * u.scale);      // whole device pixels: crisp text
    float2 px = originPx + c * q * u.scale;
    LabelOut o;
    float2 ndc = px / u.res * 2.0 - 1.0;
    o.pos = s.opacity < 0.004 ? float4(-2.0, -2.0, 0.0, 1.0) : float4(ndc.x, -ndc.y, 0.0, 1.0);
    o.uv = mix(L.uv.xy, L.uv.zw, c);
    o.color = L.color.rgb;
    o.opacity = s.opacity;
    return o;
}

fragment float4 labelFrag(LabelOut in [[stage_in]], texture2d<float> atlas [[texture(0)]]) {
    constexpr sampler smp(filter::linear, address::clamp_to_edge);
    float2 g = atlas.sample(smp, in.uv).rg;
    float glyph = g.r;
    float halo = min(1.0, g.g * 2.2) * 0.94 * (1.0 - glyph);   // [swshell] nearly solid next to the letters: they sit on stars
    float3 bg = float3(2.0, 5.0, 14.0) / 255.0;
    float a = glyph + halo;
    float3 rgb = mix(in.color, float3(1.0), 0.6) * glyph + bg * halo;
    return float4(rgb, a) * in.opacity;
}
"""#
}
