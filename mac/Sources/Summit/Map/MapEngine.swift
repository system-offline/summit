import AppKit
import Metal
import QuartzCore
import simd

/// The map's GPU renderer and camera. Thread-safe: the main thread changes state (data, camera goals, input) under a
/// lock; a dedicated render thread driven by `CAMetalDisplayLink` (up to 120 Hz on ProMotion) eases the camera,
/// advances the GPU morphs and encodes frames. It runs only while something moves (or the now-playing mark pulses,
/// at 30 Hz); idle = no frames.
final class MapEngine: NSObject, CAMetalDisplayLinkDelegate, @unchecked Sendable {
    // MARK: GPU objects
    let device: MTLDevice
    private let queue: MTLCommandQueue
    private let bgPipe: MTLRenderPipelineState
    private let haloPipe: MTLRenderPipelineState
    private let corePipe: MTLRenderPipelineState
    private let ringPipe: MTLRenderPipelineState
    private let labelPipe: MTLRenderPipelineState
    private let labelKernel: MTLComputePipelineState
    static let pixelFormat = MTLPixelFormat.bgra8Unorm
    /// Shader compile time at launch (ms), for the perf report.
    private(set) var compileMs: Double = 0

    // MARK: state (guarded by `lock`)
    private let lock = NSLock()
    private(set) var count = 0
    private var pFrom: [SIMD4<Float>] = [], p2: [SIMD4<Float>] = [], p3: [SIMD4<Float>] = []
    private var bufFrom: MTLBuffer?, buf2: MTLBuffer?, buf3: MTLBuffer?
    private var styleFrom: [SIMD4<Float>] = [], styleTo: [SIMD4<Float>] = []
    private var bufStyleFrom: MTLBuffer?, bufStyleTo: MTLBuffer?, bufSizes: MTLBuffer?
    private(set) var has3D = false

    private var trans: Float = 1, transStart: CFTimeInterval? = nil
    private let transDur: CFTimeInterval = 0.9
    private var morph: Float = 0, morphFrom: Float = 0, morphTo: Float = 0, morphStart: CFTimeInterval? = nil
    private let morphDur: CFTimeInterval = 1.1
    private var styleT: Float = 1, styleStart: CFTimeInterval? = nil
    private let styleDur: CFTimeInterval = 0.28

    private(set) var cur = MapCamera(), goal = MapCamera()
    private(set) var fitD: Float = 30
    private var vel: SIMD2<Float>? = nil
    private var fitted = false
    private var sizePt = SIMD2<Float>(0, 0)
    private var scale: Float = 2

    private var openRings: [RingGPU] = [], hoverIndex: Int? = nil, playingIndex: Int? = nil, isPlaying = false
    private var selectedRows: [Int] = []
    private var selectionMarks: [Int] = []
    private var bufRings: MTLBuffer?, ringCount = 0, ringsDirty = true

    private var labelInfo: MTLBuffer?, labelMembers: MTLBuffer?, labelState: MTLBuffer?, labelAtlas: MTLTexture?
    private var labelCount = 0
    private(set) var labelSpecs: [MapLabelSpec] = []
    private var labelGeneration = 0

    private var lastFrame: CFTimeInterval = 0
    private var settleUntil: CFTimeInterval = 0
    private let born = CACurrentMediaTime()

    // MARK: display link
    private let inflight = DispatchSemaphore(value: 3)
    private var link: CAMetalDisplayLink?
    private weak var layer: CAMetalLayer?
    private var paused = true
    /// [aksearch] Map kept alive behind another screen: no frames until shown again (a playing track pulses at 30 Hz).
    private var suspended = false
    /// Window occluded flag (stops GPU submissions while covered or on another Space).
    private var occluded = false
    /// [aksearch] Tests: the Metal loop is paused (screen away).
    var isSuspended: Bool { lock.lock(); defer { lock.unlock() }; return suspended }
    func setSuspended(_ on: Bool) {
        lock.lock(); suspended = on; lock.unlock()
        if on { detach() } else { kick() }
    }
    func setOccluded(_ on: Bool) {
        lock.lock()
        guard occluded != on else { lock.unlock(); return }
        occluded = on
        lock.unlock()
        if on { detach() } else { kick() }
    }
    /// Release optional label/ring GPU buffers under memory pressure or when hidden; rebuilt lazily on demand.
    func trimMemory() {
        lock.lock()
        bufRings = nil; ringCount = 0; ringsDirty = true
        labelInfo = nil; labelMembers = nil; labelState = nil; labelAtlas = nil; labelCount = 0
        lock.unlock()
    }
    /// Called on the main thread after frames where the camera moved (overlays such as the lasso / tooltip follow).
    var onViewChange: (@MainActor () -> Void)?

    // MARK: stats
    let stats = MapFrameStats()

    struct RingGPU { var index: UInt32; var radius: Float; var width: Float; var kind: Float; var color: SIMD4<Float> }

    struct Uniforms {
        var viewProj = matrix_identity_float4x4
        var view = matrix_identity_float4x4
        var res = SIMD2<Float>(1, 1)
        var viewPt = SIMD2<Float>(1, 1)
        var trans: Float = 1, morph: Float = 0, styleT: Float = 1, dotPx: Float = 10
        var zoom: Float = 1, ref: Float = 30, glow: Float = 0.22, time: Float = 0
        var zoomLevel: Float = 1, dt: Float = 0.016, scale: Float = 2, labelCount: Float = 0
    }

    struct LabelInfoGPU {
        var start: UInt32, count: UInt32, minZoom: Float, maxZoom: Float
        var uv: SIMD4<Float>
        var sizePt: SIMD2<Float>, padPt: SIMD2<Float>
        var color: SIMD4<Float>
    }

    static let dot: Float = 5
    static let glow: Float = 0.22

