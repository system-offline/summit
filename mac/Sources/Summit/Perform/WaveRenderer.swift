import AppKit
import CoreText
import Metal
import PerformEngine
import QuartzCore

/// Shared Metal state for the Perform waveforms: device, queue, two pipelines (instanced waveform columns computed on
/// the GPU straight from the engine's bin bytes; instanced rectangles for grid / markers / playhead / digits) and a
/// small digit atlas for hot-cue flags. Shaders are compiled once from source (no offline compiler without Xcode).
final class PerformWaveRenderer: @unchecked Sendable {
    /// All waveform drawing happens here, off the main thread (bins cache is only touched on this queue).
    static let queue = DispatchQueue(label: "perform.waveforms", qos: .userInteractive)
    static let shared: PerformWaveRenderer? = PerformWaveRenderer()

    let device: MTLDevice
    let queue: MTLCommandQueue
    let wavePipeline: MTLRenderPipelineState
    let rectPipeline: MTLRenderPipelineState
    let atlas: MTLTexture
    let sampler: MTLSamplerState
    static let pixelFormat = MTLPixelFormat.bgra8Unorm
    /// Bytes per uploaded waveform, keyed by (deck, load generation) so each track uploads once.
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

    /// The GPU copy of a deck's waveform (uploaded once per load).
    func binsBuffer(deck: Int, gen: UInt64, waveform: Waveform?) -> (buffer: MTLBuffer, count: Int, bps: Double)? {
        guard let w = waveform, w.binCount > 0 else { bins[deck] = nil; return nil }
        if let b = bins[deck], b.gen == gen { return (b.buffer, b.count, b.bps) }
        let buf = w.withUnsafeBins { p in device.makeBuffer(bytes: p.baseAddress!, length: p.count, options: .storageModeShared) }
        guard let buf else { return nil }
        bins[deck] = (gen, buf, w.binCount, Double(w.binsPerSecond))
        return (buf, w.binCount, Double(w.binsPerSecond))
    }

    // MARK: digit atlas ("1"…"8", "C" for the cue point)

    static let atlasCells = 9
    static let atlasCell = 48

    static func atlasUV(_ cell: Int) -> SIMD4<Float> {
        let w = Float(1) / Float(atlasCells)
        return SIMD4(Float(cell) * w, 0, Float(cell + 1) * w, 1)
    }

    private static func makeAtlas(_ device: MTLDevice) -> MTLTexture? {
        let cell = atlasCell, n = atlasCells
        let w = cell * n, h = cell
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
                                  space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return nil }
        ctx.setFillColor(gray: 0, alpha: 1)
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        let font = CTFontCreateWithName("HelveticaNeue-Bold" as CFString, CGFloat(cell) * 0.78, nil)
        let labels = ["1", "2", "3", "4", "5", "6", "7", "8", "C"]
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

