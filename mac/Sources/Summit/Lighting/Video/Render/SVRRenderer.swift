import CoreMedia
import CoreVideo
import CryptoKit
import Foundation
import Metal
import QuartzCore
import simd

/// Offline, deterministic, film-quality renderer for a light show (perform/video/RENDER.md).
///
///     let r = try SVRRenderer(source: show, edl: edl, settings: .preset(.p1080, fps: 120))
///     let pb = try r.renderFrame(index: 0)          // CVPixelBuffer, IOSurface-backed, GPU finished
///     for f in r.frames(in: 0..<r.frameCount) { encoder.append(f.pixelBuffer, f.time) }
///
/// A frame depends only on (source, EDL, settings, index): no wall clock, no history. Use from one thread at a time.
final class SVRRenderer {
    let source: SVRLightSource
    let edl: SVREDL
    let settings: SVRSettings
    let device: MTLDevice
    private let queue: MTLCommandQueue

    struct Stats: Sendable {
        var frames = 0
        /// Wall seconds inside `renderFrame`.
        var seconds = 0.0
        var gpuSeconds = 0.0
        /// Wall seconds spent on the CPU preparing a frame's GPU work (the rest of `seconds` is waiting for the GPU).
        var cpuSeconds = 0.0
        var peakGPUBytes = 0
        var framesPerSecond: Double { seconds > 0 ? Double(frames) / seconds : 0 }
    }
    private(set) var stats = Stats()
    /// Per-pass GPU seconds, filled while `profiling` is on (each pass then runs in its own command buffer and is
    /// waited for, so frames are slower; the picture is the same).
    var profiling = false
    private(set) var passSeconds: [String: Double] = [:]
    /// Lights (beam sources) in the last sub-frame encoded.
    private(set) var lastLightCount = 0
    private var stage = ""
    func resetProfile() { passSeconds = [:] }

    /// Start pass `name`. When profiling, the previous pass is committed and timed on its own.
    private func mark(_ name: String, _ cb: inout MTLCommandBuffer) {
        guard profiling else { return }
        cb.commit()
        cb.waitUntilCompleted()
        if !stage.isEmpty { passSeconds[stage, default: 0] += max(0, cb.gpuEndTime - cb.gpuStartTime) }
        stage = name
        if let n = queue.makeCommandBuffer() { cb = n }
    }
    let strobeGuard: SVRStrobeGuard

    struct Frame {
        let index: Int
        /// Presentation time: index / fps.
        let time: CMTime
        let pixelBuffer: CVPixelBuffer
    }

    // MARK: GPU layouts (match SVRShaders)

    struct Uniforms {
        var viewProj: simd_float4x4
        var invViewProj: simd_float4x4
        var eye: SIMD4<Float>
        var realEye: SIMD4<Float>
        var params: SIMD4<Float>
        var viewport: SIMD4<Float>
        var lens: SIMD4<Float>
        var lens2: SIMD4<Float>
        var ambient: SIMD4<Float>
        var camRight: SIMD4<Float>
        var camUp: SIMD4<Float>
        var camFwd: SIMD4<Float>
    }

    struct Post {
        var a: SIMD4<Float>, b: SIMD4<Float>, c: SIMD4<Float>, d: SIMD4<Float>
    }

    typealias GPULight = VizRenderer.GPULight
    typealias GPUSprite = VizRenderer.GPUSprite

    static let hdr = MTLPixelFormat.rgba16Float
    static let maxLights = 128
    static let bloomLevels = 7
    /// Scene-referred values → the tonemapper's mid-grey (set by eye against the reference board).
    static let baseExposure: Float = 5

    // pipelines
    private let geoPipe, geoReflPipe: MTLRenderPipelineState
    private let volPipe, combinePipe, tilePipe, spreadPipe, dofPipe, flarePipe: MTLRenderPipelineState
    private let prefilterPipe, downPipe, upPipe, lumaPipe, chromaPipe: MTLRenderPipelineState
    private let compositePipe: MTLRenderPipelineState
    private let depthState: MTLDepthStencilState

    // scene
    private let scene: VizScene
    private let frame: VizFrame
    private let vbuf: MTLBuffer, ibuf: MTLBuffer
    private let noise: MTLTexture

    // targets (lazy)
    private struct Targets {
        var msaaColor, msaaDepth, hdr, depth: MTLTexture
        var vol, volT: MTLTexture
        var reflColor, reflDepth, reflVol, reflVolT, refl: MTLTexture
        var sceneTex, tiles, tiles2, accum: MTLTexture
        var bloom: [MTLTexture]
        var display: MTLTexture?
    }
    private var targets: Targets?
    private struct Slot {
        let uniforms, reflUniforms, objects, lights, emissive, sprites: MTLBuffer
    }
    private var slots: [Slot] = []
    private var pool: CVPixelBufferPool?
    private var cache: CVMetalTextureCache?

    private static let libLock = NSLock()
    nonisolated(unsafe) private static var cachedLibrary: MTLLibrary?

    // MARK: - init