    init?(device: MTLDevice? = MTLCreateSystemDefaultDevice()) {
        guard let device, let queue = device.makeCommandQueue() else { return nil }
        self.device = device
        self.queue = queue
        let t0 = CACurrentMediaTime()
        do {
            let lib = try MapEngine.library(device)
            func pipe(_ v: String, _ f: String, additive: Bool = false, premultiplied: Bool = false, blend: Bool = true) throws -> MTLRenderPipelineState {
                let d = MTLRenderPipelineDescriptor()
                d.vertexFunction = lib.makeFunction(name: v)
                d.fragmentFunction = lib.makeFunction(name: f)
                let a = d.colorAttachments[0]!
                a.pixelFormat = MapEngine.pixelFormat
                if blend {
                    a.isBlendingEnabled = true
                    a.rgbBlendOperation = .add; a.alphaBlendOperation = .add
                    if additive {                       // three.js AdditiveBlending: SRC_ALPHA, ONE
                        a.sourceRGBBlendFactor = .sourceAlpha; a.destinationRGBBlendFactor = .one
                        a.sourceAlphaBlendFactor = .one; a.destinationAlphaBlendFactor = .one
                    } else if premultiplied {
                        a.sourceRGBBlendFactor = .one; a.destinationRGBBlendFactor = .oneMinusSourceAlpha
                        a.sourceAlphaBlendFactor = .one; a.destinationAlphaBlendFactor = .oneMinusSourceAlpha
                    } else {
                        a.sourceRGBBlendFactor = .sourceAlpha; a.destinationRGBBlendFactor = .oneMinusSourceAlpha
                        a.sourceAlphaBlendFactor = .one; a.destinationAlphaBlendFactor = .oneMinusSourceAlpha
                    }
                }
                return try device.makeRenderPipelineState(descriptor: d)
            }
            bgPipe = try pipe("bgVert", "bgFrag", blend: false)
            haloPipe = try pipe("pointVert", "haloFrag", additive: true)
            corePipe = try pipe("pointVert", "coreFrag")
            ringPipe = try pipe("ringVert", "ringFrag", premultiplied: true)
            labelPipe = try pipe("labelVert", "labelFrag", premultiplied: true)
            labelKernel = try device.makeComputePipelineState(function: lib.makeFunction(name: "labelLayout")!)
        } catch {
            FileHandle.standardError.write("map: shader compile failed: \(error)\n".data(using: .utf8)!)
            return nil
        }
        compileMs = (CACurrentMediaTime() - t0) * 1000
        super.init()
    }

    /// Compiled once per launch and shared.
    nonisolated(unsafe) private static var cachedLibrary: MTLLibrary?
    private static func library(_ device: MTLDevice) throws -> MTLLibrary {
        if let l = cachedLibrary, l.device === device { return l }
        let o = MTLCompileOptions()
        o.fastMathEnabled = true
        let l = try device.makeLibrary(source: MapShaders.source, options: o)
        cachedLibrary = l
        return l
    }

    // MARK: - data (main thread)

    /// New layout. Points glide from where they are to the new positions (900 ms) unless `animate` is false or it's
    /// the first layout.
    func setPositions(x: [Float], y: [Float], xyz: [[Float]]?, animate: Bool = true) {
        let n = min(x.count, y.count)
        var n2 = [SIMD4<Float>](repeating: .zero, count: n), n3 = n2
        let ok3 = xyz.map { $0.count == 3 && $0.allSatisfy { $0.count >= n } } ?? false
        for i in 0..<n {
            n2[i] = SIMD4(x[i], y[i], 0, 1)
            n3[i] = ok3 ? SIMD4(xyz![0][i], xyz![1][i], xyz![2][i], 1) : n2[i]
        }
        lock.lock()
        let first = count != n || p2.isEmpty
        let from: [SIMD4<Float>] = first ? n2 : (0..<n).map { SIMD4(posLocked($0), 1) }
        count = n; p2 = n2; p3 = n3; pFrom = from
        has3D = ok3
        if !ok3, morphTo > 0 { morphTo = 0; morph = 0; morphStart = nil }
        bufFrom = makeBuffer(pFrom); buf2 = makeBuffer(p2); buf3 = makeBuffer(p3)
        if bufSizes == nil || bufSizes!.length != n * 4 {
            bufSizes = device.makeBuffer(bytes: [Float](repeating: 1, count: max(n, 1)), length: max(n, 1) * 4)
        }
        if styleTo.count != n {
            styleTo = [SIMD4<Float>](repeating: SIMD4(0.7, 0.7, 0.7, 1), count: n); styleFrom = styleTo
            bufStyleFrom = makeBuffer(styleFrom); bufStyleTo = makeBuffer(styleTo); styleT = 1
        }
        if first || !animate { trans = 1; transStart = nil } else { trans = 0; transStart = CACurrentMediaTime() }
        lock.unlock()
        // [aksearch] The first frame compiles / warms the GPU pipeline and waits for it: not on the main thread.
        if first { DispatchQueue.global(qos: .userInitiated).async { [self] in warmUp() } }
        kick()
    }

