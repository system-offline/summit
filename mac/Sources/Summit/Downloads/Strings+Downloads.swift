// [downloads] The Downloads page's words, English and Japanese.
import Foundation
import SummitUI

@MainActor
enum DLS {
    static var title: String { L("nav.downloads", en: "Downloads") }

    static func serviceName(_ s: String) -> String {
        switch s { case "soundcloud": return "SoundCloud"; case "bandcamp": return "Bandcamp"; case "beatport": return "Beatport"; default: return s.capitalized }
    }
    static func serviceTag(_ s: String) -> String {
        switch s { case "soundcloud": return "SC"; case "bandcamp": return "BC"; case "beatport": return "BP"; default: return String(s.prefix(2)).uppercased() }
    }

    // header
    static var check: String { L("dl.check", en: "Check") }
    static var checkTip: String { L("dl.checkTip", en: "Look at your lists again and compare them with your library") }
    static var sync: String { L("dl.sync", en: "Sync") }
    static var syncTip: String { L("dl.syncTip", en: "Read your lists again, compare them with your library, and pick up any file you saved") }
    static func openAll(_ n: Int) -> String { L("dl.openAll", en: "Open all {n}", ["n": n]) }
    static var openAllTip: String { L("dl.openAllTip", en: "Open each one's page in your browser. Click “download” there and save the zip: Summit unpacks it.") }
    static var openBoughtTip: String { L("dl.openBoughtTip", en: "Open its Bandcamp page. Click “download” there, choose ALAC and save the file to Downloads: Summit picks it up and unpacks it.") }
    static var boughtLine: String { L("dl.bought", en: "Bought · download on its page") }
    static var pastedLinks: String { L("dl.pastedLinks", en: "Pasted links") }
    static var pastedLinkLine: String { L("dl.pastedLine", en: "Pasted link · save the file from its page") }
    static var pastePrompt: String { L("dl.paste", en: "Paste a SoundCloud track link") }
    static var pasteTip: String { L("dl.pasteTip", en: "Opens the track's page. Download it there (or through its free-download link) and save the file to Downloads: Summit picks it up.") }
    static var notATrackLink: String { L("dl.notLink", en: "That doesn't look like a SoundCloud track link (soundcloud.com/artist/track)") }
    static func linkAlreadyHave(_ t: String) -> String { L("dl.linkHave", en: "Already in your library: {t}", ["t": t]) }
    static var setUp: String { L("dl.setUp", en: "Set up") }
    static var scNeedsSetup: String { L("dl.scNeedsSetup", en: "Needs setup: reading your likes and playlists takes your own SoundCloud app key, which SoundCloud gives to Artist Pro accounts. Until then, paste track links below.") }
    static func waitingN(_ n: Int) -> String { L("dl.waitingN", en: n == 1 ? "Waiting for 1 file you're saving" : "Waiting for {n} files you're saving", ["n": n]) }
    static var waitingHow: String { L("dl.waitingHow", en: "Save to Downloads, or drop the file here.") }
    static var searchPrompt: String { L("dl.search", en: "Filter") }
    static var options: String { L("dl.options", en: "Folders and options") }
    static var neverChecked: String { L("dl.never", en: "Not checked yet") }
    static func checkedAgo(_ s: String) -> String { L("dl.checkedAgo", en: "Checked {s}", ["s": s]) }
    static func libraryN(_ n: Int) -> String { L("dl.libraryN", en: "compared with {n} tracks in your library", ["n": n]) }
    static var mockBanner: String { L("dl.mock", en: "Demo lists (not your accounts). Nothing here touches SoundCloud, Bandcamp, Beatport or Apple Music.") }

    static var stepLists: String { L("dl.stepLists", en: "Reading your lists…") }
    static func stepReading(_ name: String, _ k: Int, _ n: Int) -> String { L("dl.stepReading", en: "Reading {name} ({k} of {n})…", ["name": name, "k": k, "n": n]) }
    static var stepMatching: String { L("dl.stepMatching", en: "Comparing with your library…") }

