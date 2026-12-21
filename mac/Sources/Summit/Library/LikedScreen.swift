import SwiftUI

/// Liked songs, newest first: the Library on its Liked tab (sidebar "Liked", with its count). The shell shows
/// LibraryScreen for both routes so the same view (and its tables) stays alive when switching.
struct LikedScreen: View {
    var body: some View { LibraryScreen() }
}