    /// Encode one tiny offscreen frame so every pipeline is compiled for the GPU before the first visible frame
    /// (the first use otherwise costs ~30 ms: a dropped frame).
    private var warmed = false
    private func warmUp() {
        lock.lock()
        guard !warmed else { lock.unlock(); return }
        warmed = true
        lock.unlock()
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: MapEngine.pixelFormat, width: 64, height: 64, mipmapped: false)
        d.usage = [.renderTarget]; d.storageMode = .private
        guard let tex = device.makeTexture(descriptor: d) else { return }
        // [swshell] Warm-up never overwrites `lastFrame`, so a concurrent real frame keeps its exact timing.
        encodeFrame(into: tex, drawable: nil, now: CACurrentMediaTime(), target: 0, wait: true, isWarmUp: true)
    }

    /// Colours (rgb) and alpha (focus dimming) per point; changes cross-fade on the GPU (280 ms).
    func setStyle(colors: [SIMD3<Float>], alpha: [Float]?, sizes: [Float]? = nil, animate: Bool = true) {
        lock.lock()
        let n = count
        guard n > 0 else { lock.unlock(); return }
        var sz = [Float](repeating: 1, count: n)
        if let sizes { for i in 0..<min(n, sizes.count) { sz[i] = sizes[i] } }
        bufSizes = makeBuffer(sz)
        var to = [SIMD4<Float>](repeating: SIMD4(0.7, 0.7, 0.7, 1), count: n)
        for i in 0..<min(n, colors.count) { to[i] = SIMD4(colors[i], alpha.map { i < $0.count ? $0[i] : 1 } ?? 1) }
        if animate, styleFrom.count == n {
            let e = MapGeometry.ease(styleT)
            styleFrom = (0..<n).map { styleFrom[$0] + (styleTo[$0] - styleFrom[$0]) * e }
            styleT = 0; styleStart = CACurrentMediaTime()
        } else {
            styleFrom = to; styleT = 1; styleStart = nil
        }
        styleTo = to
        bufStyleFrom = makeBuffer(styleFrom); bufStyleTo = makeBuffer(styleTo)
        lock.unlock()
        kick()
    }

    /// Current alpha of each point (for picking: dimmed points still pick, as on the web, unless < 0.05).
    func alphas() -> [Float] {
        lock.lock(); defer { lock.unlock() }
        return styleTo.map(\.w)
    }

    /// 2D ↔ 3D: points morph (1.1 s), the camera tilts. Ignored (returns false) without a 3D layout.
    @discardableResult
    func set3D(_ on: Bool, animate: Bool = true) -> Bool {
        lock.lock()
        if on && !has3D { lock.unlock(); return false }
        let to: Float = on ? 1 : 0
        if to == morphTo && morphStart == nil && morph == to { lock.unlock(); return true }
        morphFrom = morph; morphTo = to
        if animate { morphStart = CACurrentMediaTime() } else { morph = to; morphStart = nil }
        goal.ph = on ? 0.95 : 0; goal.th = on ? 0.5 : 0; goal.t.z = 0
        if on { goal.d = max(goal.d, fitD * 0.9) }
        if !animate { cur = goal }
        vel = nil
        lock.unlock()
        kick()
        return true
    }

    var is3D: Bool { lock.lock(); defer { lock.unlock() }; return morphTo > 0.5 }

    /// Rings: the open track (ice white, r 9, 2 px, with crosshair ticks and a halo) and its neighbours (white, r 7, 1.2 px).
    func setRings(open: Int?, neighbours: [Int]) {
        lock.lock()
        var r: [RingGPU] = []
        let white = SIMD4<Float>(1, 1, 1, 1)
        for i in neighbours where i < count { r.append(RingGPU(index: UInt32(i), radius: 7, width: 1.2, kind: 0, color: white * SIMD4(1, 1, 1, 0.85))) }
        if let open, open < count { r.append(RingGPU(index: UInt32(open), radius: 10, width: 2.5, kind: 3, color: SIMD4(0.42, 0.93, 1, 1))) }
        openRings = r; ringsDirty = true
        lock.unlock()
        kick()
    }

    /// Yellow marks for rows selected in the side panel (`g-selected`).
    func setSelectedRows(_ idxs: [Int]) {
        lock.lock(); selectedRows = idxs; ringsDirty = true; lock.unlock(); kick()
    }

    /// Faint yellow marks on a small selection (search results), so a handful of hits stand out.
    func setSelectionMarks(_ idxs: [Int]) {
        lock.lock(); selectionMarks = idxs.count <= 200 ? idxs : []; ringsDirty = true; lock.unlock(); kick()
    }

    func setHover(_ i: Int?) {
        lock.lock()
        guard hoverIndex != i else { lock.unlock(); return }
        hoverIndex = i; ringsDirty = true
        lock.unlock()
        kick()
    }

    /// The now-playing mark: a white double ring that pulses while playing.
    func setPlaying(_ i: Int?, playing: Bool) {
        lock.lock()
        guard playingIndex != i || isPlaying != playing else { lock.unlock(); return }
        playingIndex = i; isPlaying = playing; ringsDirty = true
        lock.unlock()
        kick()
    }

    private func rebuildRingsLocked() {
        var r: [RingGPU] = selectionMarks.filter { $0 < count }.map {
            RingGPU(index: UInt32($0), radius: 6.5, width: 1.2, kind: 0, color: SIMD4(1, 0.847, 0.302, 0.55))
        }
        r += openRings
        let yellow = SIMD4<Float>(1, 0.847, 0.302, 1)
        for i in selectedRows.prefix(2000) where i < count { r.append(RingGPU(index: UInt32(i), radius: 8, width: 1.6, kind: 0, color: yellow)) }
        if let h = hoverIndex, h < count {
            r.append(RingGPU(index: UInt32(h), radius: 8, width: 1.5, kind: 0, color: SIMD4(0.85, 0.96, 1, 0.95)))
        }
        if let p = playingIndex, p < count {
            r.append(RingGPU(index: UInt32(p), radius: 11, width: 2, kind: 2, color: SIMD4(1, 1, 1, 1)))
            if isPlaying { r.append(RingGPU(index: UInt32(p), radius: 11, width: 1, kind: 1, color: SIMD4(1, 1, 1, 1))) }
        }
        ringCount = r.count
        bufRings = r.isEmpty ? nil : device.makeBuffer(bytes: r, length: MemoryLayout<RingGPU>.stride * r.count)
        ringsDirty = false
    }

    /// Install labels (atlas built by `MapLabelAtlas` off the main thread). They fade in.
    func setLabels(_ specs: [MapLabelSpec], atlas: MapLabelAtlas.Result?) {
        lock.lock()
        labelSpecs = specs
        labelGeneration += 1
        guard let atlas, !specs.isEmpty, let tex = makeAtlasTexture(atlas) else {
            labelCount = 0; labelInfo = nil; labelMembers = nil; labelState = nil; labelAtlas = nil
            lock.unlock(); kick(); return
        }
        var infos: [LabelInfoGPU] = []
        var members: [UInt32] = []
        let n = min(specs.count, 256)
        for k in 0..<n {
            let s = specs[k], cell = atlas.cells[k]
            let m = s.members.filter { $0 < count }
            infos.append(LabelInfoGPU(start: UInt32(members.count), count: UInt32(m.count), minZoom: s.minZoom,
                                      maxZoom: s.maxZoom.isFinite ? s.maxZoom : 1e9, uv: cell.uv, sizePt: cell.sizePt,
                                      padPt: SIMD2(repeating: atlas.padPt), color: SIMD4(s.color, 1)))
            members.append(contentsOf: m.map(UInt32.init))
        }
        if members.isEmpty { members = [0] }
        labelInfo = device.makeBuffer(bytes: infos, length: MemoryLayout<LabelInfoGPU>.stride * infos.count)
        labelMembers = device.makeBuffer(bytes: members, length: 4 * members.count)
        // Keep the fade state of labels that stay (same text + level), so a recolour or rename doesn't blink.
        var state = [SIMD4<Float>](repeating: .zero, count: n)
        if let old = labelState, let oldSpecs = previousSpecs {
            let p = old.contents().bindMemory(to: SIMD4<Float>.self, capacity: oldSpecs.count)
            var byKey: [String: SIMD4<Float>] = [:]
            for (k, s) in oldSpecs.prefix(256).enumerated() { byKey[s.key] = p[k] }
            for k in 0..<n { if let v = byKey[specs[k].key] { state[k] = v } }
        }
        labelState = device.makeBuffer(bytes: state, length: MemoryLayout<SIMD4<Float>>.stride * n, options: .storageModeShared)
        labelAtlas = tex
        labelCount = n
        previousSpecs = Array(specs.prefix(256))
        settleUntil = CACurrentMediaTime() + 0.6
        lock.unlock()
        kick()
    }
    private var previousSpecs: [MapLabelSpec]?

    /// The label under a point (from the last frame's GPU layout), for "Rename…" on right-click.
    func label(at p: CGPoint) -> MapLabelSpec? {
        lock.lock(); defer { lock.unlock() }
        guard let st = labelState, labelCount > 0 else { return nil }
        let s = st.contents().bindMemory(to: SIMD4<Float>.self, capacity: labelCount)
        guard let info = labelInfo else { return nil }
        let inf = info.contents().bindMemory(to: LabelInfoGPU.self, capacity: labelCount)
        for k in 0..<labelCount where s[k].z > 0.5 {
            let c = SIMD2(s[k].x, s[k].y), h = inf[k].sizePt / 2 + SIMD2(4, 3)
            if abs(Float(p.x) - c.x) <= h.x && abs(Float(p.y) - c.y) <= h.y { return labelSpecs[k] }
        }
        return nil
    }

    private func makeAtlasTexture(_ a: MapLabelAtlas.Result) -> MTLTexture? {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rg8Unorm, width: a.width, height: a.height, mipmapped: false)
        d.usage = .shaderRead
        d.storageMode = .shared
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        a.pixels.withUnsafeBytes { raw in
            t.replace(region: MTLRegionMake2D(0, 0, a.width, a.height), mipmapLevel: 0, withBytes: raw.baseAddress!, bytesPerRow: a.width * 2)
        }
        return t
    }

    private func makeBuffer<T>(_ a: [T]) -> MTLBuffer? {
        guard !a.isEmpty else { return device.makeBuffer(length: 16) }
        return a.withUnsafeBytes { device.makeBuffer(bytes: $0.baseAddress!, length: $0.count) }
    }

    // MARK: - positions on the CPU (mirror of the vertex shader)

    private func posLocked(_ i: Int) -> SIMD3<Float> {
        let a = p2[i], b = p3[i], f = pFrom[i]
        let t = a + (b - a) * morph
        let p = f + (t - f) * trans
        return SIMD3(p.x, p.y, p.z)
    }

    /// Where a point is heading (target layout at the target morph), for fitting.
    private func targetPosLocked(_ i: Int) -> SIMD3<Float> {
        let a = p2[i], b = p3[i]
        let t = a + (b - a) * morphTo
        return SIMD3(t.x, t.y, t.z)
    }

    private func viewProjLocked(_ cam: MapCamera) -> simd_float4x4 {
        MapCamera.projection(aspect: sizePt.x / max(sizePt.y, 1)) * cam.view
    }

    private var projCache: (key: [Float], proj: [SIMD3<Float>])?

    /// Every point's screen position (points, top-left origin) for the current frame. Cached until something moves.
    func projected() -> [SIMD3<Float>] {
        lock.lock(); defer { lock.unlock() }
        let key: [Float] = [cur.t.x, cur.t.y, cur.t.z, cur.d, cur.th, cur.ph, trans, morph, sizePt.x, sizePt.y, Float(count), Float(labelGeneration)]
        if let c = projCache, c.key == key, c.proj.count == count { return c.proj }
        let vp = viewProjLocked(cur)
        var out = [SIMD3<Float>](repeating: .zero, count: count)
        for i in 0..<count { out[i] = MapGeometry.project(posLocked(i), viewProj: vp, size: sizePt) }
        projCache = (key, out)
        return out
    }

    func screenPoint(of i: Int) -> CGPoint? {
        lock.lock(); defer { lock.unlock() }
        guard i < count else { return nil }
        let q = MapGeometry.project(posLocked(i), viewProj: viewProjLocked(cur), size: sizePt)
        return q.z > 0 ? CGPoint(x: CGFloat(q.x), y: CGFloat(q.y)) : nil
    }

    func pick(_ p: CGPoint, radius: Float = 14) -> Int? {
        let proj = projected()
        return MapGeometry.pick(proj, at: SIMD2(Float(p.x), Float(p.y)), radius: radius, alpha: alphas())
    }

    // MARK: - camera (main thread)

    func resize(sizePt s: CGSize, scale sc: CGFloat) {
        lock.lock()
        sizePt = SIMD2(Float(s.width), Float(s.height))
        scale = Float(min(max(sc, 0.25), 3))
        let needFit = !fitted && count > 0
        lock.unlock()
        if needFit { fit(animate: false) }
        kick()
    }

    var viewSize: CGSize { lock.lock(); defer { lock.unlock() }; return CGSize(width: CGFloat(sizePt.x), height: CGFloat(sizePt.y)) }
    var zoomLevel: Float { lock.lock(); defer { lock.unlock() }; return fitD / cur.d }
    var isFitted: Bool { lock.lock(); defer { lock.unlock() }; return fitted }

    /// Fit the whole map (or `idxs`) in view.
    func fit(animate: Bool = true, idxs: [Int]? = nil, padding: Float = 1.12) {
        lock.lock()
        guard count > 0 else { lock.unlock(); return }
        guard sizePt.x > 1, sizePt.y > 1 else { fitted = false; lock.unlock(); return }
        var b = MapBounds()
        if let idxs { for i in idxs where i < count { b.add(targetPosLocked(i)) } } else { for i in 0..<count { b.add(targetPosLocked(i)) } }
        guard !b.isEmpty else { lock.unlock(); return }
        let aspect = sizePt.x / sizePt.y
        let threeD = morphTo > 0.5
        if idxs == nil { fitD = b.fitDistance(aspect: aspect, padding: padding, threeD: threeD) }
        goal.t = b.center
        goal.d = idxs == nil ? fitD : max(b.fitDistance(aspect: aspect, padding: 1.4, threeD: threeD), fitD * 0.08)
        if !animate { cur = goal }
        fitted = true; vel = nil
        lock.unlock()
        kick()
    }

    /// Centre on a track, zooming in to at most 1/`zoom` of the whole view.
    func centerOn(_ i: Int, zoom: Float = 3.3, animate: Bool = true) {
        lock.lock()
        guard i < count else { lock.unlock(); return }
        let p = targetPosLocked(i)
        goal.t = p
        goal.d = min(goal.d, fitD / zoom)
        if !animate { cur = goal }
        vel = nil
        lock.unlock()
        kick()
    }

    func view() -> MapCamera { lock.lock(); defer { lock.unlock() }; return goal }
    func setView(_ v: MapCamera, animate: Bool = true) {
        lock.lock(); goal = v; if !animate { cur = v }; vel = nil; lock.unlock(); kick()
    }

    /// Pan by a screen delta in points (content follows the pointer). Immediate (1:1 with the fingers).
    func panBy(dx: CGFloat, dy: CGFloat) {
        lock.lock()
        let wpp = cur.worldPerPx(height: sizePt.y)
        let tilt = max(cos(cur.ph), 0.3)
        let move = -Float(dx) * wpp * cur.right + Float(dy) * wpp / tilt * cur.forward
        goal.t.x += move.x; goal.t.y += move.y
        cur.t.x += move.x; cur.t.y += move.y
        vel = nil
        lock.unlock()
        kick()
    }

    /// Zoom by `factor` (new distance / old) keeping the world point under `at` fixed (flat map) or about the centre
    /// (3D). `direct`: apply now (pinch, trackpad); else ease (mouse wheel, buttons).
    func zoom(by factor: Float, at p: CGPoint?, direct: Bool) {
        lock.lock()
        let base = direct ? cur : goal
        let nd = min(max(base.d * factor, fitD * 0.02), fitD * 3)
        let f = nd / base.d
        var g = goal
        g.d = nd
        if let p, morphTo < 0.5, sizePt.x > 1 {
            let wpp = base.worldPerPx(height: sizePt.y)
            let off = SIMD2<Float>(Float(p.x) - sizePt.x / 2, sizePt.y / 2 - Float(p.y)) * wpp
            let world = SIMD2(base.t.x, base.t.y) + off.x * base.right + off.y * base.forward
            let nt = world + (SIMD2(base.t.x, base.t.y) - world) * f
            g.t.x = nt.x; g.t.y = nt.y
        }
        goal = g
        if direct { cur.d = g.d; cur.t = g.t }
        vel = nil
        lock.unlock()
        kick()
    }

    /// Orbit (3D): azimuth and tilt deltas in radians. Immediate.
    func orbit(dth: Float, dph: Float) {
        lock.lock()
        goal.th += dth
        goal.ph = min(max(goal.ph + dph, 0), 1.45)
        cur.th = goal.th; cur.ph = goal.ph
        vel = nil
        lock.unlock()
        kick()
    }

    /// Momentum after a flick: screen velocity in points per second.
    func flick(vx: CGFloat, vy: CGFloat) {
        lock.lock()
        let wpp = cur.worldPerPx(height: sizePt.y)
        let tilt = max(cos(cur.ph), 0.3)
        vel = -Float(vx) * wpp * cur.right + Float(vy) * wpp / tilt * cur.forward
        lock.unlock()
        kick()
    }

    func stopMomentum() { lock.lock(); vel = nil; lock.unlock() }

    // MARK: - display link / render thread

    /// Called each time the canvas enters a window (switching back to Map, entering full screen...).
    /// A CAMetalLayer that already has a CAMetalDisplayLink throws (NSException) if its drawable
    /// settings change, so the layer is configured and linked once; re-attaching just resumes frames.
    func attach(layer l: CAMetalLayer) {
        lock.lock()
        if layer === l, link != nil { lock.unlock(); kick(); return }
        let old = link
        if let old { old.isPaused = true; paused = true; link = nil }
        layer = l
        lock.unlock()
        if let old { old.invalidate() }
        l.device = device
        l.pixelFormat = MapEngine.pixelFormat
        l.framebufferOnly = true
        l.isOpaque = true
        l.maximumDrawableCount = 3
        let dl = CAMetalDisplayLink(metalLayer: l)
        dl.delegate = self
        dl.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        dl.preferredFrameLatency = 2
        dl.isPaused = true
        dl.add(to: MapRenderThread.shared.runLoop, forMode: .default)
        lock.lock()
        if layer === l, link == nil {
            link = dl
            lock.unlock()
        } else {
            lock.unlock()
            dl.invalidate()
            return
        }
        kick()
    }

    deinit {
        link?.isPaused = true
        link?.invalidate()
        RuntimeWatchdog.shared.noteDisplayLinkActive("map", active: false, id: UInt(bitPattern: ObjectIdentifier(self)))
    }

    func detach() {
        let id = UInt(bitPattern: ObjectIdentifier(self))
        RuntimeWatchdog.shared.noteDisplayLinkActive("map", active: false, id: id)
        lock.lock()
        link?.isPaused = true; paused = true
        lock.unlock()
    }

    /// Something changed: make sure frames run.
    func kick() {
        let id = UInt(bitPattern: ObjectIdentifier(self))
        var woke = false
        lock.lock()
        if paused, !suspended, !occluded, let link, layer != nil {
            paused = false
            lastFrame = 0
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
            link.isPaused = false
            stats.resume()
            woke = true
        }
        lock.unlock()
        if woke { RuntimeWatchdog.shared.noteDisplayLinkActive("map", active: true, id: id) }
    }

    func metalDisplayLink(_ link: CAMetalDisplayLink, needsUpdate update: CAMetalDisplayLink.Update) {
        let id = UInt(bitPattern: ObjectIdentifier(self))
        let t0 = CACurrentMediaTime()
        RuntimeWatchdog.shared.noteDisplayLinkFrame("map", id: id, now: t0)
        let drawable = update.drawable
        let (moving, pulsing) = encodeFrame(into: drawable.texture, drawable: drawable, now: t0, target: update.targetPresentationTimestamp)
        stats.cpu(ms: (CACurrentMediaTime() - t0) * 1000)
        var pausedNow = false
        lock.lock()
        if !moving && CACurrentMediaTime() > settleUntil {
            if pulsing {
                link.preferredFrameRateRange = CAFrameRateRange(minimum: 24, maximum: 30, preferred: 30)
                stats.pause()
            } else if !paused {
                link.isPaused = true; paused = true; pausedNow = true
                stats.pause()
            }
        } else if pulsing {
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
            stats.resume()
        }
        lock.unlock()
        if pausedNow { RuntimeWatchdog.shared.noteDisplayLinkActive("map", active: false, id: id) }
        if moving, let cb = onViewChange { DispatchQueue.main.async { MainActor.assumeIsolated { cb() } } }
    }

    /// Advance animations and encode one frame. Returns (moving, pulsing).
    @discardableResult
    private func encodeFrame(into texture: MTLTexture, drawable: CAMetalDrawable?, now: CFTimeInterval, target: CFTimeInterval,
                             finalState: Bool = false, wait: Bool = false, isWarmUp: Bool = false) -> (Bool, Bool) {
        lock.lock()
        let dt = lastFrame == 0 ? 1.0 / 120 : min(now - lastFrame, 0.064)
        if !isWarmUp { lastFrame = now }
        var moving = false
        if finalState {
            trans = 1; transStart = nil; morph = morphTo; morphStart = nil; styleT = 1; styleStart = nil; cur = goal; vel = nil
        }
        if let s = transStart {
            let t = Float((now - s) / transDur)
            trans = MapGeometry.ease(t)
            if t >= 1 { trans = 1; transStart = nil } else { moving = true }
        }
        if let s = morphStart {
            let t = Float((now - s) / morphDur)
            morph = morphFrom + (morphTo - morphFrom) * MapGeometry.ease(t)
            if t >= 1 { morph = morphTo; morphStart = nil } else { moving = true }
        }
        if let s = styleStart {
            let t = Float((now - s) / styleDur)
            styleT = min(t, 1)
            if t >= 1 { styleT = 1; styleStart = nil } else { moving = true }
        }
        if var v = vel {
            let f = Float(exp(-dt / 0.26))
            goal.t.x += v.x * Float(dt); goal.t.y += v.y * Float(dt)
            cur.t.x = goal.t.x; cur.t.y = goal.t.y
            v *= f
            let wpp = cur.worldPerPx(height: sizePt.y)
            if simd_length(v) / max(wpp, 1e-9) < 20 { vel = nil } else { vel = v; moving = true }
        }
        let k = Float(1 - exp(-dt / 0.07))
        if !cur.settled(goal) { cur = cur.lerp(to: goal, k); moving = true } else { cur = goal }
        if moving { settleUntil = max(settleUntil, now + 0.45) }
        if ringsDirty { rebuildRingsLocked() }
        let pulsing = isPlaying && playingIndex != nil

        var u = Uniforms()
        let view = cur.view
        u.view = view
        u.viewProj = MapCamera.projection(aspect: sizePt.x / max(sizePt.y, 1)) * view
        u.res = SIMD2(Float(texture.width), Float(texture.height))
        u.viewPt = sizePt
        u.trans = trans; u.morph = morph; u.styleT = MapGeometry.ease(styleT)
        u.scale = u.res.x / max(sizePt.x, 1)
        u.dotPx = MapEngine.dot * min(u.scale, 2)
        u.zoom = min(max(pow(fitD / cur.d, 0.33), 0.85), 2.4)
        u.ref = cur.d
        u.glow = MapEngine.glow
        u.time = Float(now - born)
        u.zoomLevel = fitD / cur.d
        u.dt = finalState ? 10 : Float(dt)
        u.labelCount = Float(labelCount)
        let n = count
        let bufs = (bufFrom, buf2, buf3, bufStyleFrom, bufStyleTo, bufSizes)
        let rings = (bufRings, ringCount)
        let labels = (labelInfo, labelMembers, labelState, labelAtlas, labelCount)
        lock.unlock()

        guard inflight.wait(timeout: .now()) == .success else { return (moving, pulsing) }
        guard let cb = queue.makeCommandBuffer() else { inflight.signal(); return (moving, pulsing) }
        if labels.4 > 0, n > 0, let info = labels.0, let mem = labels.1, let st = labels.2, let ce = cb.makeComputeCommandEncoder() {
            ce.setComputePipelineState(labelKernel)
            ce.setBytes(&u, length: MemoryLayout<Uniforms>.stride, index: 0)
            ce.setBuffer(bufs.0, offset: 0, index: 1); ce.setBuffer(bufs.1, offset: 0, index: 2); ce.setBuffer(bufs.2, offset: 0, index: 3)
            ce.setBuffer(info, offset: 0, index: 4); ce.setBuffer(mem, offset: 0, index: 5); ce.setBuffer(st, offset: 0, index: 6)
            let w = min(256, labelKernel.maxTotalThreadsPerThreadgroup)
            ce.dispatchThreadgroups(MTLSize(width: 1, height: 1, depth: 1), threadsPerThreadgroup: MTLSize(width: w, height: 1, depth: 1))
            ce.endEncoding()
        }
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = texture
        rp.colorAttachments[0].loadAction = .dontCare
        rp.colorAttachments[0].storeAction = .store
        guard let re = cb.makeRenderCommandEncoder(descriptor: rp) else { inflight.signal(); return (moving, pulsing) }
        re.setRenderPipelineState(bgPipe)
        re.setFragmentBytes(&u, length: MemoryLayout<Uniforms>.stride, index: 0)
        re.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        if n > 0 {
            re.setVertexBytes(&u, length: MemoryLayout<Uniforms>.stride, index: 0)
            re.setFragmentBytes(&u, length: MemoryLayout<Uniforms>.stride, index: 0)
            re.setVertexBuffer(bufs.0, offset: 0, index: 1); re.setVertexBuffer(bufs.1, offset: 0, index: 2); re.setVertexBuffer(bufs.2, offset: 0, index: 3)
            re.setVertexBuffer(bufs.3, offset: 0, index: 4); re.setVertexBuffer(bufs.4, offset: 0, index: 5); re.setVertexBuffer(bufs.5, offset: 0, index: 6)
            var halo: Float = 1
            re.setRenderPipelineState(haloPipe)
            re.setVertexBytes(&halo, length: 4, index: 7)
            re.drawPrimitives(type: .point, vertexStart: 0, vertexCount: n)
            halo = 0
            re.setRenderPipelineState(corePipe)
            re.setVertexBytes(&halo, length: 4, index: 7)
            re.drawPrimitives(type: .point, vertexStart: 0, vertexCount: n)
            if let rb = rings.0, rings.1 > 0 {
                re.setRenderPipelineState(ringPipe)
                re.setVertexBuffer(rb, offset: 0, index: 4)
                re.drawPrimitives(type: .point, vertexStart: 0, vertexCount: rings.1)
            }
            if labels.4 > 0, let info = labels.0, let st = labels.2, let atlas = labels.3 {
                re.setRenderPipelineState(labelPipe)
                re.setVertexBuffer(info, offset: 0, index: 4)
                re.setVertexBuffer(st, offset: 0, index: 6)
                re.setFragmentTexture(atlas, index: 0)
                re.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: labels.4)
            }
        }
        re.endEncoding()
        let stats = self.stats
        let sem = self.inflight
        cb.addCompletedHandler { b in
            let g = (b.gpuEndTime - b.gpuStartTime) * 1000
            if g > 0 { stats.gpu(ms: g) }
            sem.signal()
        }
        if let drawable {
            drawable.addPresentedHandler { d in if d.presentedTime > 0 { stats.presented(d.presentedTime) } }
            cb.present(drawable)
        }
        cb.commit()
        if wait { cb.waitUntilCompleted() }
        return (moving, pulsing)
    }

    // MARK: - offscreen (snapshots, benchmarks)

    /// Render the final state of every animation into an image (snapshot mode: no display link, no window on screen).
    func renderImage() -> CGImage? {
        lock.lock()
        let s = sizePt, sc = scale
        lock.unlock()
        let w = Int(CGFloat(s.x) * CGFloat(sc)), h = Int(CGFloat(s.y) * CGFloat(sc))
        guard w > 0, h > 0 else { return nil }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: MapEngine.pixelFormat, width: w, height: h, mipmapped: false)
        d.usage = [.renderTarget, .shaderRead]
        d.storageMode = device.hasUnifiedMemory ? .shared : .managed
        guard let tex = device.makeTexture(descriptor: d) else { return nil }
        // Run the label fade to completion: a few frames with a long dt.
        for _ in 0..<3 { encodeFrame(into: tex, drawable: nil, now: CACurrentMediaTime(), target: 0, finalState: true, wait: true) }
        if d.storageMode == .managed, let cb = queue.makeCommandBuffer(), let bl = cb.makeBlitCommandEncoder() {
            bl.synchronize(resource: tex); bl.endEncoding(); cb.commit(); cb.waitUntilCompleted()
        }
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        tex.getBytes(&bytes, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0)
        let cs = CGColorSpace(name: CGColorSpace.sRGB)!
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        guard let provider = CGDataProvider(data: Data(bytes) as CFData) else { return nil }
        return CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4, space: cs, bitmapInfo: info,
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    /// Encode `frames` frames offscreen as fast as possible while everything animates (space morph, 2D→3D morph,
    /// orbit), returning CPU encode time and GPU time per frame (ms). Measures headroom independent of the display.
    func benchmark(frames: Int = 240) -> (cpu: [Double], gpu: [Double]) {
        lock.lock(); let s = sizePt, sc = scale; lock.unlock()
        let w = Int(CGFloat(s.x) * CGFloat(sc)), h = Int(CGFloat(s.y) * CGFloat(sc))
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: MapEngine.pixelFormat, width: max(w, 1), height: max(h, 1), mipmapped: false)
        d.usage = [.renderTarget]; d.storageMode = .private
        guard let tex = device.makeTexture(descriptor: d) else { return ([], []) }
        var cpu: [Double] = []
        let t0 = CACurrentMediaTime()
        restartTransitionsForBench(now: t0)
        lock.lock(); lastFrame = 0; lock.unlock()
        stats.reset()
        for k in 0..<frames {
            let t = t0 + Double(k) / 120
            orbit(dth: 0.004, dph: 0)
            let c0 = CACurrentMediaTime()
            encodeFrame(into: tex, drawable: nil, now: t, target: t, wait: k == frames - 1)
            cpu.append((CACurrentMediaTime() - c0) * 1000)
        }
        Thread.sleep(forTimeInterval: 0.05)
        return (cpu, stats.gpuSamples())
    }

    /// Start animations on the engine's clock (benchmark helper).
    func restartTransitionsForBench(now: CFTimeInterval) {
        lock.lock()
        transStart = now; trans = 0
        morphFrom = 0; morphTo = has3D ? 1 : 0; morphStart = now
        lock.unlock()
    }
}

