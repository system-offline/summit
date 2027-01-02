import AppKit
import CoreText
import Metal
import PerformEngine
import QuartzCore

/// Shared Metal state for the Perform waveforms: device, queue, two pipelines (instanced waveform columns computed on
/// the GPU straight from the engine's bin bytes; instanced rectangles for grid / markers / playhead / digits) and a
/// small digit atlas for hot-cue flags. Shaders are compiled once from source (no offline compiler without Xcode).
final class PerformWaveRenderer: @unchecked Sendable {
    /// Waveform drawing happens off the main thread on per-view serial queues (`WaveRenderState.queue`).
    /// [perfwave] One shared serial queue made every view wait behind any other view's `nextDrawable` (render-queue
    /// wait p50 13.6 / p99 24.9 ms with 8 lanes at 120 Hz); the bins cache is guarded by `binsLock`.
    static let shared: PerformWaveRenderer? = PerformWaveRenderer()

    let device: MTLDevice
    let queue: MTLCommandQueue
    let wavePipeline: MTLRenderPipelineState
    let rectPipeline: MTLRenderPipelineState
    let atlas: MTLTexture
    let sampler: MTLSamplerState
    static let pixelFormat = MTLPixelFormat.bgra8Unorm
    /// Bytes per uploaded waveform, keyed by (deck, load generation) so each track uploads once (`binsLock`).
    private var bins: [Int: (gen: UInt64, buffer: MTLBuffer, count: Int, bps: Double)] = [:]

    private init?() {
        guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue() else { return nil }
        self.device = device
        self.queue = queue
        do {
            let lib = try device.makeLibrary(source: Self.shaderSource, options: nil)
            func pipe(_ v: String, _ f: String) throws -> MTLRenderPipelineState {
                let d = MTLRenderPipelineDescriptor()
                d.vertexFunction = lib.makeFunction(name: v)
                d.fragmentFunction = lib.makeFunction(name: f)
                let a = d.colorAttachments[0]!
                a.pixelFormat = Self.pixelFormat
                a.isBlendingEnabled = true
                a.rgbBlendOperation = .add
                a.alphaBlendOperation = .add
                a.sourceRGBBlendFactor = .sourceAlpha
                a.sourceAlphaBlendFactor = .one
                a.destinationRGBBlendFactor = .oneMinusSourceAlpha
                a.destinationAlphaBlendFactor = .oneMinusSourceAlpha
                return try device.makeRenderPipelineState(descriptor: d)
            }
            wavePipeline = try pipe("waveVertex", "waveFragment")
            rectPipeline = try pipe("rectVertex", "rectFragment")
        } catch {
            FileHandle.standardError.write("perform: waveform shaders failed: \(error)\n".data(using: .utf8)!)
            return nil
        }
        guard let atlas = Self.makeAtlas(device) else { return nil }
        self.atlas = atlas
        let sd = MTLSamplerDescriptor()
        sd.minFilter = .linear; sd.magFilter = .linear
        guard let s = device.makeSamplerState(descriptor: sd) else { return nil }
        sampler = s
    }

