import Foundation

// Display titles. When a file has no title tag the service falls back to the file name, which can carry an audio
// extension and a recorder's timestamp ("Blue Sky.wav 01-23-53-817"). Show "Blue Sky" instead. The stored title is
// untouched (search, playlists and sync keep using it).

public extension Track {
    /// The title to show in lists: without a file extension or trailing timestamp left over from a file name.
    var displayTitle: String { Track.cleanTitle(title) }

    static func cleanTitle(_ t: String) -> String {
        var s = t.trimmingCharacters(in: .whitespaces)
        // "… 01-23-53-817" / "… 20-31-41" at the end
        if let r = s.range(of: #"\s+\d{1,2}-\d{2}-\d{2}(-\d{1,4})?$"#, options: .regularExpression) { s.removeSubrange(r) }
        // ".wav", ".mp3", ".aif" … at the end
        if let r = s.range(of: #"\.(wav|wave|mp3|aiff?|flac|m4a|aac|ogg|opus|alac|mp4)$"#, options: [.regularExpression, .caseInsensitive]) {
            s.removeSubrange(r)
        }
        s = s.trimmingCharacters(in: .whitespaces)
        return s.isEmpty ? t : s
    }
}