// MARK: - render thread

/// One thread with a run loop for every map's display link (render work stays off the main thread).
final class MapRenderThread: Thread, @unchecked Sendable {
    static let shared: MapRenderThread = {
        let t = MapRenderThread()
        t.name = "summit.map.render"
        t.qualityOfService = .userInteractive
        t.start()
        t.ready.wait()
        return t
    }()
    private let ready = DispatchSemaphore(value: 0)
    private(set) var runLoop: RunLoop!

    override func main() {
        runLoop = RunLoop.current
        runLoop.add(NSMachPort(), forMode: .default)
        ready.signal()
        while true { autoreleasepool { _ = runLoop.run(mode: .default, before: .distantFuture) } }
    }
}

// MARK: - frame statistics

/// Rolling frame statistics: frame intervals (from presented times), CPU encode time, GPU time, hitches.
final class MapFrameStats: @unchecked Sendable {
    private let lock = NSLock()
    private var intervals: [Double] = [], cpuMs: [Double] = [], gpuMs: [Double] = []
    private var lastPresented: CFTimeInterval = 0
    private(set) var hitches = 0
    private(set) var frames = 0
    private var running = false
    private let cap = 600

    func resume() { lock.lock(); if !running { running = true; lastPresented = 0 }; lock.unlock() }
    func pause() { lock.lock(); running = false; lastPresented = 0; lock.unlock() }
    func cpu(ms: Double) { lock.lock(); push(&cpuMs, ms); lock.unlock() }
    func gpu(ms: Double) { lock.lock(); push(&gpuMs, ms); lock.unlock() }
    func presented(_ t: CFTimeInterval) {
        lock.lock(); defer { lock.unlock() }
        frames += 1
        if lastPresented > 0, running {
            let dt = (t - lastPresented) * 1000
            if dt < 100 {
                push(&intervals, dt)
                let budget = 1000.0 / Double(Self.maxFPSCache)
                if dt > budget * 1.5 { hitches += 1 }
            }
        }
        lastPresented = t
    }
    private func push(_ a: inout [Double], _ v: Double) { a.append(v); if a.count > cap { a.removeFirst(a.count - cap) } }

