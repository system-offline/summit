import SummitKit
import SwiftUI

/// Cover art for a track from `ArtCache`, decoded off main; a quiet placeholder while loading or when there is none.
public struct ArtView: View {
    let id: String?
    let size: CGFloat
    let cache: ArtCache?
    @Environment(\.displayScale) private var scale
    @State private var image: CGImage?
    @State private var loadedID: String?

    public init(id: String?, size: CGFloat, cache: ArtCache?) { self.id = id; self.size = size; self.cache = cache }

    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ZStack {
            Rectangle().fill(Tokens.raised)
            if let image, loadedID == id {
                Image(decorative: image, scale: 1).resizable().interpolation(.high).aspectRatio(contentMode: .fill)
            } else {
                Image(systemName: "music.note").font(.system(size: size * 0.32, weight: .light)).foregroundStyle(Tokens.faint)
            }
        }
        .frame(width: size, height: size)
        .clipped()
        .task(id: id) {
            guard let id, let cache else { image = nil; return }
            let px = Int(size * scale)
            if let hit = cache.cached(id, pixels: px) { image = hit; loadedID = id; return }
            let img = await cache.image(id, pixels: px)
            guard !Task.isCancelled else { return }
            image = img; loadedID = id
        }
    }
}
