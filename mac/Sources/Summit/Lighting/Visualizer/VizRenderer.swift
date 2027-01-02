import Foundation
import Metal
import QuartzCore
import simd

/// Draws the stage. Thread-safe: setters run on the main thread, `encode` on the render thread (or the caller for
/// offscreen images). GPU memory is only held while attached: `releaseTargets()` drops every size-dependent texture
/// and per-frame buffer; the static scene (~200 KB) and the 64³ noise volume (256 KB) go with `release()`.
final class VizRenderer: @unchecked Sendable {
    /// [fixlight] Narrow views keep the rig's width in frame: zoom out when the view is narrower than `fitAspect`.
    /// The truss (x ±6.35 m) and the speaker stacks need ~1.8 : 1 at the presets' zoom; it used to be 1.45, so a
    /// stage squeezed by a wide right panel cut the truss off at both edges (QA lighting.md 9).
    static let fitAspect: Float = 1.8
    static func shot(_ pose: VizCameraPose, aspect: Float) -> VizCameraPose {
        var shot = pose
        shot.span *= max(1, fitAspect / max(aspect, 0.2))
        return shot
    }

    static let outputFormat = MTLPixelFormat.bgra8Unorm
    static let hdrFormat = MTLPixelFormat.rgba16Float
    static let samples = 4
    static let maxLights = 128
    static let bloomLevels = 6
    static let inFlight = 3

    let device: MTLDevice
    let queue: MTLCommandQueue
    private let geoPipe: MTLRenderPipelineState
    private let spritePipe: MTLRenderPipelineState
    private let volPipe: MTLRenderPipelineState
    private let prefilterPipe: MTLRenderPipelineState
    private let downPipe: MTLRenderPipelineState
    private let upPipe: MTLRenderPipelineState
    private let compositePipe: MTLRenderPipelineState
    private let depthState: MTLDepthStencilState
    private let spriteDepthState: MTLDepthStencilState
    private(set) var compileMs: Double = 0

    private let lock = NSLock()
    private let inflight = DispatchSemaphore(value: VizRenderer.inFlight)

    // shared state (lock)
    private var source: LightingFrameSource?
    private var goal = VizCameraPose.frontOfHouse
    private var cam = VizCameraPose.frontOfHouse
    private var tau: Float = 0.1
    private var hazeLevel: Float = 1
    private var sizePx = SIMD2<Int>(0, 0)
    private var lastTime: CFTimeInterval = 0
    private var frameIndex: UInt32 = 0
    /// Latest view-projection (for label overlays on the main thread).
    private var lastViewProj = matrix_identity_float4x4
    private var lastPoseValue = VizCameraPose.frontOfHouse

    // scene (render thread)
    private var sceneRevision = -1
    private var scene: VizScene?
    private var frame: VizFrame?
    private var vbuf: MTLBuffer?
    private var ibuf: MTLBuffer?
    private var noise: MTLTexture?

    // targets (render thread)
    private var targetSize = SIMD2<Int>(0, 0)
    private var msaaColor: MTLTexture?
    private var msaaDepth: MTLTexture?
    private var hdr: MTLTexture?
    private var depth: MTLTexture?
    private var vol: MTLTexture?
    private var bloom: [MTLTexture] = []
    private var ring: [FrameBuffers] = []
    private var ringIndex = 0

    let stats = VizFrameStats()
    var onGPUComplete: (@Sendable (Double) -> Void)?

    private struct FrameBuffers {
        let uniforms: MTLBuffer, objects: MTLBuffer, lights: MTLBuffer, emissive: MTLBuffer, sprites: MTLBuffer
    }

    struct Uniforms {
        var viewProj: simd_float4x4
        var invViewProj: simd_float4x4
        var eye: SIMD4<Float>
        var params: SIMD4<Float>
        var viewport: SIMD4<Float>
        var params2: SIMD4<Float>
        var ambient: SIMD4<Float>
        var camRight: SIMD4<Float>
        var camUp: SIMD4<Float>
    }

    struct GPULight { var pos: SIMD4<Float>; var dir: SIMD4<Float>; var color: SIMD4<Float>; var extra: SIMD4<Float> }
    struct GPUSprite { var pos: SIMD4<Float>; var color: SIMD4<Float>; var dir: SIMD4<Float> }

    // MARK: - init

    nonisolated(unsafe) private static var cachedLibrary: MTLLibrary?
    private static let libLock = NSLock()