    // groups
    static func group(_ g: DLGroup) -> String {
        switch g {
        case .staged: return L("dl.g.staged", en: "Downloaded · clean up")
        case .syncing: return L("dl.g.syncing", en: "Downloading")
        case .handed: return L("dl.g.handed", en: "Sent to Apple Music")
        case .ready: return L("dl.g.ready", en: "Bought · get the files")
        case .needsYou: return L("dl.g.needsYou", en: "Needs you")
        case .unavailable: return L("dl.g.unavailable", en: "Not available")
        case .toBuy: return L("dl.g.toBuy", en: "To buy")
        case .have: return L("dl.g.have", en: "Already have")
        case .ignored: return L("dl.g.ignored", en: "Ignored")
        }
    }
    static func groupHelp(_ g: DLGroup) -> String {
        switch g {
        case .staged: return L("dl.h.staged", en: "Fix names and playlists, then send. Only these new files are changed.")
        case .syncing: return ""
        case .handed: return L("dl.h.handed", en: "Apple Music is importing these. Summit adds them to playlists and analyses them when they arrive.")
        case .ready: return L("dl.h.ready", en: "Bought on Bandcamp, not in your library. Open, click “download” there, save the zip: Summit unpacks it.")
        case .needsYou: return L("dl.h.needsYou", en: "Free downloads only you can click. Open one, save the file to Downloads (or drop it here): Summit picks it up.")
        case .unavailable: return L("dl.h.unavailable", en: "Streaming only. Find them on Bandcamp (add to your wishlist) or search Beatport.")
        case .toBuy: return L("dl.h.toBuy", en: "On your wishlist. Once bought, they move up to Bought.")
        case .have: return L("dl.h.have", en: "Matched to tracks in your library. Wrong match? Say it's a different version.")
        case .ignored: return L("dl.h.ignored", en: "Hidden on your request. Restore brings them back.")
        }
    }

    // row actions
    static var download: String { L("dl.download", en: "Download") }
    static func downloadAll(_ n: Int) -> String { L("dl.downloadAll", en: "Download all {n}", ["n": n]) }
    static var openPage: String { L("dl.open", en: "Open") }
    static var openPageTip: String { L("dl.openTip", en: "Open the download page in your browser. Save the file to Downloads and Summit picks it up.") }
    static var waitingFile: String { L("dl.waitingFile", en: "Waiting for the file…") }
    static func freeVia(_ gate: String) -> String { L("dl.freeVia", en: "Free via {g}", ["g": gate]) }
    static var freeOnPage: String { L("dl.freeOnPage", en: "Free on the track's page") }
    static var find: String { L("dl.find", en: "Find…") }
    static var findTip: String { L("dl.findTip", en: "Search Bandcamp and Beatport for this track") }
    static func inCart(_ s: String) -> String { L("dl.inCart", en: "Saved on {s}", ["s": s]) }
    static func wishlisted(_ s: String) -> String { L("dl.wishlisted", en: "On your {s} wishlist", ["s": s]) }
    static var openCart: String { L("dl.openCart", en: "Open it") }
    static func artistLinks(_ s: String) -> String { L("dl.artistLinks", en: "The artist links {s}", ["s": s]) }
    static var buyPage: String { L("dl.buyPage", en: "Open store page") }
    static var ignore: String { L("dl.ignore", en: "Ignore") }
    static var ignoreTip: String { L("dl.ignoreTip", en: "Hide this track from the list (you can bring it back)") }
    static var restore: String { L("dl.restore", en: "Restore") }
    static func restoreAll(_ n: Int) -> String { L("dl.restoreAll", en: n == 1 ? "Restore" : "Restore all {n}", ["n": n]) }
    static var different: String { L("dl.different", en: "Different version") }
    static var differentTip: String { L("dl.differentTip", en: "That's not the same track: stop matching it to this one") }
    static var sameTrack: String { L("dl.same", en: "Same track") }
    static var sameTip: String { L("dl.sameTip", en: "I already have this: it's that track") }
    static var retry: String { L("dl.retry", en: "Try again") }
    static var stop: String { L("dl.stop", en: "Stop") }
    static var showInLibrary: String { L("dl.showInLibrary", en: "Show in library") }
    static var openSourcePage: String { L("dl.openSource", en: "Open its page") }
    static var queued: String { L("dl.queued", en: "Queued") }
    static var downloadFailed: String { L("dl.failed", en: "The download didn't finish") }
    static var inWishlist: String { L("dl.inWishlist", en: "Not bought yet") }
    static var waitingMusic: String { L("dl.waitingMusic", en: "Waiting for Apple Music") }