    /// The GPU copy of a deck's waveform with its zoom levels. [perfwave] Built once per load on a utility queue
    /// (off the main thread, the audio thread and the render queues); until it's ready this returns nil (the lane
    /// draws without its waveform for those few ms) and when it is, `tablesReady` changes (part of every waveform's
    /// redraw signature) and the frame loop wakes, so a paused deck draws it too. Called from the render queues.
    func binsBuffer(deck: Int, gen: UInt64, waveform: Waveform?, now: Bool = false) -> (buffer: MTLBuffer, count: Int, bps: Double)? {
        binsLock.lock(); defer { binsLock.unlock() }
        guard let w = waveform, w.binCount > 0 else { bins[deck] = nil; return nil }
        if let b = bins[deck], b.gen == gen { return (b.buffer, b.count, b.bps) }
        if now {   // snapshots (offscreen, drawn once): build right here
            guard let buf = w.withUnsafeBins({ Self.tableBuffer(device, $0) }) else { return nil }
            bins[deck] = (gen, buf, w.binCount, Double(w.binsPerSecond))
            return (buf, w.binCount, Double(w.binsPerSecond))
        }
        if building[deck] == gen { return nil }
        building[deck] = gen
        let dev = self.device
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let buf = w.withUnsafeBins { Self.tableBuffer(dev, $0) }   // [zerocopy] built in place, bytesNoCopy
            binsLock.lock()
            if building[deck] == gen {
                building[deck] = nil
                if let buf { bins[deck] = (gen, buf, w.binCount, Double(w.binsPerSecond)) }
            }
            binsLock.unlock()
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    Self.tablesReady &+= 1
                    PerformModel.shared.wake()
                }
            }
        }
        return nil
    }
    private let binsLock = NSLock()
    private var building: [Int: UInt64] = [:]
    /// Bumped on the main thread each time a deck's zoom levels are ready (waveform redraw signature).
    @MainActor static var tablesReady = 0

    // MARK: zoom levels ([perfwave] the waveform's "mipmaps")

    /// Levels above the raw bins: level L holds, per bin i, the max of bins [i, i + 2^L) (a sparse table). Any column's
    /// max is then two reads (one read loop of 64-bin steps past 2^maxLevel bins), so no zoom or overview ever scans
    /// its bins per frame, and the result is the exact max of the column (the old per-draw scan sampled every n/192th
    /// bin past 192 bins).
    nonisolated static let maxLevel = 6

    /// Level 0 (the bins as they are) then levels 1…maxLevel, each `bins.count` bytes (3 bands interleaved).
    nonisolated static func maxTable(_ bins: UnsafeBufferPointer<UInt8>) -> [UInt8] {
        let n = (bins.count / 3) * 3
        var t = [UInt8](repeating: 0, count: n * (maxLevel + 1))
        t.withUnsafeMutableBufferPointer { maxTable(bins, into: $0.baseAddress!) }
        return t
    }

    /// [zerocopy] The zoom-level table built straight into page-aligned memory that Metal wraps with
    /// `bytesNoCopy` (unified memory: the GPU reads these pages, no upload copy, no transient array).
    nonisolated static func tableBuffer(_ device: MTLDevice, _ bins: UnsafeBufferPointer<UInt8>) -> MTLBuffer? {
        let n = (bins.count / 3) * 3
        let page = Int(getpagesize())
        let len = max(page, (n * (maxLevel + 1) + page - 1) / page * page)
        var p: UnsafeMutableRawPointer?
        guard posix_memalign(&p, page, len) == 0, let p else { return nil }
        maxTable(bins, into: p.assumingMemoryBound(to: UInt8.self))
        guard let b = device.makeBuffer(bytesNoCopy: p, length: len, options: .storageModeShared, deallocator: { q, _ in free(q) })
        else { free(p); return nil }
        return b
    }

    /// Fills `out` (`(bins.count / 3) * 3 * (maxLevel + 1)` bytes) with the levels.
    nonisolated static func maxTable(_ bins: UnsafeBufferPointer<UInt8>, into outBase: UnsafeMutablePointer<UInt8>) {
        let count = bins.count / 3
        let n = count * 3   // whole triples only (the shader's level stride is binCount * 3)
        do {
            let out = UnsafeMutableBufferPointer(start: outBase, count: n * (maxLevel + 1))
            _ = out.baseAddress!.update(from: bins.baseAddress!, count: n)
            for L in 1...maxLevel {
                let prev = out.baseAddress! + (L - 1) * n, cur = out.baseAddress! + L * n
                let half = 1 << (L - 1)
                let full = max(0, count - half)
                // bins whose second half exists: max of the two halves (contiguous, vectorises)
                let m = full * 3, off = half * 3
                var j = 0
                let src = UnsafeRawPointer(prev), dst = UnsafeMutableRawPointer(cur)
                while j + 64 <= m {   // 64 bytes a step (debug builds don't vectorise the scalar loop)
                    let a = src.loadUnaligned(fromByteOffset: j, as: SIMD64<UInt8>.self)
                    let b = src.loadUnaligned(fromByteOffset: j + off, as: SIMD64<UInt8>.self)
                    dst.storeBytes(of: pointwiseMax(a, b), toByteOffset: j, as: SIMD64<UInt8>.self)
                    j += 64
                }
                while j < m { cur[j] = max(prev[j], prev[j + off]); j += 1 }
                // tail: the window runs off the end, its first half already covers what's left
                for j in (full * 3)..<n { cur[j] = prev[j] }
            }
        }
    }

    /// The max of bins [b0, b1) of one band from `maxTable` (the shader's lookup, for tests).
    nonisolated static func columnMax(_ t: [UInt8], count: Int, band: Int, b0: Int, b1: Int) -> UInt8 {
        let n = b1 - b0
        guard n > 0 else { return 0 }
        let L = min(maxLevel, Int.bitWidth - 1 - n.leadingZeroBitCount)
        let w = 1 << L, base = L * count * 3
        var a = t[base + (b1 - w) * 3 + band]
        var b = b0
        while b + w < b1 { a = max(a, t[base + b * 3 + band]); b += w }
        return a
    }

    // MARK: glyph atlas ("1"…"8", "C", "9", "0" for bar numbers, then "A"…"H" for hot-cue flags)

    static let atlasCells = 19
    static let atlasCell = 48

    static func atlasUV(_ cell: Int) -> SIMD4<Float> {
        let w = Float(1) / Float(atlasCells)
        return SIMD4(Float(cell) * w, 0, Float(cell + 1) * w, 1)
    }

    static func cueUV(_ index: Int) -> SIMD4<Float> {
        atlasUV(11 + min(max(index, 0), 7))
    }

    /// [waveread] A digit 0…9 without the empty margin of its cell (bar numbers: small, set close together).
    /// `digitAspect` = width / height of what it shows.
    static func digitUV(_ digit: Int) -> SIMD4<Float> {
        let cell = digit == 0 ? 10 : digit == 9 ? 9 : digit - 1, w = Float(1) / Float(atlasCells)
        return SIMD4((Float(cell) + 0.25) * w, 0.19, (Float(cell) + 0.75) * w, 0.81)
    }
    static let digitAspect: Float = 0.5 / 0.62

    private static func makeAtlas(_ device: MTLDevice) -> MTLTexture? {
        let cell = atlasCell, n = atlasCells
        let w = cell * n, h = cell
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
                                  space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return nil }
        ctx.setFillColor(gray: 0, alpha: 1)
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        let font = CTFontCreateWithName("HelveticaNeue-Bold" as CFString, CGFloat(cell) * 0.78, nil)
        let labels = ["1", "2", "3", "4", "5", "6", "7", "8", "C", "9", "0", "A", "B", "C", "D", "E", "F", "G", "H"]
        for (k, s) in labels.enumerated() {
            let attr = NSAttributedString(string: s, attributes: [
                NSAttributedString.Key(kCTFontAttributeName as String): font,
                NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true,
            ])
            let line = CTLineCreateWithAttributedString(attr)
            let b = CTLineGetBoundsWithOptions(line, .useGlyphPathBounds)
            ctx.setFillColor(gray: 1, alpha: 1)
            ctx.textPosition = CGPoint(x: CGFloat(k * cell) + (CGFloat(cell) - b.width) / 2 - b.minX,
                                       y: (CGFloat(cell) - b.height) / 2 - b.minY)
            CTLineDraw(line, ctx)
        }
        guard let data = ctx.data else { return nil }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .r8Unorm, width: w, height: h, mipmapped: false)
        d.usage = .shaderRead
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        t.replace(region: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0, withBytes: data, bytesPerRow: w)
        return t
    }

    // MARK: shaders

    /// [waveread] Rekordbox-inspired saturated waveform colours (bass, mids, highs): zero pastel wash.
    /// RGB (blended): deep crimson bass, saturated green mids, electric royal-blue highs.
    nonisolated static let blendRGB: [SIMD3<Float>] = [SIMD3(0.95, 0.14, 0.10), SIMD3(0.10, 0.82, 0.24), SIMD3(0.08, 0.44, 1.0)]
    nonisolated static let bandRGB: [SIMD3<Float>] = [SIMD3(0.06, 0.34, 1.0), SIMD3(1.0, 0.50, 0.05), SIMD3(0.96, 0.98, 1.0)]

    static let shaderSource = """
    #include <metal_stdlib>
    using namespace metal;

    struct WaveU {
        float2 size;      // drawable px
        float x0;         // px of column firstCol's left edge
        float colPx;      // column width px (>= 1)
        int binsPerCol;
        int firstCol;
        int cols;
        int binCount;
        float playheadX;  // px
        float dim;        // brightness of the played part
        float gain;
        float top;        // lane top px
        float height;     // lane height px
        float look;       // 0 = a colour per band (three layers), 1 = the old three blues, 2 = one blended layer
        float rise;       // 1 = the top half only: columns stand on the bottom edge (overviews)
    };

    struct WOut { float4 pos [[position]]; float3 color; float dy; float h; float left [[flat]]; float playheadX [[flat]]; float played [[flat]]; };
    constant int MAXLEVEL = \(maxLevel);

    // [waveread] A colour per band, bass behind and highs in front: deep blue, amber, white (apart for the common
    // colour-blindnesses too: they differ in blue-yellow and in lightness, not in red-green).
    constant float3 bandColor[3] = { float3(\(bandRGB[0].x), \(bandRGB[0].y), \(bandRGB[0].z)), float3(\(bandRGB[1].x), \(bandRGB[1].y), \(bandRGB[1].z)), float3(\(bandRGB[2].x), \(bandRGB[2].y), \(bandRGB[2].z)) };
    constant float3 blueColor[3] = { float3(0.06, 0.32, 0.92), float3(0.18, 0.56, 1.0), float3(0.88, 0.95, 1.0) };
    constant float bandScale[3] = { 1.0, 0.78, 0.55 };

    // Level 0…1 of column k in one band; -1 off the track.
    static float waveAmp(int k, uint band, constant WaveU& u, const device uchar* bins) {
        int b0 = clamp(k * u.binsPerCol, 0, u.binCount);
        int b1 = clamp((k + 1) * u.binsPerCol, 0, u.binCount);
        int n = b1 - b0;
        if (n <= 0) return -1.0;
        // [perfwave] zoom levels precomputed at load (maxTable): exact column max in two reads
        int L = min(MAXLEVEL, 31 - int(clz(uint(n))));
        int w = 1 << L;
        const device uchar* t = bins + L * u.binCount * 3 + int(band);
        float a = float(t[(b1 - w) * 3]);
        for (int b = b0; b + w < b1; b += w) { a = max(a, float(t[b * 3])); }
        return a / 255.0;
    }

    // Half height (px) of column k in one band; -1 off the track.
    static float waveHalf(int k, uint band, constant WaveU& u, const device uchar* bins) {
        float a = waveAmp(k, band, u, bins);
        if (a < 0.0) return -1.0;
        return max(pow(a, 0.85) * bandScale[band] * u.gain * u.height * 0.5, 0.5);
    }

    // [waveblend] One shape a column: as tall as its loudest band (bass counts in full, highs a little less, mids
    // least, so a quiet passage is low and a drum hit stands up), in one colour mixed from what sounds there.
    constant float3 blendColor[3] = { float3(\(blendRGB[0].x), \(blendRGB[0].y), \(blendRGB[0].z)), float3(\(blendRGB[1].x), \(blendRGB[1].y), \(blendRGB[1].z)), float3(\(blendRGB[2].x), \(blendRGB[2].y), \(blendRGB[2].z)) };
    constant float blendScale[3] = { 1.0, 0.6, 0.8 };
    static float3 blendAmps(int k, constant WaveU& u, const device uchar* bins) {
        return float3(waveAmp(k, 0, u, bins), waveAmp(k, 1, u, bins), waveAmp(k, 2, u, bins));
    }
    static float blendHalf(float3 a, constant WaveU& u) {
        if (a.x < 0.0) return -1.0;
        float3 h = pow(a, float3(0.85)) * float3(blendScale[0], blendScale[1], blendScale[2]);
        return max(max(h.x, max(h.y, h.z)) * u.gain * u.height * 0.5, 0.5);
    }
    // Each band's share is a power of its level (the loudest decides, the others tint). Close up (a bin a column)
    // the power is 2 and the highs count 3.5 times, so a quiet passage is an even blue-green; zoomed out (16 bins or
    // more a column, where every column holds some hit) the power is 5, so only real hi-hat passages turn blue and
    // the breaks stay green. The mix is then made deeper (most of its grey taken out) and as bright as the column
    // is loud, never below two thirds of that: quiet parts keep their colour.
    static float3 blendMix(float3 a, constant WaveU& u) {
        float t = saturate(log2(float(max(u.binsPerCol, 1))) / 4.0);
        float3 w = pow(max(a, 1e-4), float3(mix(2.6, 5.2, t))) * float3(2.3, 1.25, mix(2.8, 1.8, t));
        float3 c = (w.x * blendColor[0] + w.y * blendColor[1] + w.z * blendColor[2]) / max(w.x + w.y + w.z, 1e-9);
        c -= 0.92 * min(c.x, min(c.y, c.z));
        c /= max(max(c.x, max(c.y, c.z)), 1e-5);
        return c * (0.50 + 0.50 * saturate(max(a.x, max(a.y, a.z))));
    }

    // [swcpu] One strip per column. A falling level slopes down to the next column (no stairs when zoomed in); a rising
    // one jumps at the column's own edge, so an attack stays upright exactly on its beat. Edges are soft over one pixel:
    // the outline from the fragment's distance to it, the left edge by its coverage. Each strip runs half a pixel under
    // the next one, so the joints stay solid.
    vertex WOut waveVertex(uint vid [[vertex_id]], uint iid [[instance_id]],
                           constant WaveU& u [[buffer(0)]], const device uchar* bins [[buffer(1)]]) {
        bool blended = u.look > 1.5;   // one instance a column, not one a band
        uint band = blended ? 0 : iid / uint(u.cols);
        int i = int(iid % uint(u.cols));
        float3 amps = blended ? blendAmps(u.firstCol + i, u, bins) : float3(0.0);
        float h = blended ? blendHalf(amps, u) : waveHalf(u.firstCol + i, band, u, bins);
        // Columns of a pixel or so (overview, zoomed out) keep their full height: a slope would only blunt the peaks.
        float3 nextAmps = amps;
        if (vid & 1) {
            if (blended) { nextAmps = blendAmps(u.firstCol + i + 1, u, bins); }
            float next = blended ? blendHalf(nextAmps, u) : waveHalf(u.firstCol + i + 1, band, u, bins);
            h = mix(h, min(h, next), saturate((u.colPx - 1.5) / 0.75));
            if (nextAmps.x < 0.0) { nextAmps = amps; }
        }
        // [wavehalf] An overview shows the top half alone, twice as tall, standing on its bottom edge: `dy` is then the
        // height above that edge and `h` the column's whole height (the fragment's outline works on either).
        bool rise = u.rise > 0.5;   // (`half` is a type in Metal)
        if (rise) { h *= 2.0; }
        float mid = rise ? u.top + u.height : u.top + u.height * 0.5;
        float dy = rise ? ((vid & 2) ? 0.0 : -(h + 1.0)) : (h + 1.0) * ((vid & 2) ? 1.0 : -1.0);
        float left = u.x0 + float(i) * u.colPx;
        float x = (vid & 1) ? left + u.colPx + 0.5 : left - 0.5;
        WOut o;
        o.pos = float4(x / u.size.x * 2.0 - 1.0, 1.0 - (mid + dy) / u.size.y * 2.0, 0, 1);
        // Blended: the colour runs smoothly from a column into the next.
        o.color = blended ? blendMix((vid & 1) ? nextAmps : amps, u) : u.look > 0.5 ? blueColor[band] : bandColor[band];
        o.dy = dy;
        o.h = h;
        o.left = left;
        o.playheadX = u.playheadX;
        o.played = !blended && band == 2 ? u.dim * 0.6 : u.dim;
        return o;
    }

    fragment float4 waveFragment(WOut in [[stage_in]]) {
        float slope = dfdx(in.h);
        float a = saturate((in.h - abs(in.dy)) / sqrt(1.0 + slope * slope) + 0.5) * saturate(in.pos.x + 0.5 - in.left);
        return float4(in.color * mix(in.played, 1.0, saturate(in.pos.x - in.playheadX + 0.5)), a);
    }

    struct Rect { float4 r; float4 color; float4 uv; float4 k; };
    struct RU { float2 size; float aa; float pad; };
    struct ROut { float4 pos [[position]]; float4 color; float2 uv; float2 local; float kind; float4 dash; float2 edge [[flat]]; };

    vertex ROut rectVertex(uint vid [[vertex_id]], uint iid [[instance_id]],
                           constant RU& u [[buffer(0)]], const device Rect* rects [[buffer(1)]]) {
        Rect R = rects[iid];
        float2 l = float2((vid & 1) ? 1.0 : 0.0, (vid & 2) ? 1.0 : 0.0);
        // [swcpu] Solid rectangles in the scrolling lane: half a pixel wider each side, their x coverage in the fragment.
        bool soft = u.aa > 0.5 && R.k.x < 0.5;
        float x = soft ? mix(R.r.x - 0.5, R.r.z + 0.5, l.x) : mix(R.r.x, R.r.z, l.x);
        float y = mix(R.r.y, R.r.w, l.y);
        ROut o;
        o.pos = float4(x / u.size.x * 2.0 - 1.0, 1.0 - y / u.size.y * 2.0, 0, 1);
        o.color = R.color;
        o.uv = float2(mix(R.uv.x, R.uv.z, l.x), mix(R.uv.y, R.uv.w, l.y));
        o.local = l;
        o.kind = R.k.x;
        o.dash = R.uv;
        o.edge = soft ? float2(R.r.x, R.r.z) : float2(-1e9, 1e9);
        return o;
    }

    fragment float4 rectFragment(ROut in [[stage_in]], texture2d<float> atlas [[texture(0)]], sampler s [[sampler(0)]]) {
        float4 c = in.color;
        if (in.kind > 0.5 && in.kind < 1.5) {          // atlas glyph
            c.a *= atlas.sample(s, in.uv).r;
        } else if (in.kind > 1.5 && in.kind < 2.5) {   // triangle pointing down
            float w = 1.0 - in.local.y;
            float e = w - abs(in.local.x - 0.5) * 2.0;
            c.a *= saturate(e / max(length(float2(dfdx(e), dfdy(e))), 1e-5) + 0.5);
        } else if (in.kind > 2.5 && in.kind < 3.5) {   // triangle pointing up
            float w = in.local.y;
            float e = w - abs(in.local.x - 0.5) * 2.0;
            c.a *= saturate(e / max(length(float2(dfdx(e), dfdy(e))), 1e-5) + 0.5);
        } else if (in.kind > 3.5) {                     // [vocals] dashed along x (4) / y (5): period, x0, y0 in r.uv
            float p = max(in.dash.x, 2.0);
            float v = in.kind < 4.5 ? in.pos.x - in.dash.y : in.pos.y - in.dash.z;
            if (fmod(v, p) > p * 0.5) discard_fragment();
        } else if (in.kind < 0.5) {
            c.a *= saturate(min(in.pos.x + 0.5, in.edge.y) - max(in.pos.x - 0.5, in.edge.x));
        }
        return c;
    }
    """
}

