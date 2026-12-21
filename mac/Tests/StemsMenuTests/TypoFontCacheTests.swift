import AppKit
import Testing
@testable import SummitUI

/// [aklib] Typo.nsFont is called from draw() all over the AppKit ports: a cached lookup must stay cheap.
@MainActor @Suite struct TypoFontCacheTests {
    @Test(arguments: ["Inter", "Exo 2", "NoSuchFamily"]) func cachedLookupIsCheap(_ fam: String) {
        SummitFonts.register()
        _ = Typo.nsFont(fam, 12.5, weight: .medium)
        let n = 200_000
        let t0 = DispatchTime.now().uptimeNanoseconds
        var sink = 0
        for i in 0..<n { sink &+= Int(Typo.nsFont(fam, i & 1 == 0 ? 12.5 : 11, weight: .medium).pointSize) }
        let ns = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(n)
        print(String(format: "typo: nsFont %@ cached lookup %.0f ns/call (sink %d)", fam, ns, sink))
        #expect(ns < 1_000)
    }
    @Test func sameFontOnAndOffMain() async {
        SummitFonts.register()
        let fam = "Inter"
        let a = Typo.nsFont(fam, 13, weight: .semibold)
        let b = await Task.detached { Typo.nsFont(fam, 13, weight: .semibold) }.value
        #expect(a == b)
    }
}