    init?(device: MTLDevice? = MTLCreateSystemDefaultDevice()) {
        guard let device, let q = device.makeCommandQueue() else { return nil }
        self.device = device
        queue = q
        queue.label = "summit.viz"
        let t0 = CACurrentMediaTime()
        // [aklight] the shader library and pipelines are compiled once per device (and warmed off the main thread:
        // `prewarmInBackground`); a new renderer (every demo ↔ live switch of the stage) reuses them. Compiling them
        // here on the main thread stalled the first visit to Lighting with the lights on for ~0.9 s.
        guard let p = try? Self.pipes(device) else {
            FileHandle.standardError.write("viz: shader compile failed\n".data(using: .utf8)!)
            return nil
        }
        geoPipe = p.geo; spritePipe = p.sprite; volPipe = p.vol; prefilterPipe = p.prefilter
        downPipe = p.down; upPipe = p.up; compositePipe = p.composite
        let ds = MTLDepthStencilDescriptor()
        ds.depthCompareFunction = .less; ds.isDepthWriteEnabled = true
        guard let depthState = device.makeDepthStencilState(descriptor: ds) else { return nil }
        self.depthState = depthState
        let ss = MTLDepthStencilDescriptor()
        ss.depthCompareFunction = .less; ss.isDepthWriteEnabled = false
        guard let spriteDepthState = device.makeDepthStencilState(descriptor: ss) else { return nil }
        self.spriteDepthState = spriteDepthState
        compileMs = (CACurrentMediaTime() - t0) * 1000
    }

    struct Pipes { let geo, sprite, vol, prefilter, down, up, composite: MTLRenderPipelineState }
    nonisolated(unsafe) private static var cachedPipes: (device: MTLDevice, pipes: Pipes)?

    /// [aklight] Whether a renderer can be made without compiling (pipelines cached for the default device).
    static var isWarm: Bool {
        libLock.lock(); defer { libLock.unlock() }
        return cachedPipes != nil
    }

    /// [aklight] Compiles the library and pipelines on a background queue (app launch, Lighting attach, a stage view
    /// created): the stage then starts without a main-thread compile. `done` runs on the main queue.
    static func prewarmInBackground(_ done: (@MainActor @Sendable () -> Void)? = nil) {
        DispatchQueue.global(qos: .userInitiated).async {
            if let d = MTLCreateSystemDefaultDevice() { _ = try? pipes(d) }
            if let done { DispatchQueue.main.async { MainActor.assumeIsolated { done() } } }
        }
    }

    static func pipes(_ device: MTLDevice) throws -> Pipes {
        libLock.lock(); defer { libLock.unlock() }
        if let c = cachedPipes, c.device === device { return c.pipes }
        let lib: MTLLibrary
        if let l = cachedLibrary, l.device === device { lib = l } else {
            let o = MTLCompileOptions()
            o.fastMathEnabled = true
            lib = try device.makeLibrary(source: VizShaders.source, options: o)
            cachedLibrary = lib
        }
        func fn(_ n: String) throws -> MTLFunction {
            guard let f = lib.makeFunction(name: n) else {
                throw NSError(domain: "Summit.VizRenderer", code: 1, userInfo: [NSLocalizedDescriptionKey: "missing shader function \(n)"])
            }
            return f
        }
        func pipe(_ v: String, _ f: String, format: MTLPixelFormat, samples: Int = 1, depth: Bool = false,
                  extra: MTLPixelFormat? = nil, additive: Bool = false) throws -> MTLRenderPipelineState {
            let d = MTLRenderPipelineDescriptor()
            d.vertexFunction = try fn(v); d.fragmentFunction = try fn(f)
            d.rasterSampleCount = samples
            guard let a = d.colorAttachments[0] else {
                throw NSError(domain: "Summit.VizRenderer", code: 2, userInfo: [NSLocalizedDescriptionKey: "missing colorAttachment[0]"])
            }
            a.pixelFormat = format
            if additive {
                a.isBlendingEnabled = true
                a.rgbBlendOperation = .add; a.alphaBlendOperation = .add
                a.sourceRGBBlendFactor = .one; a.destinationRGBBlendFactor = .one
                a.sourceAlphaBlendFactor = .zero; a.destinationAlphaBlendFactor = .one
            }
            if let extra { d.colorAttachments[1].pixelFormat = extra }
            if depth { d.depthAttachmentPixelFormat = .depth32Float }
            return try device.makeRenderPipelineState(descriptor: d)
        }
        let p = Pipes(geo: try pipe("geoVert", "geoFrag", format: hdrFormat, samples: samples, depth: true),
                      sprite: try pipe("spriteVert", "spriteFrag", format: hdrFormat, samples: samples, depth: true, additive: true),
                      vol: try pipe("fullVert", "volFrag", format: hdrFormat),
                      prefilter: try pipe("fullVert", "bloomPrefilter", format: hdrFormat),
                      down: try pipe("fullVert", "bloomDown", format: hdrFormat),
                      up: try pipe("fullVert", "bloomUp", format: hdrFormat, additive: true),
                      composite: try pipe("fullVert", "compositeFrag", format: outputFormat))
        cachedPipes = (device, p)
        return p
    }

