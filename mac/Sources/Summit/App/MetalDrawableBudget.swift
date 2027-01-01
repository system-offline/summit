import CoreGraphics
import Foundation

/// Shared pixel budget for live `CAMetalLayer` drawables (ADR-0013).
/// Caps live backing pixels at 1920x1080 (2,073,600 px) while preserving aspect ratio
/// so external 4K/5K/6K displays do not multiply GPU and WindowServer IOSurface bandwidth 4x+.
enum MetalDrawableBudget {
    static let maxLivePixels = 2_073_600

    static func cappedSize(bounds: CGSize, scale: CGFloat, maxPixels: Int = maxLivePixels) -> CGSize {
        let s = max(scale.isFinite ? scale : 1, 0.5)
        let rawW = max(bounds.width.isFinite ? bounds.width * s : 1, 1)
        let rawH = max(bounds.height.isFinite ? bounds.height * s : 1, 1)
        guard maxPixels > 0, rawW * rawH > Double(maxPixels) else {
            return CGSize(width: max(1, rawW.rounded(.down)), height: max(1, rawH.rounded(.down)))
        }
        let k = sqrt(Double(maxPixels) / (rawW * rawH))
        return CGSize(width: max(1, (rawW * k).rounded(.down)), height: max(1, (rawH * k).rounded(.down)))
    }
}