    // matching, explained
    static func why(_ w: DLWhy, imported: Bool) -> String {
        if imported { return L("dl.why.imported", en: "added by Summit") }
        if w.user { return L("dl.why.user", en: "you said it's this track") }
        if w.isrc { return L("dl.why.isrc", en: "same ISRC") }
        var parts: [String] = []
        let t = w.title == "exact" ? L("dl.why.title", en: "same title") : L("dl.why.titleFuzzy", en: "title nearly the same")
        switch w.artist {
        case "same": parts.append(L("dl.why.artist", en: "{t} + artist", ["t": t]))
        case "partial": parts.append(L("dl.why.artistPartial", en: "{t} + one of the artists", ["t": t]))
        case "remixer": parts.append(L("dl.why.remixer", en: "{t} + remixer", ["t": t]))
        default: parts.append(L("dl.why.noArtist", en: "{t}, artist unknown", ["t": t]))
        }
        if w.version == "cut" { parts.append(L("dl.why.cut", en: "another cut")) }
        if w.version == "different" { parts.append(L("dl.why.otherVersion", en: "another version")) }
        if let a = w.remoteMs, let b = w.localMs, a > 0, b > 0 { parts.append("\(dlDuration(a)) vs \(dlDuration(b))") }
        return parts.joined(separator: ", ")
    }
    static func matched(_ s: String) -> String { L("dl.matched", en: "matched: {s}", ["s": s]) }
    static func similar(_ s: String) -> String { L("dl.similar", en: "In your library: {s}", ["s": s]) }
    static func moreSimilar(_ n: Int) -> String { L("dl.moreSimilar", en: "+{n} similar", ["n": n]) }
    static var similarTitle: String { L("dl.similarTitle", en: "Similar tracks in your library") }

    // toasts
    static func ignoredToast(_ n: Int) -> String { L("dl.t.ignored", en: n == 1 ? "Ignored" : "Ignored {n} tracks", ["n": n]) }
    static func restoredToast(_ n: Int) -> String { L("dl.t.restored", en: n == 1 ? "Restored" : "Restored {n} tracks", ["n": n]) }
    static func droppedToast(_ n: Int, _ matched: Int) -> String {
        matched > 0 ? L("dl.t.dropped", en: "{m} matched to tracks waiting for a file", ["m": matched])
            : L("dl.t.droppedNone", en: "{n} added to the inbox; none matched a track that's waiting yet", ["n": n])
    }
    static var differentToast: String { L("dl.t.different", en: "Marked as a different version. Summit will remember.") }
    static var sameToast: String { L("dl.t.same", en: "Marked as already in your library. Summit will remember.") }
    static func discardedToast(_ n: Int) -> String { L("dl.t.discarded", en: n == 1 ? "Download discarded" : "{n} downloads discarded", ["n": n]) }
    static func cartToast(_ result: String, _ store: String) -> String {
        switch result {
        case "added": return L("dl.t.cart", en: "Saved on {s}", ["s": store])
        case "already_in_cart": return L("dl.t.cartAlready", en: "Already saved on {s}", ["s": store])
        case "wishlisted": return L("dl.t.wishlisted", en: "Added to your {s} wishlist", ["s": store])
        default: return L("dl.t.cartOpen", en: "Opened the {s} page: click Buy there", ["s": store])
        }
    }