    init(source: SVRLightSource, edl: SVREDL, settings: SVRSettings, device: MTLDevice? = MTLCreateSystemDefaultDevice()) throws {
        guard let device, let q = device.makeCommandQueue() else { throw SVRError.noMetal }
        guard settings.width >= 16, settings.height >= 16, settings.width % 2 == 0, settings.height % 2 == 0, settings.fps > 0 else {
            throw SVRError.buffer("size must be even and at least 16 × 16, fps > 0")
        }
        self.source = source
        self.edl = edl
        self.settings = settings
        self.device = device
        queue = q
        queue.label = "summit.video.render"

        let lib: MTLLibrary
        do { lib = try Self.library(device) } catch { throw SVRError.shader("\(error)") }
        func fn(_ n: String) throws -> MTLFunction {
            guard let f = lib.makeFunction(name: n) else { throw SVRError.shader("missing \(n)") }
            return f
        }
        func pipe(_ v: String, _ f: String, _ formats: [MTLPixelFormat], samples: Int = 1, depth: Bool = false, additive: Bool = false) throws -> MTLRenderPipelineState {
            let d = MTLRenderPipelineDescriptor()
            d.label = f
            d.vertexFunction = try fn(v); d.fragmentFunction = try fn(f)
            d.rasterSampleCount = samples
            for (i, fm) in formats.enumerated() { d.colorAttachments[i].pixelFormat = fm }
            if additive {
                let a = d.colorAttachments[0]!
                a.isBlendingEnabled = true
                a.rgbBlendOperation = .add; a.alphaBlendOperation = .add
                a.sourceRGBBlendFactor = .one; a.destinationRGBBlendFactor = .one
                a.sourceAlphaBlendFactor = .zero; a.destinationAlphaBlendFactor = .one
            }
            if depth { d.depthAttachmentPixelFormat = .depth32Float }
            do { return try device.makeRenderPipelineState(descriptor: d) } catch { throw SVRError.shader("\(f): \(error)") }
        }
        let H = Self.hdr
        geoPipe = try pipe("filmGeoVert", "filmGeoFrag", [H], samples: 4, depth: true)
        geoReflPipe = try pipe("filmGeoVert", "filmGeoFrag", [H], depth: true)
        volPipe = try pipe("fullVert", "filmVolFrag", [H, .r32Float])
        combinePipe = try pipe("fullVert", "filmCombine", [H])
        tilePipe = try pipe("fullVert", "filmCocTile", [.r16Float])
        spreadPipe = try pipe("fullVert", "filmCocSpread", [.r16Float])
        dofPipe = try pipe("fullVert", "filmDof", [H], additive: true)
        flarePipe = try pipe("filmFlareVert", "filmFlareFrag", [H], additive: true)
        prefilterPipe = try pipe("fullVert", "filmBloomPrefilter", [H])
        downPipe = try pipe("fullVert", "bloomDown", [H])
        upPipe = try pipe("fullVert", "bloomUp", [H], additive: true)
        lumaPipe = try pipe("fullVert", "filmToLuma", [.r16Unorm])
        chromaPipe = try pipe("fullVert", "filmToChroma", [.rg16Unorm])
        let outFormat: MTLPixelFormat = switch settings.pixelFormat {
        case .bgra8: .bgra8Unorm
        case .rgb10: .bgr10a2Unorm
        case .yuv420_10, .yuv422_10: H
        }
        compositePipe = try pipe("fullVert", "filmComposite", [outFormat])
        let ds = MTLDepthStencilDescriptor()
        ds.depthCompareFunction = .less; ds.isDepthWriteEnabled = true
        depthState = device.makeDepthStencilState(descriptor: ds)!

        let venue = source.venue
        var sc = VizScene(venue: venue)
        Self.dressRoom(&sc)
        scene = sc
        frame = VizFrame(venue: venue)
        guard let vb = scene.vertices.withUnsafeBytes({ device.makeBuffer(bytes: $0.baseAddress!, length: max($0.count, 32)) }),
              let ib = scene.indices.withUnsafeBytes({ device.makeBuffer(bytes: $0.baseAddress!, length: max($0.count, 4)) }),
              let nz = Self.makeNoise(device) else { throw SVRError.buffer("scene buffers") }
        vbuf = vb; ibuf = ib; noise = nz
        let src = edl.sourceRange
        strobeGuard = SVRStrobeGuard(source: source, range: max(0, src.lowerBound / 1000)...max(src.upperBound / 1000, src.lowerBound / 1000 + 0.1),
                                     capHz: settings.effectiveStrobeCap, safe: settings.photosensitiveSafe)
    }

    /// Film-only set dressing on top of the visualizer's room: the wall behind the audience (the live view leaves
    /// it open) so reverse angles have a room to look into.
    private static func dressRoom(_ sc: inout VizScene) {
        let W = VizScene.roomHalfWidth, F = VizScene.frontEdge, H = VizScene.ceiling
        let n = SIMD3<Float>(0, 0, -1)
        let base = UInt32(sc.vertices.count)
        for p in [SIMD3(W, 0, F), SIMD3(-W, 0, F), SIMD3(-W, H, F), SIMD3(W, H, F)] {
            sc.vertices.append(VizVertex(px: p.x, py: p.y, pz: p.z, nx: n.x, ny: n.y, nz: n.z, obj: 0, mat: VizMat.wall.rawValue, emit: -1))
        }
        sc.indices += [base, base + 1, base + 2, base, base + 2, base + 3]
    }

    private static func library(_ device: MTLDevice) throws -> MTLLibrary {
        libLock.lock(); defer { libLock.unlock() }
        if let l = cachedLibrary, l.device === device { return l }
        let o = MTLCompileOptions()
        // Precise maths: the same frame must come out bit-identical run to run.
        if #available(macOS 15.0, *) { o.mathMode = .safe } else { o.fastMathEnabled = false }
        let l = try device.makeLibrary(source: SVRShaders.source, options: o)
        cachedLibrary = l
        return l
    }

    var frameCount: Int { max(1, Int((edl.duration * Double(settings.fps)).rounded(.down))) }