    // MARK: - main-thread API

    func setSource(_ s: LightingFrameSource?) {
        lock.lock(); source = s; sceneRevision = -1; lock.unlock()
    }

    var cameraGoal: VizCameraPose {
        lock.lock(); defer { lock.unlock() }; return goal
    }

    /// Move the camera; `tau` = easing time constant (0 = jump).
    func setCamera(_ c: VizCameraPose, tau t: Float = 0.1) {
        lock.lock(); goal = c; tau = t; if t == 0 { cam = c }; lock.unlock()
    }

    func updateCamera(tau t: Float = 0.07, _ f: (inout VizCameraPose) -> Void) {
        lock.lock(); f(&goal); tau = t; lock.unlock()
    }

    /// 0 off … 2 thick.
    func setHaze(_ h: Float) { lock.lock(); hazeLevel = h; lock.unlock() }

    func resize(width: Int, height: Int) {
        lock.lock(); sizePx = SIMD2(max(width, 1), max(height, 1)); lock.unlock()
    }

    /// The pose and view-projection of the last encoded frame.
    var lastView: (pose: VizCameraPose, viewProj: simd_float4x4, size: SIMD2<Int>) {
        lock.lock(); defer { lock.unlock() }; return (lastPoseValue, lastViewProj, sizePx)
    }

    var currentScene: (VizVenue, VizScene)? {
        lock.lock(); defer { lock.unlock() }
        guard let s = source, let sc = scene else { return nil }
        return (s.venue, sc)
    }

    /// Bytes of GPU memory currently held for render targets and per-frame buffers (0 when released).
    var targetBytes: Int {
        let t = [hdr, depth, vol].compactMap { $0 } + bloom
        return t.reduce(0) { $0 + $1.allocatedSize } + ring.reduce(0) { $0 + $1.uniforms.length + $1.objects.length + $1.lights.length + $1.emissive.length + $1.sprites.length }
    }

    /// Test helper: acquire all in-flight permits to simulate a stalled GPU.
    func drainInflightForTests() -> Int {
        var n = 0
        for _ in 0..<Self.inFlight {
            if inflight.wait(timeout: .now()) == .success { n += 1 }
        }
        return n
    }

    func restoreInflightForTests(_ count: Int) {
        for _ in 0..<count { inflight.signal() }
    }

    /// Drop size-dependent textures and per-frame buffers (view hidden / detached). The next frame rebuilds them.
    /// Uses a bounded wait per slot so a hung GPU can never deadlock `VizRenderThread`, and only signals back
    /// the permits actually acquired.
    func releaseTargets() {
        var acquired = 0
        for _ in 0..<Self.inFlight {
            if inflight.wait(timeout: .now() + .milliseconds(250)) == .success {
                acquired += 1
            } else {
                RuntimeWatchdog.shared.logEvent("viz releaseTargets timed out acquired=\(acquired)/\(Self.inFlight)")
                break
            }
        }
        msaaColor = nil; msaaDepth = nil; hdr = nil; depth = nil; vol = nil; bloom = []; ring = []
        targetSize = .zero
        for _ in 0..<acquired { inflight.signal() }
    }

    /// Drop everything including the scene (Lighting off).
    func release() {
        releaseTargets()
        lock.lock()
        vbuf = nil; ibuf = nil; noise = nil; scene = nil; frame = nil; sceneRevision = -1
        lock.unlock()
    }

    // MARK: - resources

    private func ensureScene(_ src: LightingFrameSource) {
        let rev = src.venueRevision
        if rev == sceneRevision, scene != nil { return }
        let v = src.venue
        let sc = VizScene(venue: v)
        let vb = sc.vertices.withUnsafeBytes { device.makeBuffer(bytes: $0.baseAddress!, length: max($0.count, 32)) }
        let ib = sc.indices.withUnsafeBytes { device.makeBuffer(bytes: $0.baseAddress!, length: max($0.count, 4)) }
        let fr = VizFrame(venue: v)
        lock.lock()
        scene = sc; frame = fr; vbuf = vb; ibuf = ib; sceneRevision = rev
        lock.unlock()
        ring = []
        if noise == nil { noise = makeNoise() }
    }