    // pipeline strip
    static func downloadingN(_ done: Int, _ n: Int) -> String { L("dl.p.downloading", en: "Downloading {d} of {n}", ["d": done, "n": n]) }
    static func stagedN(_ n: Int) -> String { L("dl.p.staged", en: n == 1 ? "1 download ready to clean up" : "{n} downloads ready to clean up", ["n": n]) }
    static func sendN(_ n: Int) -> String { L("dl.p.send", en: "Send {n} to Apple Music", ["n": n]) }
    static var sendTip: String { L("dl.p.sendTip", en: "Write the names into the new files and hand them to Apple Music. Summit then adds them to playlists and analyses them.") }
    static func sendSelected(_ n: Int) -> String { L("dl.p.sendSel", en: "Send selected ({n})", ["n": n]) }
    static func importing(_ d: Int, _ n: Int) -> String { L("dl.p.importing", en: "Apple Music is importing: {d} of {n} in your library", ["d": d, "n": n]) }
    static var musicClosed: String { L("dl.p.musicClosed", en: "Music isn't open, so the files are waiting.") }
    static var openMusic: String { L("dl.p.openMusic", en: "Open Music") }
    static func added(_ n: Int) -> String { L("dl.p.added", en: "{n} added", ["n": n]) }
    static func analysing(_ d: Int, _ n: Int) -> String { L("dl.p.analysing", en: "analysing {d}/{n}", ["d": d, "n": n]) }
    static var analysed: String { L("dl.p.analysed", en: "analysed") }
    static func inPlaylists(_ s: String) -> String { L("dl.p.inPlaylists", en: "in {s}", ["s": s]) }
    static func notAdded(_ n: Int) -> String { L("dl.p.notAdded", en: "{n} not added", ["n": n]) }
    static var dismiss: String { L("dl.dismiss", en: "Hide") }

    // rekordbox
    static var rbQuestion: String { L("dl.rb.q", en: "And rekordbox?") }
    static var rbTitle: String { L("dl.rb.title", en: "How new tracks reach rekordbox") }
    static var rbBody: String {
        L("dl.rb.body2",
          en: "Summit never touches rekordbox's database. Apple Music imports the new files, so they show up in rekordbox's iTunes view after you press its refresh arrow (with “Add to Apple Music playlists” on, in their playlists too). Or export from Summit: playlists with grids and cues, to a USB stick or as rekordbox XML.")
    }

    // sources column
    static var allLists: String { L("dl.allLists", en: "All lists") }
    static func newN(_ n: Int) -> String { L("dl.newN", en: "{n} new", ["n": n]) }
    static var connect: String { L("dl.connect", en: "Connect") }
    static var signOut: String { L("dl.signOut", en: "Sign out") }
    static var signInAgain: String { L("dl.signInAgain", en: "Sign in again") }
    static func connectedAs(_ u: String) -> String { L("dl.connectedAs", en: "connected as {u}", ["u": u]) }
    static var searchOnly: String { L("dl.searchOnly", en: "store search, no sign-in needed") }
    static var notConnected: String { L("dl.notConnected", en: "not connected") }
    static var followTip: String { L("dl.followTip", en: "Follow this list: its tracks are compared with your library") }
    static func listKind(_ k: String) -> String {
        switch k {
        case "likes": return L("dl.k.likes", en: "Likes")
        case "purchases", "collection": return L("dl.k.purchases", en: "Purchases")
        case "wishlist": return L("dl.k.wishlist", en: "Wishlist")
        case "links": return pastedLinks
        default: return k
        }
    }
    static func goesTo(_ p: String) -> String { L("dl.goesTo", en: "New tracks go to the playlist “{p}”", ["p": p]) }
    static var playlistFor: String { L("dl.playlistFor", en: "Playlist for new tracks") }
    static var noPlaylist: String { L("dl.noPlaylist", en: "No playlist") }

