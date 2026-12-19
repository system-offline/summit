import CoreVideo
import Foundation

// Show-video renderer (perform/video/RENDER.md). Everything here is offline: nothing runs unless a video job
// creates an `SVRRenderer`, and `releaseResources()` gives every byte back.

/// What to render and how good. Codable so a job can store exactly what made a file.
struct SVRSettings: Codable, Sendable, Equatable {
    enum PixelFormat: String, Codable, Sendable, CaseIterable {
        /// 8-bit BGRA (`kCVPixelFormatType_32BGRA`). HEVC Main / H.264, stills.
        case bgra8
        /// 10-bit RGB (`kCVPixelFormatType_ARGB2101010LEPacked`). VideoToolbox converts to 4:2:0 itself.
        case rgb10
        /// 10-bit 4:2:0 biplanar video range (`x420`): HEVC Main10's native input, no conversion in VideoToolbox.
        case yuv420_10
        /// 10-bit 4:2:2 biplanar video range (`x422`): HEVC Main 4:2:2 10.
        case yuv422_10

        var cvFormat: OSType {
            switch self {
            case .bgra8: kCVPixelFormatType_32BGRA
            case .rgb10: kCVPixelFormatType_ARGB2101010LEPacked
            case .yuv420_10: kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
            case .yuv422_10: kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange
            }
        }
        var isYUV: Bool { self == .yuv420_10 || self == .yuv422_10 }
        var bits: Int { self == .bgra8 ? 8 : 10 }
    }

    enum Tonemap: String, Codable, Sendable { case agx, aces }
    enum Resolution: Sendable { case p720, p1080, p1440, p2160 }

    var width = 1920
    var height = 1080
    /// Output frames per second: 120 (default) or 60. Any positive integer works.
    var fps = 120
    var pixelFormat = PixelFormat.bgra8

    /// Sub-frames accumulated per output frame across the open shutter (motion blur, anti-aliasing, haze and
    /// bokeh noise all converge with it). 1 = no motion blur.
    var temporalSamples = 6
    /// Beams in haze are marched at 1/this of the frame's width and height (2 or 4). At 4 the sampling grid shifts
    /// by a fraction of a cell every sub-frame, so the accumulated frame resolves as finely as at 2.
    var volumeDownscale = 4
    /// Steps of the haze march per light and sub-frame. The integration noise averages out over the sub-frames
    /// (and over the shifting grid), so the frame gets hazeSteps × temporalSamples samples.
    var hazeSteps = 8
    /// The haze seen in the floor: 1/this of the frame's size (4 or 8) and its own step count. The floor blurs it.
    var reflectionHazeDownscale = 8
    var reflectionHazeSteps = 8
    /// The floor's reflection is re-rendered every this many sub-frames. 1 = every one (default): at 2 the mirror
    /// image of LED pixels in a wet floor shimmers measurably more from frame to frame, for a gain under 10 %.
    var reflectionStride = 1
    /// Samples of the aperture per sub-frame in the depth-of-field gather.
    var dofTaps = 56
    /// Degrees of the frame interval the shutter is open (180 = half the frame time, the film look).
    var shutterAngle: Double = 180

    var tonemap = Tonemap.agx
    /// Exposure compensation in stops.
    var exposure: Float = 0
    /// 0 = off … 1 = designed amount … 2 = heavy.
    var bloom: Float = 1
    var flares: Float = 1
    var veilingGlare: Float = 1
    var depthOfField = true
    /// Aperture blades (bokeh shape): 0 = round, 5…9 = polygon.
    var apertureBlades = 7
    var grain: Float = 0.25
    var vignette: Float = 0.5
    /// 0 = dry matte floor … 1 = wet mirror.
    var wetFloor: Float = 0.6
    /// Haze 0 = off … 1 = show haze … 2 = thick.
    var haze: Float = 1

    /// Fastest strobe that reaches the screen, in flashes per second. Faster strobes in the show are re-timed to it.
    var strobeCapHz: Double = 10
    /// Photosensitive-safe: at most 3 flashes per second with softened edges and halved depth.
    var photosensitiveSafe = false

    /// Seed for everything random (grain, haze jitter).
    var seed: UInt32 = 1

    static func preset(_ r: Resolution, fps: Int = 120) -> SVRSettings {
        var s = SVRSettings()
        switch r {
        case .p720: (s.width, s.height) = (1280, 720)
        case .p1080: (s.width, s.height) = (1920, 1080)
        case .p1440: (s.width, s.height) = (2560, 1440)
        case .p2160: (s.width, s.height) = (3840, 2160)
        }
        s.fps = fps
        s.temporalSamples = 6
        return s
    }

    /// Fast draft for previews and tests.
    static var draft: SVRSettings {
        var s = SVRSettings.preset(.p720, fps: 60)
        s.temporalSamples = 2
        return s
    }

    var effectiveStrobeCap: Double { photosensitiveSafe ? min(strobeCapHz, 2.5) : strobeCapHz }
}

enum SVRError: Error, CustomStringConvertible {
    case noMetal, shader(String), show(String), edl(String), buffer(String)
    var description: String {
        switch self {
        case .noMetal: "no Metal device"
        case .shader(let s): "shader: \(s)"
        case .show(let s): "show: \(s)"
        case .edl(let s): "EDL: \(s)"
        case .buffer(let s): "pixel buffer: \(s)"
        }
    }
}