    private func ensureTargets(_ s: SIMD2<Int>) {
        if s == targetSize, hdr != nil { return }
        targetSize = s
        func tex(_ f: MTLPixelFormat, _ w: Int, _ h: Int, samples: Int = 1, memoryless: Bool = false,
                 usage: MTLTextureUsage = [.renderTarget, .shaderRead]) -> MTLTexture? {
            let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: f, width: max(w, 1), height: max(h, 1), mipmapped: false)
            d.usage = usage
            if samples > 1 { d.textureType = .type2DMultisample; d.sampleCount = samples }
            d.storageMode = memoryless ? .memoryless : .private
            return device.makeTexture(descriptor: d)
        }
        let w = s.x, h = s.y
        msaaColor = tex(Self.hdrFormat, w, h, samples: Self.samples, memoryless: true, usage: .renderTarget)
        msaaDepth = tex(.depth32Float, w, h, samples: Self.samples, memoryless: true, usage: .renderTarget)
        hdr = tex(Self.hdrFormat, w, h)
        depth = tex(.depth32Float, w, h)
        // Haze is soft: a quarter of the pixels on Retina-size views (≥ 2 MP), half otherwise.
        let vd = w * h >= 2_000_000 ? 4 : 2
        vol = tex(Self.hdrFormat, (w + vd - 1) / vd, (h + vd - 1) / vd)
        bloom = (0..<Self.bloomLevels).compactMap { k in tex(Self.hdrFormat, max(1, w >> (k + 1)), max(1, h >> (k + 1))) }
    }

    private func ensureRing(lights: Int, objects: Int, emitters: Int) -> Bool {
        if ring.count == Self.inFlight { return true }
        var built: [FrameBuffers] = []
        built.reserveCapacity(Self.inFlight)
        for _ in 0..<Self.inFlight {
            guard let uniforms = device.makeBuffer(length: MemoryLayout<Uniforms>.stride, options: .storageModeShared),
                  let objectsBuf = device.makeBuffer(length: max(objects, 1) * 64, options: .storageModeShared),
                  let lightsBuf = device.makeBuffer(length: Self.maxLights * MemoryLayout<GPULight>.stride, options: .storageModeShared),
                  let emissive = device.makeBuffer(length: max(emitters, 1) * 16, options: .storageModeShared),
                  let sprites = device.makeBuffer(length: (Self.maxLights + 64) * MemoryLayout<GPUSprite>.stride, options: .storageModeShared)
            else {
                ring.removeAll(keepingCapacity: false)
                return false
            }
            built.append(FrameBuffers(uniforms: uniforms, objects: objectsBuf, lights: lightsBuf, emissive: emissive, sprites: sprites))
        }
        ring = built
        return true
    }

    /// Tileable 64³ fractal value noise for the haze (built once, ~15 ms).
    private func makeNoise() -> MTLTexture? {
        let n = 64
        let bytes = Self.noiseVolume(n)
        let d = MTLTextureDescriptor()
        d.textureType = .type3D; d.pixelFormat = .r8Unorm; d.width = n; d.height = n; d.depth = n
        d.usage = .shaderRead; d.storageMode = .shared
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        t.replace(region: MTLRegionMake3D(0, 0, 0, n, n, n), mipmapLevel: 0, slice: 0, withBytes: bytes,
                  bytesPerRow: n, bytesPerImage: n * n)
        return t
    }

    /// The n³ noise bytes, built on all cores (tested: VizNoiseTests).
    static func noiseVolume(_ n: Int) -> [UInt8] {
        guard n > 0 else { return [] }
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
        // [crashproof] Workers write their z-slice into one raw buffer allocated up front. The old code called
        // `bytes.withUnsafeMutableBufferPointer` from every concurrentPerform worker: a mutating access to one
        // array from many threads (copy-on-write race) that corrupted the heap and aborted the app
        // (crash reports Summit-2026-12-18-122448/122534/122647, VizRenderer.makeNoise).
        let out = UnsafeMutablePointer<UInt8>.allocate(capacity: n * n * n)
        out.initialize(repeating: 0, count: n * n * n)
        defer { out.deallocate() }
        DispatchQueue.concurrentPerform(iterations: n) { z in
            var row = [UInt8](repeating: 0, count: n * n)
            for y in 0..<n {
                for x in 0..<n {
                    var v: Float = 0, a: Float = 0.55, f: Float = 4 / Float(n), p = 4
                    for _ in 0..<4 {
                        v += a * vnoise(Float(x) * f, Float(y) * f, Float(z) * f, p)
                        a *= 0.5; f *= 2; p *= 2
                    }
                    row[y * n + x] = UInt8(max(0, min(255, (v / 1.03) * 255)))
                }
            }
            row.withUnsafeBufferPointer { src in
                guard let s = src.baseAddress else { return }
                (out + z * n * n).update(from: s, count: n * n)   // disjoint slice per z: no shared mutation
            }
        }
        return Array(UnsafeBufferPointer(start: out, count: n * n * n))
    }

    // MARK: - per-frame state → GPU

    static func displayColor(_ s: VizFixtureState) -> SIMD3<Float> {
        s.color + s.white * SIMD3(1, 0.95, 0.88) + s.amber * SIMD3(1, 0.5, 0.06) + s.uv * SIMD3(0.28, 0.04, 1.0) * 0.75
    }

    /// [redfix] DMX colour levels → linear light for the stage. Scheme and theme colours are designed as sRGB looks
    /// (a crimson is red + a touch of blue: 22/255 on the wedge); taking the DMX level as linear light made that touch
    /// ~4× too strong on screen once encoded back to sRGB, so crimson showed as magenta and pastels crept in. Decoding
    /// the levels as sRGB shows each mix as the colour it was picked to look like. Full primaries and white are unchanged.
    @inline(__always) static func decode(_ v: SIMD3<Float>) -> SIMD3<Float> {
        let x = simd_clamp(v, SIMD3<Float>(repeating: 0), SIMD3<Float>(repeating: 1))
        return x * x * (0.25 + 0.75 * x)   // ≈ sRGB EOTF (max error < 0.02), no pow per channel per light
    }

    /// The stage's linear light colour for a fixture: each emitter's DMX level decoded, then the emitters added.
    static func stageColor(_ s: VizFixtureState) -> SIMD3<Float> {
        let w = decode(SIMD3(repeating: s.white)).x, a = decode(SIMD3(repeating: s.amber)).x, u = decode(SIMD3(repeating: s.uv)).x
        return decode(s.color) + w * SIMD3(1, 0.95, 0.88) + a * SIMD3(1, 0.5, 0.06) + u * SIMD3(0.28, 0.04, 1.0) * 0.75
    }

    static func strobeGate(_ s: VizFixtureState, _ t: Double) -> Float {
        guard s.strobe > 0 else { return 1 }
        return (t * Double(s.strobe)).truncatingRemainder(dividingBy: 1) < 0.22 ? 1 : 0
    }

    /// Colour of cells lo…hi of fixture i (falls back to the fixture colour when the cells are unlit).
    private static func cellColor(_ fr: VizFrame, _ i: Int, _ lo: Int, _ hi: Int, _ base: SIMD3<Float>) -> SIMD3<Float> {
        let s = fr.cellStart[i]
        var acc = SIMD3<Float>(0, 0, 0), any = false
        for k in lo...max(lo, hi) where s + k < fr.cells.count {
            let c = fr.cells[s + k]
            if c.w > 0 { any = true }
            acc += decode(SIMD3(c.x, c.y, c.z)) * c.w
        }
        return any ? acc / Float(max(1, hi - lo + 1)) : base
    }

    private func objectMatrices(_ sc: VizScene, _ fr: VizFrame) -> [simd_float4x4] {
        var m = sc.objects
        for (i, h) in sc.heads where i < fr.states.count {
            let st = fr.states[i]
            let pan = simd_float4x4(simd_quatf(angle: st.pan * .pi / 180, axis: SIMD3(0, 1, 0)))
            let tilt = simd_float4x4(simd_quatf(angle: st.tilt * .pi / 180, axis: SIMD3(1, 0, 0)))
            m[h.object] = m[sc.fixtureObject[i]] * h.pivot * pan * tilt
        }
        return m
    }

    // MARK: - encode

    /// Advance the camera and encode one frame into `target` (a drawable's texture or an offscreen texture).
    /// Returns false when there's nothing to draw (no source / zero size).
    @discardableResult
    func encode(into target: MTLTexture, drawable: CAMetalDrawable?, now: CFTimeInterval, sourceTime: CFTimeInterval? = nil,
                settle: Bool = false, wait: Bool = false) -> Bool {
        let cpu0 = CACurrentMediaTime()
        lock.lock()
        let src = source
        let haze = hazeLevel
        let dt = Float(lastTime == 0 ? 1.0 / 120 : min(now - lastTime, 0.1))
        lastTime = now
        if settle { cam = goal } else { _ = cam.approach(goal, dt: dt, tau: tau) }
        let pose = cam
        frameIndex &+= 1
        let fi = frameIndex
        lock.unlock()
        guard let src else { return false }
        ensureScene(src)
        guard let sc = scene, let fr = frame, let vbuf, let ibuf else { return false }
        let size = SIMD2(target.width, target.height)
        ensureTargets(size)
        guard ensureRing(lights: sc.lights.count, objects: sc.objects.count, emitters: sc.emitters.count) else { return false }
        guard let hdr, let depth, let vol, let msaaColor, let msaaDepth, bloom.count == Self.bloomLevels, let noise else { return false }

        guard inflight.wait(timeout: .now()) == .success else {
            return false
        }
        let fb = ring[ringIndex]
        ringIndex = (ringIndex + 1) % ring.count

        // state
        let t = sourceTime ?? now
        src.fill(fr, at: t)
        let st = fr.time

        // objects
        let objs = objectMatrices(sc, fr)
        _ = objs.withUnsafeBytes { memcpy(fb.objects.contents(), $0.baseAddress!, min($0.count, fb.objects.length)) }

        // lights + sprites
        let lp = fb.lights.contents().bindMemory(to: GPULight.self, capacity: Self.maxLights)
        let sp = fb.sprites.contents().bindMemory(to: GPUSprite.self, capacity: Self.maxLights + 64)
        var nl = 0, ns = 0
        var bounce = SIMD3<Float>(0, 0, 0)
        let planMode = pose.plan > 0.5
        let kLight: Float = 7
        let ref = tan(Float(15) * .pi / 180)
        for slot in sc.lights where nl < Self.maxLights {
            let s = fr.states[slot.fixture]
            let gate = Self.strobeGate(s, st)
            let c = Self.cellColor(fr, slot.fixture, slot.cellLo, slot.cellHi, Self.stageColor(s))
            let k = s.intensity * gate
            if k <= 0.001 || simd_reduce_max(c) <= 0.001 { continue }
            let m = objs[slot.object]
            var ld = slot.localDir
            if slot.spin != 0 {
                let a = slot.spin * Float(st.truncatingRemainder(dividingBy: 1000)) + slot.spinPhase
                let r = simd_float3x3(simd_quatf(angle: a, axis: SIMD3(0, 1, 0)))
                ld = r * ld
            }
            let wp = m * SIMD4(slot.localPos, 1)
            let wd = simd_normalize((m * SIMD4(ld, 0)).xyz)
            let half = s.zoom > 0 ? s.zoom * .pi / 360 : slot.halfAngle
            let gain = min(max(pow(ref / tan(half), 2), 0.25), 10)
            let col = c * k * kLight
            lp[nl] = GPULight(pos: SIMD4(wp.xyz, cos(half)), dir: SIMD4(wd, slot.haze),
                              color: SIMD4(col, slot.surface), extra: SIMD4(gain, slot.soft, 0, 0))
            nl += 1
            bounce += col * slot.surface
            if !planMode, slot.glow > 0, ns < Self.maxLights {
                let lum = simd_reduce_max(c) * k
                sp[ns] = GPUSprite(pos: SIMD4(wp.xyz, slot.glow * (0.45 + 0.55 * sqrt(min(lum, 1)))),
                                   color: SIMD4(c * k * 1.1, 0), dir: SIMD4(wd, 0))
                ns += 1
            }
        }
        if planMode {
            for (i, f) in sc.footprints.enumerated() where i < fr.states.count && ns < Self.maxLights + 64 {
                let s = fr.states[i]
                let c = Self.stageColor(s) * s.intensity * Self.strobeGate(s, st)
                sp[ns] = GPUSprite(pos: SIMD4(f.0 + SIMD3(0, 0.3, 0), f.1), color: SIMD4(c * 0.9 + 0.012, 1), dir: SIMD4(0, 1, 0, 0))
                ns += 1
            }
        }

        // emissive
        let ep = fb.emissive.contents().bindMemory(to: SIMD4<Float>.self, capacity: max(sc.emitters.count, 1))
        for (k, e) in sc.emitters.enumerated() {
            let s = fr.states[e.fixture]
            let gate = Self.strobeGate(s, st)
            let base = Self.stageColor(s)
            let c = fr.cellStart.count > e.fixture ? Self.cellColor(fr, e.fixture, e.cell, e.cell, base) : base
            ep[k] = SIMD4(c * s.intensity * gate * e.gain * 5, 0)
        }

        // uniforms
        let aspect = Float(size.x) / Float(max(size.y, 1))
        let shot = Self.shot(pose, aspect: aspect)
        let vp = shot.viewProjection(aspect: aspect)
        let hazeDensity: Float = haze * 0.06
        // Constant, low neutral ambient so the truss never pops brighter in blackouts or tints red shows pink.
        var u = Uniforms(
            viewProj: vp, invViewProj: vp.inverse,
            eye: SIMD4(shot.eye, Float(st.truncatingRemainder(dividingBy: 10000))),
            params: SIMD4(pose.plan, hazeDensity, Float(nl), 1.0),
            viewport: SIMD4(Float(size.x), Float(size.y), Float(vol.width), Float(vol.height)),
            params2: SIMD4(0.035, Float(fi % 64), 0, 0),
            ambient: SIMD4(SIMD3(0.006, 0.006, 0.007) + bounce * 0.0004, 1 / (1 + simd_reduce_max(bounce) * 0.12)),
            camRight: SIMD4(shot.right, 0), camUp: SIMD4(shot.up, 0))
        memcpy(fb.uniforms.contents(), &u, MemoryLayout<Uniforms>.stride)
        lock.lock(); lastViewProj = vp; lastPoseValue = pose; lock.unlock()

        guard let cb = queue.makeCommandBuffer() else { inflight.signal(); return false }
        let sem = inflight
        let stats = self.stats
        let onGPU = self.onGPUComplete
        cb.addCompletedHandler { b in
            let gpuMs = (b.gpuEndTime - b.gpuStartTime) * 1000
            if gpuMs > 0 {
                stats.gpu(ms: gpuMs)
                onGPU?(gpuMs)
            }
            sem.signal()
        }

        // 1. geometry + sprites
        let gp = MTLRenderPassDescriptor()
        gp.colorAttachments[0].texture = msaaColor
        gp.colorAttachments[0].resolveTexture = hdr
        gp.colorAttachments[0].loadAction = .clear
        gp.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
        gp.colorAttachments[0].storeAction = .multisampleResolve
        gp.depthAttachment.texture = msaaDepth
        gp.depthAttachment.resolveTexture = depth
        gp.depthAttachment.loadAction = .clear
        gp.depthAttachment.clearDepth = 1
        gp.depthAttachment.storeAction = .multisampleResolve
        gp.depthAttachment.depthResolveFilter = .min
        if let e = cb.makeRenderCommandEncoder(descriptor: gp) {
            e.label = "viz.geometry"
            e.setRenderPipelineState(geoPipe)
            e.setDepthStencilState(depthState)
            e.setFrontFacing(.counterClockwise)
            e.setCullMode(.back)
            e.setVertexBuffer(vbuf, offset: 0, index: 0)
            e.setVertexBuffer(fb.uniforms, offset: 0, index: 1)
            e.setVertexBuffer(fb.objects, offset: 0, index: 2)
            e.setFragmentBuffer(fb.uniforms, offset: 0, index: 1)
            e.setFragmentBuffer(fb.lights, offset: 0, index: 3)
            e.setFragmentBuffer(fb.emissive, offset: 0, index: 4)
            e.drawIndexedPrimitives(type: .triangle, indexCount: sc.indices.count, indexType: .uint32, indexBuffer: ibuf, indexBufferOffset: 0)
            if ns > 0 {
                e.setRenderPipelineState(spritePipe)
                e.setDepthStencilState(spriteDepthState)
                e.setCullMode(.none)
                e.setVertexBuffer(fb.sprites, offset: 0, index: 0)
                e.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: ns)
            }
            e.endEncoding()
        }

        // 2. volume (half res)
        func full(_ tex: MTLTexture, load: Bool = false, _ body: (MTLRenderCommandEncoder) -> Void) {
            let p = MTLRenderPassDescriptor()
            p.colorAttachments[0].texture = tex
            p.colorAttachments[0].loadAction = load ? .load : .dontCare
            p.colorAttachments[0].storeAction = .store
            guard let e = cb.makeRenderCommandEncoder(descriptor: p) else { return }
            body(e)
            e.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            e.endEncoding()
        }
        full(vol) { e in
            e.label = "viz.volume"
            e.setRenderPipelineState(volPipe)
            e.setFragmentBuffer(fb.uniforms, offset: 0, index: 1)
            e.setFragmentBuffer(fb.lights, offset: 0, index: 3)
            e.setFragmentTexture(depth, index: 0)
            e.setFragmentTexture(noise, index: 1)
        }
        // 3. bloom
        full(bloom[0]) { e in
            e.setRenderPipelineState(prefilterPipe)
            e.setFragmentTexture(hdr, index: 0)
            e.setFragmentTexture(vol, index: 1)
        }
        for k in 1..<bloom.count {
            full(bloom[k]) { e in
                e.setRenderPipelineState(downPipe)
                e.setFragmentTexture(bloom[k - 1], index: 0)
            }
        }
        for k in stride(from: bloom.count - 2, through: 0, by: -1) {
            full(bloom[k], load: true) { e in
                e.setRenderPipelineState(upPipe)
                e.setFragmentTexture(bloom[k + 1], index: 0)
                var w: Float = 1.0
                e.setFragmentBytes(&w, length: 4, index: 0)
            }
        }
        // 4. composite
        full(target) { e in
            e.label = "viz.composite"
            e.setRenderPipelineState(compositePipe)
            e.setFragmentBuffer(fb.uniforms, offset: 0, index: 1)
            e.setFragmentTexture(hdr, index: 0)
            e.setFragmentTexture(vol, index: 1)
            e.setFragmentTexture(bloom[0], index: 2)
        }
        if let drawable {
            drawable.addPresentedHandler { d in if d.presentedTime > 0 { stats.presented(d.presentedTime) } }
            cb.present(drawable)
        }
        cb.commit()
        stats.cpu(ms: (CACurrentMediaTime() - cpu0) * 1000)
        if wait { cb.waitUntilCompleted() }
        return true
    }

    // MARK: - offscreen

    /// Render one frame offscreen (snapshots). `sourceTime` is handed to the source; the camera jumps to its goal.
    func renderImage(width: Int, height: Int, sourceTime: CFTimeInterval? = nil) -> CGImage? {
        guard width > 0, height > 0 else { return nil }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: Self.outputFormat, width: width, height: height, mipmapped: false)
        d.usage = [.renderTarget, .shaderRead]
        d.storageMode = .shared
        guard let tex = device.makeTexture(descriptor: d) else { return nil }
        let now = CACurrentMediaTime()
        guard encode(into: tex, drawable: nil, now: now, sourceTime: sourceTime, settle: true, wait: true) else { return nil }
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        tex.getBytes(&bytes, bytesPerRow: width * 4, from: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0)
        let cs = CGColorSpace(name: CGColorSpace.sRGB)!
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        guard let provider = CGDataProvider(data: Data(bytes) as CFData) else { return nil }
        return CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4, space: cs,
                       bitmapInfo: info, provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    /// Encode `frames` frames offscreen back to back (camera orbiting, lights animating) and return per-frame CPU
    /// encode ms and GPU ms. Measures headroom independent of the display's refresh.
    func benchmark(width: Int, height: Int, frames: Int = 600) -> (cpu: [Double], gpu: [Double], wall: Double) {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: Self.outputFormat, width: width, height: height, mipmapped: false)
        d.usage = [.renderTarget]; d.storageMode = .private
        guard let tex = device.makeTexture(descriptor: d) else { return ([], [], 0) }
        stats.reset()
        var cpu: [Double] = []
        let t0 = CACurrentMediaTime()
        for k in 0..<frames {
            updateCamera { $0.yaw += 0.004 }
            let c0 = CACurrentMediaTime()
            encode(into: tex, drawable: nil, now: t0 + Double(k) / 120, wait: k == frames - 1)
            cpu.append((CACurrentMediaTime() - c0) * 1000)
        }
        let wall = CACurrentMediaTime() - t0
        Thread.sleep(forTimeInterval: 0.05)
        return (cpu, stats.gpuSamples(), wall)
    }
}