    static let shaderSource = """
    #include <metal_stdlib>
    using namespace metal;

    struct WaveU {
        float2 size;      // drawable px
        float tStart;     // seconds at x = 0
        float secPerPx;
        float colDur;     // seconds per column
        int firstCol;
        int cols;
        float bps;
        int binCount;
        float playhead;
        float dim;        // brightness of the played part
        float gain;
        float top;        // lane top px
        float height;     // lane height px
    };

    struct WOut { float4 pos [[position]]; float4 color; };

    constant float3 bandColor[3] = { float3(0.184, 0.482, 1.0), float3(0.486, 0.784, 1.0), float3(0.949, 0.984, 1.0) };
    constant float bandScale[3] = { 1.0, 0.78, 0.55 };

    vertex WOut waveVertex(uint vid [[vertex_id]], uint iid [[instance_id]],
                           constant WaveU& u [[buffer(0)]], const device uchar* bins [[buffer(1)]]) {
        uint band = iid / uint(u.cols);
        uint col = iid % uint(u.cols);
        int k = u.firstCol + int(col);
        float t0 = float(k) * u.colDur;
        float t1 = t0 + u.colDur;
        int b0 = int(floor(t0 * u.bps));
        int b1 = max(b0 + 1, int(floor(t1 * u.bps)));
        b0 = clamp(b0, 0, u.binCount);
        b1 = clamp(b1, 0, u.binCount);
        int n = b1 - b0;
        int step = max(1, n / 192);
        float a = 0.0;
        for (int b = b0; b < b1; b += step) { a = max(a, float(bins[b * 3 + int(band)])); }
        a = a / 255.0;
        a = pow(a, 0.85) * bandScale[band] * u.gain;
        float x0 = (t0 - u.tStart) / u.secPerPx;
        float x1 = (t1 - u.tStart) / u.secPerPx;
        float mid = u.top + u.height * 0.5;
        float h = max(a * u.height * 0.5, n > 0 ? 0.5 : 0.0);
        float x = (vid & 1) ? x1 : x0;
        float y = (vid & 2) ? mid + h : mid - h;
        WOut o;
        o.pos = float4(x / u.size.x * 2.0 - 1.0, 1.0 - y / u.size.y * 2.0, 0, 1);
        float3 c = bandColor[band];
        float played = t1 <= u.playhead ? (band == 2 ? u.dim * 0.6 : u.dim) : 1.0;
        o.color = float4(c * played, 1.0);
        return o;
    }

    fragment float4 waveFragment(WOut in [[stage_in]]) { return in.color; }

    struct Rect { float4 r; float4 color; float4 uv; float4 k; };
    struct RU { float2 size; };
    struct ROut { float4 pos [[position]]; float4 color; float2 uv; float2 local; float kind; float4 dash; };

    vertex ROut rectVertex(uint vid [[vertex_id]], uint iid [[instance_id]],
                           constant RU& u [[buffer(0)]], const device Rect* rects [[buffer(1)]]) {
        Rect R = rects[iid];
        float2 l = float2((vid & 1) ? 1.0 : 0.0, (vid & 2) ? 1.0 : 0.0);
        float x = mix(R.r.x, R.r.z, l.x);
        float y = mix(R.r.y, R.r.w, l.y);
        ROut o;
        o.pos = float4(x / u.size.x * 2.0 - 1.0, 1.0 - y / u.size.y * 2.0, 0, 1);
        o.color = R.color;
        o.uv = float2(mix(R.uv.x, R.uv.z, l.x), mix(R.uv.y, R.uv.w, l.y));
        o.local = l;
        o.kind = R.k.x;
        o.dash = R.uv;
        return o;
    }

    fragment float4 rectFragment(ROut in [[stage_in]], texture2d<float> atlas [[texture(0)]], sampler s [[sampler(0)]]) {
        float4 c = in.color;
        if (in.kind > 0.5 && in.kind < 1.5) {          // atlas glyph
            c.a *= atlas.sample(s, in.uv).r;
        } else if (in.kind > 1.5 && in.kind < 2.5) {   // triangle pointing down
            float w = 1.0 - in.local.y;
            if (abs(in.local.x - 0.5) * 2.0 > w) discard_fragment();
        } else if (in.kind > 2.5 && in.kind < 3.5) {   // triangle pointing up
            float w = in.local.y;
            if (abs(in.local.x - 0.5) * 2.0 > w) discard_fragment();
        } else if (in.kind > 3.5) {                     // [vocals] dashed along x (4) / y (5): period, x0, y0 in r.uv
            float p = max(in.dash.x, 2.0);
            float v = in.kind < 4.5 ? in.pos.x - in.dash.y : in.pos.y - in.dash.z;
            if (fmod(v, p) > p * 0.5) discard_fragment();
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
    var tStart: Float
    var secPerPx: Float
    var colDur: Float
    var firstCol: Int32
    var cols: Int32
    var bps: Float
    var binCount: Int32
    var playhead: Float
    var dim: Float
    var gain: Float
    var top: Float
    var height: Float
}

extension SIMD4 where Scalar == Float {
    /// sRGB hex → linear-ish RGBA for the bgra8Unorm drawable (no conversion: matches the rest of the UI).
    init(hex: UInt32, alpha: Float = 1) {
        self.init(Float((hex >> 16) & 0xFF) / 255, Float((hex >> 8) & 0xFF) / 255, Float(hex & 0xFF) / 255, alpha)
    }
    func alpha(_ a: Float) -> SIMD4<Float> { SIMD4(x, y, z, a) }
}

enum PerformColors {
    static let deck: [UInt32] = [0x7CC8FF, 0x6FFFE0, 0xA48BFF, 0xFFB86B]
    static let pads: [UInt32] = [0x2F7BFF, 0x6FFFE0, 0x7CC8FF, 0xA48BFF, 0xD8F6FF, 0x38B6FF, 0x3DFFC0, 0x7A7DFF]
    static let cue: UInt32 = 0xFFD84D
    static let bg: UInt32 = 0x03060F
    static let lane: UInt32 = 0x050A18
}