    // empty states
    static var emptyTitle: String { L("dl.e.title", en: "What have you liked or bought that you never downloaded?") }
    static var emptySC: String { L("dl.e.sc", en: "Likes and playlists need your own SoundCloud app key (Artist Pro accounts). Without one, paste track links below.") }
    static var emptyBC: String { L("dl.e.bc", en: "Connect Bandcamp to see what you've bought that isn't in your library, and get it in with a couple of clicks.") }
    static var emptyBP: String { L("dl.e.bp", en: "For tracks with no download, Summit opens the right Beatport search in your browser.") }
    static var emptyHow: String { L("dl.e.how", en: "Sync shows what's missing. You save the files in your browser; Summit picks them up, you tidy the names here, and it hands them to Apple Music, adds them to playlists and analyses them.") }
    static var pickTitle: String { L("dl.e.pick", en: "Tick the lists to follow") }
    static var pickMsg: String { L("dl.e.pickMsg", en: "On the left: your likes, playlists, purchases and wishlist. Summit compares each ticked list with your library and shows what's missing.") }
    static var allHaveTitle: String { L("dl.e.allHave", en: "You're up to date") }
    static var allHaveMsg: String { L("dl.e.allHaveMsg", en: "Everything in the lists you follow is already in your library.") }
    static var noServiceTitle: String { L("dl.e.noService", en: "Downloads aren't part of this build yet") }
    static var noServiceMsg: String { L("dl.e.noServiceMsg", en: "The SoundCloud / Bandcamp / Beatport connection isn't in this version of Summit's engine.") }
    static var nothingMatches: String { L("dl.e.filter", en: "Nothing matches the filter") }

    // cleanup
    static var fTitle: String { L("dl.c.title", en: "Title") }
    static var fMix: String { L("dl.c.mix", en: "Mix name") }
    static var fArtist: String { L("dl.c.artist", en: "Artist") }
    static var addPlaylist: String { L("dl.c.addPlaylist", en: "Add to a playlist") }
    static var newPlaylist: String { L("dl.c.newPlaylist", en: "New playlist…") }
    static var newPlaylistPrompt: String { L("dl.c.newPlaylistPrompt", en: "Playlist name") }
    static var discard: String { L("dl.c.discard", en: "Discard this download") }
    static var resetNames: String { L("dl.c.reset", en: "Use the source's names") }
    static var dropArt: String { L("dl.c.dropArt", en: "Drop an image here to change the cover") }
    static func bulk(_ n: Int) -> String { L("dl.c.bulk", en: "{n} selected", ["n": n]) }
    static var keys: String { L("dl.c.keys", en: "↑↓ move · ⇧ select more · Return send · ⌫ discard · Tab next field") }
    static var listKeys: String { L("dl.keys", en: "↑↓ move · Return does the row's action · I ignore · ⌘A all") }

    // find sheet
    static func findTitle(_ t: String) -> String { L("dl.f.title", en: "Find “{t}”", ["t": t]) }
    static var findSearching: String { L("dl.f.searching", en: "Searching Bandcamp…") }
    static var findNone: String { L("dl.f.none", en: "Bandcamp doesn't have it under this name. Try the stores' own search below.") }
    static func saveToBuy(_ service: String) -> String {
        service == "bandcamp" ? L("dl.f.wish", en: "Add to wishlist") : L("dl.f.add", en: "Save to buy")
    }
    static var inCartShort: String { L("dl.f.inCart", en: "Saved") }
    static var bestMatch: String { L("dl.f.best", en: "best match") }
    static var likelyOther: String { L("dl.f.other", en: "probably something else") }
    static func searchOn(_ s: String) -> String { L("dl.f.searchOn", en: "Search on {s}", ["s": s]) }
    static var close: String { L("dl.close", en: "Close") }
    static var looking: String { L("dl.f.looking", en: "Looking for") }