    /// The display's top refresh rate (set from the main thread when the map attaches to a window).
    nonisolated(unsafe) static var maxFPSCache = 60
    func gpuSamples() -> [Double] { lock.lock(); defer { lock.unlock() }; return gpuMs }

    struct Summary {
        var fps: Double, p50: Double, p95: Double, p99: Double, cpu: Double, cpu95: Double, gpu: Double, gpu95: Double, hitches: Int, frames: Int
        var text: String {
            String(format: "%.0f fps · frame p50 %.2f p95 %.2f p99 %.2f ms · CPU %.2f (p95 %.2f) · GPU %.2f (p95 %.2f) ms · %d hitches / %d frames",
                   fps, p50, p95, p99, cpu, cpu95, gpu, gpu95, hitches, frames)
        }
    }

    func summary() -> Summary {
        lock.lock(); defer { lock.unlock() }
        func pct(_ a: [Double], _ p: Double) -> Double {
            guard !a.isEmpty else { return 0 }
            let s = a.sorted(); return s[min(Int(Double(s.count) * p), s.count - 1)]
        }
        let mean = intervals.isEmpty ? 0 : intervals.reduce(0, +) / Double(intervals.count)
        return Summary(fps: mean > 0 ? 1000 / mean : 0, p50: pct(intervals, 0.5), p95: pct(intervals, 0.95), p99: pct(intervals, 0.99),
                       cpu: pct(cpuMs, 0.5), cpu95: pct(cpuMs, 0.95), gpu: pct(gpuMs, 0.5), gpu95: pct(gpuMs, 0.95),
                       hitches: hitches, frames: frames)
    }

    func reset() { lock.lock(); intervals = []; cpuMs = []; gpuMs = []; hitches = 0; frames = 0; lock.unlock() }
}

extension MapLabelSpec {
    /// Identity across rebuilds (same level + group).
    var key: String { "\(big ? "F" : "L"):\(family.map(String.init) ?? "-"):\(cluster.map(String.init) ?? "-")" }
}