/// Matches `Rect` in the shader (64 bytes). kind: 0 solid, 1 atlas glyph, 2 triangle down, 3 triangle up,
/// 4 / 5 dashed along x / y: `uv` = (period px, phase x, phase y, 0) ([vocals]).
struct PerformGPURect {
    var r: SIMD4<Float>
    var color: SIMD4<Float>
    var uv: SIMD4<Float> = .zero
    var k: SIMD4<Float> = .zero
    init(_ r: SIMD4<Float>, _ color: SIMD4<Float>, kind: Float = 0, uv: SIMD4<Float> = .zero) {
        self.r = r; self.color = color; self.uv = uv; k = SIMD4(kind, 0, 0, 0)
    }
}

/// Matches `WaveU`.
struct PerformWaveUniforms {
    var size: SIMD2<Float>
    var x0: Float
    var colPx: Float
    var binsPerCol: Int32
    var firstCol: Int32
    var cols: Int32
    var binCount: Int32
    var playheadX: Float
    var dim: Float
    var gain: Float
    var top: Float
    var height: Float
    var look: Float
    var half: Float
}

extension SIMD4 where Scalar == Float {
    /// sRGB hex → linear-ish RGBA for the bgra8Unorm drawable (no conversion: matches the rest of the UI).
    init(hex: UInt32, alpha: Float = 1) {
        self.init(Float((hex >> 16) & 0xFF) / 255, Float((hex >> 8) & 0xFF) / 255, Float(hex & 0xFF) / 255, alpha)
    }
    func alpha(_ a: Float) -> SIMD4<Float> { SIMD4(x, y, z, a) }
}

enum PerformColors {
    static let deck: [UInt32] = [0x7CC8FF, 0x6FFFE0, 0xA48BFF, 0xFFB86B, 0xFF8FC7, 0xC4F25C]
    /// Rekordbox default Colorful hot-cue palette (A–H): Pink, Sky Blue, Lime, Purple, Green, Orange, Cyan, Yellow.
    static let pads: [UInt32] = [0xE6487E, 0x32A6EA, 0x8ED628, 0x9E60EA, 0x32C458, 0xEB7C2A, 0x28C4C4, 0xE8C828]
    static let cue: UInt32 = 0xFFD84D
    static let bg: UInt32 = 0x0E0E10
    static let lane: UInt32 = 0x050A18
}