    // connect sheet
    static func connectTitle(_ s: String) -> String { L("dl.cn.title", en: "Connect {s}", ["s": s]) }
    static var scSetup: String { L("dl.cn.scSetup", en: "SoundCloud gives each app its own key. Register an app at soundcloud.com/you/apps (SoundCloud currently asks for an Artist Pro plan for this), then paste its Client ID and Client Secret here. They are kept in your Mac's Keychain. Summit only reads your likes and playlists: SoundCloud's terms don't let an app download, so free downloads open in your browser.") }
    static var scRedirect: String { L("dl.cn.scRedirect", en: "When SoundCloud asks for a redirect address, use:") }
    static var clientID: String { L("dl.cn.clientID", en: "Client ID") }
    static var clientSecret: String { L("dl.cn.clientSecret", en: "Client Secret") }
    static var saveKey: String { L("dl.cn.save", en: "Save and continue") }
    static var scOpen: String { L("dl.cn.scOpen", en: "Sign in with SoundCloud") }
    static var scOpenHelp: String { L("dl.cn.scOpenHelp", en: "Your browser opens SoundCloud. Allow Summit there and you come back here by yourself.") }
    static var scPaste: String { L("dl.cn.scPaste", en: "Didn't come back? Paste the address your browser ended on:") }
    static var finish: String { L("dl.cn.finish", en: "Finish") }
    static var bcHelp: String { L("dl.cn.bcHelp", en: "Sign in to Bandcamp below. Summit keeps only the session (in your Keychain), never your password.") }
    static var waitingSignIn: String { L("dl.cn.waiting", en: "Waiting for you to sign in…") }
    static var connectedDone: String { L("dl.cn.done", en: "Connected") }

    // options
    static var optTitle: String { L("dl.o.title", en: "Downloads") }
    static var optHandoff: String { L("dl.o.handoff", en: "Hand new files to Apple Music through") }
    static var optHandoffHelp: String { L("dl.o.handoffHelp", en: "Music's “Automatically Add to Music” folder. Summit only ever moves its own new downloads into it; nothing already in your library is touched.") }
    static var choose: String { L("dl.o.choose", en: "Choose…") }
    static var reset: String { L("dl.o.reset", en: "Use Music's folder") }
    static var optMusicPlaylists: String { L("dl.o.musicPlaylists", en: "Add new tracks to Apple Music playlists") }
    static var optMusicPlaylistsHelp: String { L("dl.o.musicPlaylistsHelp", en: "After Music imports them, the new tracks are added to playlists of the same names there (made if missing), so rekordbox's iTunes view shows them in playlists. Only these new tracks are added; nothing is removed or reordered. macOS asks once to let Summit control Music.") }
    static var optWatchDownloads: String { L("dl.o.watchDownloads", en: "Pick up free downloads saved to my Downloads folder") }
    static var optWatchDownloadsHelp: String { L("dl.o.watchDownloadsHelp", en: "Only files that match a track you opened from here are copied. The original stays where you saved it.") }
    static var optStaging: String { L("dl.o.staging", en: "Downloads wait here until you send them") }
    static var reveal: String { L("dl.o.reveal", en: "Show in Finder") }
    static var scratchNote: String { L("dl.o.scratch", en: "Test run: a scratch folder and a stand-in for Music are used. Apple Music is not involved.") }
    static var handoffScratchRefused: String { L("dl.o.scratchRefused", en: "A test run can't hand files to the real Music folder.") }
    static func handoffMissing(_ p: String) -> String { L("dl.o.missing", en: "The folder “{p}” doesn't exist. Open Music once, or choose the folder in Folders and options.", ["p": p]) }
    static func musicPlaylistProblem(_ e: String) -> String { L("dl.o.musicProblem", en: "Apple Music playlists: {e}", ["e": e]) }
}
