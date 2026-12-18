import Foundation
import Testing
@testable import SummitKit

func fixture(_ name: String) throws -> Data {
    let url = try #require(Bundle.module.url(forResource: name, withExtension: "json", subdirectory: "Fixtures"))
    return try Data(contentsOf: url)
}

@Suite struct ModelDecoding {
    @Test func library() throws {
        let p = try JSONDecoder().decode(LibraryPayload.self, from: fixture("library"))
        #expect(p.tracks.count > 1000)
        #expect(p.tracks.enumerated().allSatisfy { $0.offset == $0.element.index })
        #expect(!p.playlists.isEmpty)
        #expect(p.spaces[p.defaultSpace]?.x.count == p.tracks.count)
        #expect(p.spaceList.contains { $0.key == p.defaultSpace })
        let liked = Set(p.tracks.filter(\.liked).map(\.id))
        #expect(Set(p.liked) == liked)
        #expect(p.tracks.contains { $0.no == nil } && p.tracks.contains { $0.no != nil })
    }

    @Test func playlistsAndFolders() throws {
        let p = try JSONDecoder().decode([Playlist].self, from: fixture("playlists"))
        let f = try JSONDecoder().decode([Folder].self, from: fixture("folders"))
        #expect(!p.isEmpty && !f.isEmpty)
        #expect(p.contains { $0.isRekordboxMirror })
        #expect(p.allSatisfy { $0.version >= 0 })
    }

    @Test func smallReplies() throws {
        let pend = try JSONDecoder().decode(PendingInfo.self, from: fixture("pending"))
        #expect(pend.job.running == false)
        let s = try JSONDecoder().decode(StreamInfo.self, from: fixture("stream_info"))
        #expect(s.coverage["high"] != nil)
        let v = try JSONDecoder().decode(VersionInfo.self, from: fixture("version"))
        #expect(v.version.hasPrefix("0.1."))
        let hits = try JSONDecoder().decode([SearchHit].self, from: fixture("search"))
        #expect(hits.count == 10)
        let info = try JSONDecoder().decode(TrackInfo.self, from: fixture("track_info"))
        #expect(info.track.file?.hasPrefix("/") == true)
        #expect(info.loudness?["lufs"]?.double != nil)
    }

    @Test func jsonValueRoundTrip() throws {
        let v: JSONValue = ["a": 1, "b": [true, nil, "x"], "c": ["d": 2.5]]
        let back = try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(v))
        #expect(back == v)
        #expect(back["c"]?["d"]?.double == 2.5)
    }

    @Test func durationFormat() {
        #expect(Track.format(seconds: 205) == "3:25")
        #expect(Track.format(seconds: 3725) == "1:02:05")
        #expect(Track.format(seconds: .nan) == "–:––")
    }

    @Test func errorMessagesArePlain() {
        #expect(SummitError.unreachable(server: "127.0.0.1:8766").message.contains("Start it"))
        #expect(SummitError.http(status: 404, detail: "no such playlist").message == "no such playlist.")
        #expect(APIClient.detail(Data(#"{"detail":"Wrong code"}"#.utf8)) == "Wrong code")
        #expect(APIClient.detail(Data("<!DOCTYPE html><p>x".utf8)) == nil)
    }
}

// [beatlab] Static grid fit: only a static grid derived from a tempo-mapped grid has one, and only a poor one warns.
@Suite struct StaticGridFit {
    func info(_ grids: String) throws -> PerformTrackInfo {
        try JSONDecoder().decode(PerformTrackInfo.self, from: Data(#"{"id":"a","path":"/x.mp3","exists":true,"bpm":126,"hotcues":[],"grids":\#(grids),"sync_grid":"static"}"#.utf8))
    }

    @Test func poorFitWarns() throws {
        let t = try info(#"{"static":{"bpm":126.28,"first_beat":0.04,"beats_per_bar":4,"markers":[],"confidence":0.07,"source":"analyzed_static"},"dynamic":{"bpm":126,"markers":[]},"mode":"static"}"#)
        #expect(t.staticGridFit == 0.07)
        #expect(t.poorStaticGridFit == 0.07)
    }

    @Test func goodFitDoesNot() throws {
        let t = try info(#"{"static":{"bpm":113.2,"first_beat":0.1,"markers":[],"confidence":0.74,"source":"analyzed_static"},"dynamic":{"bpm":113,"markers":[]},"mode":"static"}"#)
        #expect(t.staticGridFit == 0.74)
        #expect(t.poorStaticGridFit == nil)
    }

    @Test func constantTrackIsNeverDimmed() throws {
        // the active grid has no markers: it is the static grid; its confidence is the tracker's, not a fit
        let t = try info(#"{"static":{"bpm":128,"first_beat":0.25,"markers":[],"confidence":0.2,"source":"analyzed"},"dynamic":null,"mode":"static"}"#)
        #expect(t.staticGridFit == nil && t.poorStaticGridFit == nil)
        #expect(try info("null").poorStaticGridFit == nil)
        // a stored static grid without a measured fit
        let old = try info(#"{"static":{"bpm":128,"first_beat":0.25,"markers":[],"confidence":null,"source":"analyzed_static"},"dynamic":null,"mode":"static"}"#)
        #expect(old.poorStaticGridFit == nil)
    }
}