    /// Bytes of GPU memory this process holds on the device right now.
    var gpuBytes: Int { device.currentAllocatedSize }

    /// Drop every render target and the pixel-buffer pool. The next `renderFrame` rebuilds them.
    func releaseResources() {
        targets = nil
        slots = []
        pool = nil
        if let cache { CVMetalTextureCacheFlush(cache, 0) }
        cache = nil
    }

    // MARK: - resources

    private func tex(_ f: MTLPixelFormat, _ w: Int, _ h: Int, samples: Int = 1, memoryless: Bool = false, mips: Bool = false,
                     usage: MTLTextureUsage = [.renderTarget, .shaderRead]) throws -> MTLTexture {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: f, width: max(w, 1), height: max(h, 1), mipmapped: mips)
        d.usage = usage
        if samples > 1 { d.textureType = .type2DMultisample; d.sampleCount = samples }
        d.storageMode = memoryless ? .memoryless : .private
        guard let t = device.makeTexture(descriptor: d) else { throw SVRError.buffer("texture \(w)×\(h)") }
        return t
    }

    private func ensureTargets() throws -> Targets {
        if let t = targets { return t }
        let w = settings.width, h = settings.height
        let H = Self.hdr
        let hw = (w + 1) / 2, hh = (h + 1) / 2
        let qw = (hw + 1) / 2, qh = (hh + 1) / 2
        let tw = (w + 15) / 16, th = (h + 15) / 16
        let vd = settings.volumeDownscale >= 4 ? 4 : 2
        let rd = settings.reflectionHazeDownscale >= 8 ? 2 : 1
        let t = Targets(
            msaaColor: try tex(H, w, h, samples: 4, memoryless: true, usage: .renderTarget),
            msaaDepth: try tex(.depth32Float, w, h, samples: 4, memoryless: true, usage: .renderTarget),
            hdr: try tex(H, w, h), depth: try tex(.depth32Float, w, h),
            vol: try tex(H, max(1, (w + vd - 1) / vd), max(1, (h + vd - 1) / vd)), volT: try tex(.r32Float, max(1, (w + vd - 1) / vd), max(1, (h + vd - 1) / vd)),
            reflColor: try tex(H, hw, hh), reflDepth: try tex(.depth32Float, hw, hh),
            reflVol: try tex(H, max(1, qw / rd), max(1, qh / rd)), reflVolT: try tex(.r32Float, max(1, qw / rd), max(1, qh / rd)),
            refl: try tex(H, hw, hh, mips: true),
            sceneTex: try tex(H, w, h), tiles: try tex(.r16Float, tw, th), tiles2: try tex(.r16Float, tw, th),
            accum: try tex(H, w, h),
            bloom: try (0..<Self.bloomLevels).map { k in try tex(H, max(1, w >> (k + 1)), max(1, h >> (k + 1))) },
            display: settings.pixelFormat.isYUV ? try tex(H, w, h) : nil)
        targets = t
        return t
    }

    private func ensureSlots(_ n: Int) throws {
        guard slots.count < n else { return }
        func buf(_ len: Int) throws -> MTLBuffer {
            guard let b = device.makeBuffer(length: max(len, 16), options: .storageModeShared) else { throw SVRError.buffer("buffer") }
            return b
        }
        while slots.count < n {
            slots.append(Slot(uniforms: try buf(MemoryLayout<Uniforms>.stride), reflUniforms: try buf(MemoryLayout<Uniforms>.stride),
                              objects: try buf(scene.objects.count * 64), lights: try buf(Self.maxLights * MemoryLayout<GPULight>.stride),
                              emissive: try buf(scene.emitters.count * 16), sprites: try buf(Self.maxLights * MemoryLayout<GPUSprite>.stride)))
        }
    }

    private func ensurePool() throws -> (CVPixelBufferPool, CVMetalTextureCache) {
        if let pool, let cache { return (pool, cache) }
        let attrs: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: settings.pixelFormat.cvFormat,
            kCVPixelBufferWidthKey: settings.width,
            kCVPixelBufferHeightKey: settings.height,
            kCVPixelBufferMetalCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary,
        ]
        var p: CVPixelBufferPool?
        CVPixelBufferPoolCreate(kCFAllocatorDefault, [kCVPixelBufferPoolMinimumBufferCountKey: 3] as CFDictionary, attrs as CFDictionary, &p)
        var c: CVMetalTextureCache?
        CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, device, nil, &c)
        guard let p, let c else { throw SVRError.buffer("pool") }
        pool = p; cache = c
        return (p, c)
    }

    /// Tileable 64³ fractal value noise for the haze and the floor (built once).
    private static func makeNoise(_ device: MTLDevice) -> MTLTexture? {
        let n = 64
        func hash(_ x: Int, _ y: Int, _ z: Int, _ p: Int) -> Float {
            var h = UInt32(truncatingIfNeeded: ((x % p + p) % p) &* 73856093 ^ ((y % p + p) % p) &* 19349663 ^ ((z % p + p) % p) &* 83492791)
            h = (h ^ (h >> 13)) &* 1274126177
            h ^= h >> 16
            return Float(h & 0xFFFF) / 65535
        }
        func vnoise(_ x: Float, _ y: Float, _ z: Float, _ p: Int) -> Float {
            let xi = Int(floor(x)), yi = Int(floor(y)), zi = Int(floor(z))
            var fx = x - floor(x), fy = y - floor(y), fz = z - floor(z)
            fx = fx * fx * (3 - 2 * fx); fy = fy * fy * (3 - 2 * fy); fz = fz * fz * (3 - 2 * fz)
            func l(_ a: Float, _ b: Float, _ t: Float) -> Float { a + (b - a) * t }
            let c000 = hash(xi, yi, zi, p), c100 = hash(xi + 1, yi, zi, p), c010 = hash(xi, yi + 1, zi, p), c110 = hash(xi + 1, yi + 1, zi, p)
            let c001 = hash(xi, yi, zi + 1, p), c101 = hash(xi + 1, yi, zi + 1, p), c011 = hash(xi, yi + 1, zi + 1, p), c111 = hash(xi + 1, yi + 1, zi + 1, p)
            return l(l(l(c000, c100, fx), l(c010, c110, fx), fy), l(l(c001, c101, fx), l(c011, c111, fx), fy), fz)
        }
        var bytes = [UInt8](repeating: 0, count: n * n * n)
        for z in 0..<n {
            for y in 0..<n {
                for x in 0..<n {
                    var v: Float = 0, a: Float = 0.55, f: Float = 4 / Float(n), p = 4
                    for _ in 0..<4 {
                        v += a * vnoise(Float(x) * f, Float(y) * f, Float(z) * f, p)
                        a *= 0.5; f *= 2; p *= 2
                    }
                    bytes[(z * n + y) * n + x] = UInt8(max(0, min(255, (v / 1.03) * 255)))
                }
            }
        }
        let d = MTLTextureDescriptor()
        d.textureType = .type3D; d.pixelFormat = .r8Unorm; d.width = n; d.height = n; d.depth = n
        d.usage = .shaderRead; d.storageMode = .shared
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        t.replace(region: MTLRegionMake3D(0, 0, 0, n, n, n), mipmapLevel: 0, slice: 0, withBytes: bytes, bytesPerRow: n, bytesPerImage: n * n)
        return t
    }

    // MARK: - API

    /// Render the frame nearest to program time `t` (seconds into the film).
    func renderFrame(at t: Double) throws -> CVPixelBuffer {
        try renderFrame(index: Int((t * Double(settings.fps)).rounded()))
    }

    /// Render frame `index` (program time index / fps). Synchronous: the buffer is complete on return.
    func renderFrame(index: Int) throws -> CVPixelBuffer {
        let wall0 = CACurrentMediaTime()
        let T = try ensureTargets()
        let (pool, cache) = try ensurePool()
        let N = max(1, settings.temporalSamples)
        try ensureSlots(2 * N)
        let fps = Double(settings.fps)
        let t = Double(index) / fps
        let plan = edl.plan(atMs: t * 1000, frameMs: 1000 / fps)
        var layers: [(shot: Int, weight: Float)] = [(plan.shot, 1)]
        if let o = plan.over, o.mix > 0.002 {
            if o.mix > 0.998 { layers = [(o.shot, 1)] } else { layers = [(plan.shot, 1 - o.mix), (o.shot, o.mix)] }
        }
        let shutter = min(max(settings.shutterAngle, 0), 360) / 360 / fps
        var gpu = 0.0
        var last: MTLCommandBuffer?
        var buffers: [MTLCommandBuffer] = []
        var first = true
        var exposureEV: Float = 0
        for (li, layer) in layers.enumerated() {
            let look = edl.look(shot: layer.shot)
            exposureEV += (look.exposure ?? 0) * layer.weight
            for s in 0..<N {
                // program time of this sub-frame → the camera; the lights are sampled at the matching time of the song
                let ts = t + (Double(s) + 0.5) / Double(N) * shutter
                let cam = edl.camera(shot: layer.shot, atMs: ts * 1000).state
                let showT = edl.showMs(shot: layer.shot, atMs: ts * 1000) / 1000
                guard var cb = queue.makeCommandBuffer() else { throw SVRError.buffer("command buffer") }
                cb = encodeSubframe(cb, T, slot: slots[li * N + s], cam: cam, look: look, time: ts, showTime: showT, sub: s, of: N,
                               seed: index &* N &+ s, weight: layer.weight / Float(N), clear: first)
                first = false
                cb.commit()
                buffers.append(cb)
                last = cb
            }
        }

        // output buffer
        var pbOut: CVPixelBuffer?
        CVPixelBufferPoolCreatePixelBuffer(kCFAllocatorDefault, pool, &pbOut)
        guard let pb = pbOut else { throw SVRError.buffer("pool is empty") }
        func plane(_ i: Int, _ f: MTLPixelFormat) throws -> (CVMetalTexture, MTLTexture) {
            let planar = CVPixelBufferIsPlanar(pb)
            let w = planar ? CVPixelBufferGetWidthOfPlane(pb, i) : CVPixelBufferGetWidth(pb)
            let h = planar ? CVPixelBufferGetHeightOfPlane(pb, i) : CVPixelBufferGetHeight(pb)
            var mt: CVMetalTexture?
            CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, cache, pb, nil, f, w, h, i, &mt)
            guard let mt, let t = CVMetalTextureGetTexture(mt) else { throw SVRError.buffer("metal texture for plane \(i)") }
            return (mt, t)
        }
        guard var cb = queue.makeCommandBuffer() else { throw SVRError.buffer("command buffer") }
        var keep: [CVMetalTexture] = []
        let outTex: MTLTexture
        if settings.pixelFormat.isYUV {
            outTex = T.display!
        } else {
            let (mt, t) = try plane(0, settings.pixelFormat == .bgra8 ? .bgra8Unorm : .bgr10a2Unorm)
            keep.append(mt); outTex = t
        }
        encodePost(&cb, T, into: outTex, plan: plan, exposureEV: exposureEV, frameIndex: index)
        mark("output", &cb)
        if settings.pixelFormat.isYUV {
            let (m0, y) = try plane(0, .r16Unorm), (m1, c) = try plane(1, .rg16Unorm)
            keep += [m0, m1]
            full(cb, y) { e in
                e.setRenderPipelineState(self.lumaPipe)
                e.setFragmentTexture(outTex, index: 0)
            }
            full(cb, c) { e in
                e.setRenderPipelineState(self.chromaPipe)
                e.setFragmentTexture(outTex, index: 0)
                var sub = SIMD2<Float>(2, self.settings.pixelFormat == .yuv420_10 ? 2 : 1)
                e.setFragmentBytes(&sub, length: 8, index: 0)
            }
        }
        mark("", &cb)
        cb.commit()
        stats.cpuSeconds += CACurrentMediaTime() - wall0
        cb.waitUntilCompleted()
        _ = last
        for b in buffers + [cb] {
            if let e = b.error { throw SVRError.buffer("GPU: \(e.localizedDescription)") }
            gpu += max(0, b.gpuEndTime - b.gpuStartTime)
        }
        withExtendedLifetime(keep) {}
        Self.tag(pb, yuv: settings.pixelFormat.isYUV)
        stats.frames += 1
        stats.gpuSeconds += gpu
        stats.seconds += CACurrentMediaTime() - wall0
        if stats.frames % 16 == 1 { stats.peakGPUBytes = max(stats.peakGPUBytes, device.currentAllocatedSize) }
        if stats.frames % 240 == 0 { CVMetalTextureCacheFlush(cache, 0) }
        return pb
    }

    /// Frames `range` in order, rendered lazily as the consumer pulls them. Stops at the first error (see `lastError`).
    func frames(in range: Range<Int>) -> AnySequence<Frame> {
        let fps = Int32(settings.fps)
        return AnySequence { () -> AnyIterator<Frame> in
            var i = range.lowerBound
            return AnyIterator {
                guard i < range.upperBound else { return nil }
                do {
                    let pb = try self.renderFrame(index: i)
                    defer { i += 1 }
                    return Frame(index: i, time: CMTime(value: CMTimeValue(i) * 100, timescale: fps * 100), pixelBuffer: pb)
                } catch {
                    self.lastError = error
                    return nil
                }
            }
        }
    }
    private(set) var lastError: Error?

    private static func tag(_ pb: CVPixelBuffer, yuv: Bool) {
        CVBufferSetAttachment(pb, kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2, .shouldPropagate)
        CVBufferSetAttachment(pb, kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_sRGB, .shouldPropagate)
        if yuv {
            CVBufferSetAttachment(pb, kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2, .shouldPropagate)
            CVBufferSetAttachment(pb, kCVImageBufferChromaLocationTopFieldKey, kCVImageBufferChromaLocation_Center, .shouldPropagate)
        }
    }

    /// SHA-256 of the buffer's visible pixels (row padding excluded), hex.
    static func frameHash(_ pb: CVPixelBuffer) -> String {
        CVPixelBufferLockBaseAddress(pb, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        var h = SHA256()
        let planes = CVPixelBufferIsPlanar(pb) ? CVPixelBufferGetPlaneCount(pb) : 1
        for p in 0..<planes {
            let planar = CVPixelBufferIsPlanar(pb)
            guard let base = planar ? CVPixelBufferGetBaseAddressOfPlane(pb, p) : CVPixelBufferGetBaseAddress(pb) else { continue }
            let w = planar ? CVPixelBufferGetWidthOfPlane(pb, p) : CVPixelBufferGetWidth(pb)
            let hgt = planar ? CVPixelBufferGetHeightOfPlane(pb, p) : CVPixelBufferGetHeight(pb)
            let stride = planar ? CVPixelBufferGetBytesPerRowOfPlane(pb, p) : CVPixelBufferGetBytesPerRow(pb)
            let bpp = planar ? (p == 0 ? 2 : 4) : 4
            for y in 0..<hgt {
                h.update(bufferPointer: UnsafeRawBufferPointer(start: base + y * stride, count: w * bpp))
            }
        }
        return h.finalize().map { String(format: "%02x", $0) }.joined()
    }

    // MARK: - one sub-frame

    private static func halton(_ i: Int, _ b: Int) -> Float {
        var f: Float = 1, r: Float = 0, k = i
        while k > 0 { f /= Float(b); r += f * Float(k % b); k /= b }
        return r
    }

    private func cellColor(_ lo: Int, _ hi: Int, fixture i: Int, base: SIMD3<Float>) -> SIMD3<Float> {
        let s = frame.cellStart[i]
        var acc = SIMD3<Float>(0, 0, 0), any = false
        for k in lo...max(lo, hi) where s + k < frame.cells.count {
            let c = frame.cells[s + k]
            if c.w > 0 { any = true }
            acc += SIMD3(c.x, c.y, c.z) * c.w
        }
        return any ? acc / Float(max(1, hi - lo + 1)) : base
    }

    private func full(_ cb: MTLCommandBuffer, _ tex: MTLTexture, level: Int = 0, load: MTLLoadAction = .dontCare, second: MTLTexture? = nil,
                      _ body: (MTLRenderCommandEncoder) -> Void) {
        let p = MTLRenderPassDescriptor()
        p.colorAttachments[0].texture = tex
        p.colorAttachments[0].level = level
        p.colorAttachments[0].loadAction = load
        p.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
        p.colorAttachments[0].storeAction = .store
        if let second {
            p.colorAttachments[1].texture = second
            p.colorAttachments[1].loadAction = .dontCare
            p.colorAttachments[1].storeAction = .store
        }
        guard let e = cb.makeRenderCommandEncoder(descriptor: p) else { return }
        body(e)
        e.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        e.endEncoding()
    }

    private func encodeSubframe(_ cb0: MTLCommandBuffer, _ T: Targets, slot: Slot, cam: SVRCameraState, look: SVREDL.Look,
                                time tp: Double, showTime ts: Double, sub: Int, of N: Int, seed: Int, weight: Float, clear: Bool) -> MTLCommandBuffer {
        var cb = cb0
        // lights at this instant of the show
        frame.reset()
        source.sample(at: ts, into: frame)
        strobeGuard.apply(to: frame, at: ts, programTime: tp)

        var objs = scene.objects
        for (i, h) in scene.heads where i < frame.states.count {
            let st = frame.states[i]
            let pan = simd_float4x4(simd_quatf(angle: st.pan * .pi / 180, axis: SIMD3(0, 1, 0)))
            let tilt = simd_float4x4(simd_quatf(angle: st.tilt * .pi / 180, axis: SIMD3(1, 0, 0)))
            objs[h.object] = objs[scene.fixtureObject[i]] * h.pivot * pan * tilt
        }
        _ = objs.withUnsafeBytes { memcpy(slot.objects.contents(), $0.baseAddress!, min($0.count, slot.objects.length)) }

        let lp = slot.lights.contents().bindMemory(to: GPULight.self, capacity: Self.maxLights)
        let sp = slot.sprites.contents().bindMemory(to: GPUSprite.self, capacity: Self.maxLights)
        var nl = 0, ns = 0
        var bounce = SIMD3<Float>(0, 0, 0)
        let kLight: Float = 7
        let ref = tan(Float(15) * .pi / 180)
        for sl in scene.lights where nl < Self.maxLights {
            let s = frame.states[sl.fixture]
            let c = cellColor(sl.cellLo, sl.cellHi, fixture: sl.fixture, base: VizRenderer.displayColor(s))
            let k = s.intensity
            if k <= 0.0005 || simd_reduce_max(c) <= 0.0005 { continue }
            let m = objs[sl.object]
            var ld = sl.localDir
            if sl.spin != 0 {
                let a = sl.spin * Float(ts.truncatingRemainder(dividingBy: 1000)) + sl.spinPhase
                ld = simd_float3x3(simd_quatf(angle: a, axis: SIMD3(0, 1, 0))) * ld
            }
            let wp = m * SIMD4(sl.localPos, 1)
            let wd = simd_normalize((m * SIMD4(ld, 0)).xyz)
            let half = s.zoom > 0 ? s.zoom * .pi / 360 : sl.halfAngle
            let gain = min(max(pow(ref / tan(half), 2), 0.25), 10)
            let col = c * k * kLight
            lp[nl] = GPULight(pos: SIMD4(wp.xyz, cos(half)), dir: SIMD4(wd, sl.haze), color: SIMD4(col, sl.surface), extra: SIMD4(gain, sl.soft, 0, 0))
            nl += 1
            bounce += col * sl.surface
            if sl.glow > 0, ns < Self.maxLights {
                sp[ns] = GPUSprite(pos: SIMD4(wp.xyz, cos(max(half, 0.12))), color: SIMD4(col, 0), dir: SIMD4(wd, 0))
                ns += 1
            }
        }
        lastLightCount = nl
        let ep = slot.emissive.contents().bindMemory(to: SIMD4<Float>.self, capacity: max(scene.emitters.count, 1))
        for (k, e) in scene.emitters.enumerated() {
            let s = frame.states[e.fixture]
            let c = cellColor(e.cell, e.cell, fixture: e.fixture, base: VizRenderer.displayColor(s))
            // a wedge's lens is a small, blinding source; a bar's long strip is far less intense per area
            // w: pitch of the LED lattice on the face (a strip's diodes sit closer than a wash light's)
            let bar = source.venue.fixtures[e.fixture].kind == "bar"
            let hot: Float = bar ? 9 : 70
            ep[k] = SIMD4(c * s.intensity * e.gain * hot, bar ? 0.0125 : 0.021)
            bounce += c * s.intensity * e.gain * 0.02
        }

        // camera
        let W = Float(settings.width), H = Float(settings.height)
        let aspect = W / H
        let jitter = N > 1 ? SIMD2(Self.halton(sub + 1, 2) - 0.5, Self.halton(sub + 1, 3) - 0.5) : SIMD2<Float>(0, 0)
        let view = cam.view()
        let proj = cam.projection(aspect: aspect, jitter: jitter, size: SIMD2(W, H))
        let vp = proj * view
        let b = cam.basis
        let hazeLevel = settings.haze * (look.haze ?? 1)
        let hazeDensity = hazeLevel * 0.06
        let maxCoc = W * 0.02
        // quarter-resolution haze: shift its sampling grid by a fraction of a cell each sub-frame (the same shifts
        // every frame), so the accumulated frame is sampled as densely as a finer grid
        var volJitter = SIMD2<Float>(0, 0)
        if settings.volumeDownscale >= 4, N > 1 {
            volJitter = SIMD2((Self.halton(sub + 1, 2) - 0.5) * 4 / W, (Self.halton(sub + 1, 3) - 0.5) * 4 / H)
        }
        let ambient = SIMD3<Float>(0.0008, 0.0009, 0.0014) + bounce * 0.00012
        var u = Uniforms(
            viewProj: vp, invViewProj: vp.inverse,
            eye: SIMD4(cam.pos, Float(tp.truncatingRemainder(dividingBy: 10000))),
            realEye: SIMD4(cam.pos, 0),
            params: SIMD4(hazeDensity, Float(nl), Float(seed % 64), Float(min(max(settings.dofTaps, 8), 64) + 256 * min(max(settings.hazeSteps, 4), 32))),
            viewport: SIMD4(W, H, 1 / W, 1 / H),
            lens: SIMD4(cam.focusDistance, cam.cocScale(width: W), maxCoc, Float(settings.apertureBlades)),
            lens2: SIMD4(Float(sub) * 2.39996323 * 0.37 + 0.4, (Float(sub) + 0.5) / Float(N), settings.depthOfField ? 1 : 0,
                         look.wetFloor ?? settings.wetFloor),
            ambient: SIMD4(ambient, hazeDensity * 0.3),
            camRight: SIMD4(b.r, volJitter.x),
            camUp: SIMD4(b.u, volJitter.y),
            camFwd: SIMD4(b.f, settings.flares))
        memcpy(slot.uniforms.contents(), &u, MemoryLayout<Uniforms>.stride)
        // the same camera mirrored in the floor
        let mirror = simd_float4x4(diagonal: SIMD4(1, -1, 1, 1))
        var ur = u
        ur.viewProj = vp * mirror
        ur.invViewProj = ur.viewProj.inverse
        ur.eye = SIMD4(cam.pos.x, -cam.pos.y, cam.pos.z, u.eye.w)
        ur.realEye.w = 1
        ur.lens2.z = 0
        ur.ambient.w = hazeDensity * 0.3
        ur.camRight.w = 0
        ur.camUp.w = 0
        ur.params.w = Float(min(max(settings.dofTaps, 8), 64) + 256 * min(max(settings.reflectionHazeSteps, 4), 32))
        memcpy(slot.reflUniforms.contents(), &ur, MemoryLayout<Uniforms>.stride)

        func drawScene(_ e: MTLRenderCommandEncoder, uniforms: MTLBuffer, reflection: Bool) {
            e.setDepthStencilState(depthState)
            e.setFrontFacing(reflection ? .clockwise : .counterClockwise)
            e.setCullMode(.back)
            e.setRenderPipelineState(reflection ? geoReflPipe : geoPipe)
            e.setVertexBuffer(vbuf, offset: 0, index: 0)
            e.setVertexBuffer(uniforms, offset: 0, index: 1)
            e.setVertexBuffer(slot.objects, offset: 0, index: 2)
            e.setFragmentBuffer(uniforms, offset: 0, index: 1)
            e.setFragmentBuffer(slot.lights, offset: 0, index: 3)
            e.setFragmentBuffer(slot.emissive, offset: 0, index: 4)
            e.setFragmentTexture(reflection ? nil : T.refl, index: 0)
            e.setFragmentTexture(noise, index: 1)
            e.drawIndexedPrimitives(type: .triangle, indexCount: scene.indices.count, indexType: .uint32, indexBuffer: ibuf, indexBufferOffset: 0)
        }
        func volume(_ color: MTLTexture, _ dist: MTLTexture, depth: MTLTexture, uniforms: MTLBuffer) {
            full(cb, color, second: dist) { e in
                e.setRenderPipelineState(volPipe)
                e.setFragmentBuffer(uniforms, offset: 0, index: 1)
                e.setFragmentBuffer(slot.lights, offset: 0, index: 3)
                e.setFragmentTexture(depth, index: 0)
                e.setFragmentTexture(noise, index: 1)
            }
        }
        func combine(_ out: MTLTexture, hdr: MTLTexture, depth: MTLTexture, vol: MTLTexture, volT: MTLTexture, uniforms: MTLBuffer) {
            full(cb, out) { e in
                e.setRenderPipelineState(combinePipe)
                e.setFragmentBuffer(uniforms, offset: 0, index: 1)
                e.setFragmentTexture(hdr, index: 0)
                e.setFragmentTexture(depth, index: 1)
                e.setFragmentTexture(vol, index: 2)
                e.setFragmentTexture(volT, index: 3)
            }
        }

        // 1. reflection (half resolution)
        // the floor blurs it, and one sub-frame to the next it barely changes: every sub-frame is not needed
        if sub % max(1, settings.reflectionStride) == 0 {
            mark("refl.geometry", &cb)
            let rp = MTLRenderPassDescriptor()
            rp.colorAttachments[0].texture = T.reflColor
            rp.colorAttachments[0].loadAction = .clear
            rp.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
            rp.colorAttachments[0].storeAction = .store
            rp.depthAttachment.texture = T.reflDepth
            rp.depthAttachment.loadAction = .clear
            rp.depthAttachment.clearDepth = 1
            rp.depthAttachment.storeAction = .store
            if let e = cb.makeRenderCommandEncoder(descriptor: rp) {
                e.label = "film.reflection"
                drawScene(e, uniforms: slot.reflUniforms, reflection: true)
                e.endEncoding()
            }
            mark("refl.volume", &cb)
            volume(T.reflVol, T.reflVolT, depth: T.reflDepth, uniforms: slot.reflUniforms)
            mark("refl.combine+mips", &cb)
            combine(T.refl, hdr: T.reflColor, depth: T.reflDepth, vol: T.reflVol, volT: T.reflVolT, uniforms: slot.reflUniforms)
            if let bl = cb.makeBlitCommandEncoder() {
                bl.generateMipmaps(for: T.refl)
                bl.endEncoding()
            }
        }

        // 2. geometry
        mark("geometry", &cb)
        let gp = MTLRenderPassDescriptor()
        gp.colorAttachments[0].texture = T.msaaColor
        gp.colorAttachments[0].resolveTexture = T.hdr
        gp.colorAttachments[0].loadAction = .clear
        gp.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
        gp.colorAttachments[0].storeAction = .multisampleResolve
        gp.depthAttachment.texture = T.msaaDepth
        gp.depthAttachment.resolveTexture = T.depth
        gp.depthAttachment.loadAction = .clear
        gp.depthAttachment.clearDepth = 1
        gp.depthAttachment.storeAction = .multisampleResolve
        gp.depthAttachment.depthResolveFilter = .min
        if let e = cb.makeRenderCommandEncoder(descriptor: gp) {
            e.label = "film.geometry"
            drawScene(e, uniforms: slot.uniforms, reflection: false)
            e.endEncoding()
        }

        // 3. volume, 4. combine
        mark("volume", &cb)
        volume(T.vol, T.volT, depth: T.depth, uniforms: slot.uniforms)
        mark("combine", &cb)
        combine(T.sceneTex, hdr: T.hdr, depth: T.depth, vol: T.vol, volT: T.volT, uniforms: slot.uniforms)

        // 5. depth of field → accumulation
        mark("dof", &cb)
        if settings.depthOfField {
            full(cb, T.tiles) { e in
                e.setRenderPipelineState(tilePipe)
                e.setFragmentTexture(T.sceneTex, index: 0)
            }
            full(cb, T.tiles2) { e in
                e.setRenderPipelineState(spreadPipe)
                e.setFragmentTexture(T.tiles, index: 0)
            }
        }
        var w = weight
        full(cb, T.accum, load: clear ? .clear : .load) { e in
            e.label = "film.dof"
            e.setRenderPipelineState(dofPipe)
            e.setFragmentBuffer(slot.uniforms, offset: 0, index: 1)
            e.setFragmentBytes(&w, length: 4, index: 0)
            e.setFragmentTexture(T.sceneTex, index: 0)
            e.setFragmentTexture(T.tiles2, index: 1)
        }

        // 6. flares → accumulation
        mark("flares", &cb)
        if ns > 0, settings.flares > 0 {
            let p = MTLRenderPassDescriptor()
            p.colorAttachments[0].texture = T.accum
            p.colorAttachments[0].loadAction = .load
            p.colorAttachments[0].storeAction = .store
            if let e = cb.makeRenderCommandEncoder(descriptor: p) {
                e.label = "film.flares"
                e.setRenderPipelineState(flarePipe)
                e.setVertexBuffer(slot.sprites, offset: 0, index: 0)
                e.setVertexBuffer(slot.uniforms, offset: 0, index: 1)
                e.setVertexTexture(T.depth, index: 0)
                e.setFragmentBuffer(slot.uniforms, offset: 0, index: 1)
                e.setFragmentBytes(&w, length: 4, index: 0)
                e.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: ns * 6)
                e.endEncoding()
            }
        }
        mark("", &cb)
        return cb
    }

    // MARK: - per-frame post

    private func encodePost(_ cb: inout MTLCommandBuffer, _ T: Targets, into out: MTLTexture, plan: SVREDL.Plan, exposureEV: Float, frameIndex: Int) {
        mark("bloom", &cb)
        full(cb, T.bloom[0]) { e in
            e.setRenderPipelineState(prefilterPipe)
            e.setFragmentTexture(T.accum, index: 0)
        }
        for k in 1..<T.bloom.count {
            full(cb, T.bloom[k]) { e in
                e.setRenderPipelineState(downPipe)
                e.setFragmentTexture(T.bloom[k - 1], index: 0)
            }
        }
        for k in stride(from: T.bloom.count - 2, through: 0, by: -1) {
            full(cb, T.bloom[k], load: .load) { e in
                e.setRenderPipelineState(upPipe)
                e.setFragmentTexture(T.bloom[k + 1], index: 0)
                var w: Float = 1.0
                e.setFragmentBytes(&w, length: 4, index: 0)
            }
        }
        mark("composite", &cb)
        let aspect = Float(settings.width) / Float(settings.height)
        let step: Float = settings.pixelFormat == .bgra8 ? 1 / 255 : (settings.pixelFormat == .rgb10 ? 1 / 1023 : 0)
        // frame seed: the visible noise (grain, dither) is new every frame but fixed for a given frame
        let seed = Float((frameIndex &* 7919 &+ Int(settings.seed) &* 104729) % 4093)
        var p = Post(a: SIMD4(pow(2, settings.exposure + exposureEV) * Self.baseExposure * plan.fade * plan.fade, 0.028 * settings.bloom, 0.004 * settings.veilingGlare, settings.tonemap == .aces ? 1 : 0),
                     b: SIMD4(settings.vignette, settings.grain, seed, step),
                     c: SIMD4(0, 0, 0, 0),
                     d: SIMD4(0, aspect, min(1, 1620 / Float(settings.height)), 0))
        full(cb, out) { e in
            e.label = "film.composite"
            e.setRenderPipelineState(compositePipe)
            e.setFragmentBytes(&p, length: MemoryLayout<Post>.stride, index: 0)
            e.setFragmentTexture(T.accum, index: 0)
            e.setFragmentTexture(T.bloom[0], index: 1)
            e.setFragmentTexture(T.bloom[min(4, T.bloom.count - 1)], index: 2)
        }
    }
}