// MARK: - stats

/// Rolling frame statistics: presented intervals, CPU encode time, GPU time.
final class VizFrameStats: @unchecked Sendable {
    private let lock = NSLock()
    private var intervals: [Double] = [], cpuMs: [Double] = [], gpuMs: [Double] = []
    private var lastPresented: Double = 0

    func presented(_ t: Double) {
        lock.lock()
        if lastPresented > 0 { let d = (t - lastPresented) * 1000; if d < 250 { push(&intervals, d) } }
        lastPresented = t
        lock.unlock()
    }
    func cpu(ms: Double) { lock.lock(); push(&cpuMs, ms); encoded += 1; lock.unlock() }
    /// Frames encoded since launch (zero-cost checks: must stop growing while hidden).
    private(set) var encoded = 0
    var encodedCount: Int { lock.lock(); defer { lock.unlock() }; return encoded }
    func gpu(ms: Double) { lock.lock(); push(&gpuMs, ms); lock.unlock() }
    func pause() { lock.lock(); lastPresented = 0; lock.unlock() }
    func reset() { lock.lock(); intervals = []; cpuMs = []; gpuMs = []; lastPresented = 0; lock.unlock() }
    func gpuSamples() -> [Double] { lock.lock(); defer { lock.unlock() }; return gpuMs }

    private func push(_ a: inout [Double], _ v: Double) { a.append(v); if a.count > 600 { a.removeFirst(a.count - 600) } }

    struct Summary { var fps: Double; var p95Interval: Double; var cpu: Double; var gpu: Double; var gpuP95: Double }

    func summary() -> Summary {
        lock.lock(); defer { lock.unlock() }
        func med(_ a: [Double]) -> Double { a.isEmpty ? 0 : a.sorted()[a.count / 2] }
        func p95(_ a: [Double]) -> Double { a.isEmpty ? 0 : a.sorted()[min(a.count - 1, Int(Double(a.count) * 0.95))] }
        let recent = Array(intervals.suffix(120))
        let mean = recent.isEmpty ? 0 : recent.reduce(0, +) / Double(recent.count)
        return Summary(fps: mean > 0 ? 1000 / mean : 0, p95Interval: p95(recent), cpu: med(Array(cpuMs.suffix(120))),
                       gpu: med(Array(gpuMs.suffix(120))), gpuP95: p95(Array(gpuMs.suffix(120))))
    }
}

extension SIMD4 where Scalar == Float {
    var xyz: SIMD3<Float> { SIMD3(x, y, z) }
}
