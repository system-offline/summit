// [downloads] The two sheets: "Find on Bandcamp / Beatport" (pick a match, add to cart) and "Connect" (SoundCloud:
// app key once, then sign in through the browser; Bandcamp: sign in on its own page in a web view). Both close on Esc.
import AppKit
import AuthenticationServices
import SummitKit
import SummitUI
import SwiftUI
import WebKit

// MARK: - find and cart

struct DLFindSheet: View {
    @Environment(AppModel.self) private var app
    @Bindable var m: DLModel

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline) {
                Text(DLS.findTitle(m.findItem?.title ?? "")).labelStyle(12, color: Tokens.tube, tracking: 1.6).lineLimit(1)
                Spacer()
                FlatButton(DLS.close, kind: .ghost, compact: true) { m.closeFind() }.keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 44)
            Hairline()
            if let it = m.findItem {
                HStack(spacing: 10) {
                    Text(DLS.looking).labelStyle(9.5)
                    DLServiceBadge(service: it.service, size: 16)
                    Text("\(it.artist) – \(it.title)").font(Typo.body(12.5)).foregroundStyle(Tokens.text).lineLimit(1)
                    Spacer()
                    Text(dlDuration(it.durationMs)).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                }
                .padding(.horizontal, Tokens.s4).frame(height: 34)
                Hairline(color: Tokens.lineSoft)
            }
            results
            if let e = m.findError {
                Hairline(color: Tokens.lineSoft)
                Text(e).font(Typo.body(12)).foregroundStyle(Tokens.danger).padding(.horizontal, Tokens.s4).padding(.vertical, 8).textSelection(.enabled)
            }
            Hairline()
            HStack(spacing: Tokens.s3) {
                ForEach(m.findResult?.links ?? [], id: \.self) { l in
                    if let u = URL(string: l.url) { FlatButton(DLS.searchOn(DLS.serviceName(l.service)), icon: "arrow.up.right", kind: .ghost, compact: true) { m.openInBrowser(u) } }
                }
                Spacer()
            }
            .padding(.horizontal, Tokens.s4).frame(height: 40)
        }
        .frame(minWidth: 720, idealWidth: 760, minHeight: 420, idealHeight: 520)
        .background(Tokens.bg)
    }

    @ViewBuilder private var results: some View {
        if m.findBusy {
            LoadingView(text: DLS.findSearching)
        } else if let r = m.findResult, !r.matches.isEmpty {
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(Array(r.matches.enumerated()), id: \.element.id) { i, s in
                        row(s, best: i == 0 && s.score >= 0.8)
                        Hairline(color: Tokens.lineSoft)
                    }
                    ForEach(r.errors, id: \.self) { e in
                        Text(e).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Tokens.s4).padding(.vertical, 6)
                    }
                }
            }
        } else {
            VStack(spacing: Tokens.s3) {
                Image(systemName: "magnifyingglass").font(.system(size: 20, weight: .light)).foregroundStyle(Tokens.faint)
                Text(DLS.findNone).font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func row(_ s: DLStoreMatch, best: Bool) -> some View {
        let carted = m.findItem?.carted.map { $0.service == s.service && $0.url != nil && $0.title.hasPrefix(s.title) } ?? false
        return HStack(spacing: 10) {
            DLServiceBadge(service: s.service, size: 22)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(s.mixName.map { "\(s.title) (\($0))" } ?? s.title).font(Typo.body(13)).foregroundStyle(Tokens.text).lineLimit(1)
                    if best { Text(DLS.bestMatch).labelStyle(9, color: Tokens.green, tracking: 1) }
                    if s.score < 0.7 { Text(DLS.likelyOther).labelStyle(9, color: Color(hex: 0xFFC46B), tracking: 1) }
                }
                Text(([s.artist, s.label ?? ""] + s.reasons).filter { !$0.isEmpty }.joined(separator: " · ")).font(Typo.body(11)).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            Spacer(minLength: Tokens.s3)
            Text(dlDuration(s.durationMs)).font(Typo.mono(11)).foregroundStyle(Tokens.faint)
            Text(price(s)).font(Typo.mono(11.5)).foregroundStyle(Tokens.text).frame(width: 64, alignment: .trailing)
            if carted {
                HStack(spacing: 4) {
                    Image(systemName: "checkmark").font(.system(size: 9, weight: .bold))
                    Text(DLS.inCartShort).font(Typo.label(10)).textCase(.uppercase).tracking(1)
                }
                .foregroundStyle(Tokens.green).frame(width: 120, alignment: .trailing)
            } else if m.cartBusy == s.id {
                ProgressView().controlSize(.small).scaleEffect(0.6).frame(width: 120, alignment: .trailing)
            } else {
                FlatButton(DLS.saveToBuy(s.service), icon: s.service == "bandcamp" ? "heart" : "cart.badge.plus", kind: best ? .primary : .outline, compact: true) { m.addToCart(s) }
                    .frame(width: 170, alignment: .trailing).disabled(m.cartBusy != nil)
            }
        }
        .padding(.horizontal, Tokens.s4).frame(height: 46)
        .opacity(s.score < 0.7 ? 0.75 : 1)
    }

    private func price(_ s: DLStoreMatch) -> String {
        guard let p = s.price else { return "" }
        let f = NumberFormatter()
        f.numberStyle = .currency
        f.currencyCode = s.currency ?? "USD"
        f.locale = Locale(identifier: "en_US")
        return f.string(from: NSNumber(value: p)) ?? "\(p)"
    }
}

// MARK: - connect

struct DLConnectSheet: View {
    @Bindable var m: DLModel
    let service: String
    @State private var step: DLAuthStep?
    @State private var needsKey = false
    @State private var clientID = ""
    @State private var clientSecret = ""
    @State private var pasted = ""
    @State private var busy = false
    @State private var error: String?
    @State private var opened = false
    @State private var web = DLWebAuth()

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                DLServiceBadge(service: service, size: 20)
                Text(DLS.connectTitle(DLS.serviceName(service))).labelStyle(12, color: Tokens.tube, tracking: 1.6)
                Spacer()
                if busy { ProgressView().controlSize(.small).scaleEffect(0.6) }
                FlatButton(DLS.close, kind: .ghost, compact: true) { m.connectService = nil }.keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 44)
            Hairline()
            Group {
                if service == "soundcloud" { soundcloud } else { bandcamp }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            if let error {
                Hairline(color: Tokens.lineSoft)
                Text(error).font(Typo.body(12)).foregroundStyle(Tokens.danger).padding(.horizontal, Tokens.s4).padding(.vertical, 8).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(minWidth: 620, idealWidth: service == "bandcamp" ? 760 : 620, minHeight: service == "bandcamp" ? 620 : 400)
        .background(Tokens.bg)
        .task { await begin() }
    }

    private func begin() async {
        guard let s = m.service else { return }
        let a = (try? await s.accounts(verify: false))?.first { $0.service == service }
        if a?.state == "needs_setup" { needsKey = true; return }
        busy = true
        defer { busy = false }
        do {
            let st = try await s.authBegin(service: service)
            step = st
            // The pretend services sign in at once.
            if st.authorizeURL == nil && st.loginURL == nil { await m.connected() }
        } catch {
            if (error as? DLError)?.code == "needs_setup" { needsKey = true } else { self.error = DLModel.plain(error) }
        }
    }

    // SoundCloud: key (once) → browser → back.
    @ViewBuilder private var soundcloud: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            if needsKey {
                Text(DLS.scSetup).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                if let r = step?.redirectURI {
                    Text(DLS.scRedirect).font(Typo.body(12)).foregroundStyle(Tokens.muted)
                    Text(r).font(Typo.mono(11.5)).foregroundStyle(Tokens.text).textSelection(.enabled)
                }
                DLField(label: DLS.clientID, text: $clientID)
                SecureField("", text: $clientSecret, prompt: Text(DLS.clientSecret).foregroundStyle(Tokens.faint))
                    .textFieldStyle(.plain).font(Typo.body(12.5)).padding(.horizontal, 6).frame(height: 22).background(Tokens.tint(0.03))
                    .overlay(alignment: .bottom) { Rectangle().fill(Tokens.line).frame(height: 1) }
                HStack {
                    FlatButton("soundcloud.com/you/apps", icon: "arrow.up.right", kind: .ghost, compact: true) { m.openInBrowser(URL(string: "https://soundcloud.com/you/apps")!) }
                    Spacer()
                    FlatButton(DLS.saveKey, kind: .primary) { saveKey() }.disabled(clientID.isEmpty || clientSecret.isEmpty || busy)
                }
            } else {
                Text(DLS.scOpenHelp).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                FlatButton(DLS.scOpen, icon: "arrow.up.right", kind: .primary) { openBrowser() }.disabled(step?.authorizeURL == nil)
                if opened {
                    Hairline(color: Tokens.lineSoft)
                    Text(DLS.scPaste).font(Typo.body(12)).foregroundStyle(Tokens.muted)
                    HStack {
                        DLField(label: "https://…", text: $pasted)
                        FlatButton(DLS.finish, compact: true) { complete(pasted) }.disabled(pasted.isEmpty || busy)
                    }
                }
            }
        }
        .padding(Tokens.s4)
    }

    private func saveKey() {
        guard let s = m.service else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await s.authConfigure(service: service, clientID: clientID.trimmingCharacters(in: .whitespaces), clientSecret: clientSecret.trimmingCharacters(in: .whitespaces))
                clientSecret = ""
                needsKey = false
                step = try await s.authBegin(service: service)
            } catch { self.error = DLModel.plain(error) }
        }
    }

    private func openBrowser() {
        guard let st = step, let u = st.authorizeURL.flatMap(URL.init(string:)), !m.scratch else { return }
        opened = true
        // A private scheme comes back through the system's sign-in session; anything else through the paste field
        // (or the service layer's own listener).
        if let scheme = st.callbackScheme, !scheme.hasPrefix("http") {
            web.start(url: u, scheme: scheme) { back in if let back { complete(back.absoluteString) } }
        } else {
            NSWorkspace.shared.open(u)
        }
    }

    private func complete(_ url: String) {
        guard let s = m.service else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await s.authComplete(service: service, callbackURL: url.trimmingCharacters(in: .whitespacesAndNewlines))
                await m.connected()
            } catch { self.error = DLModel.plain(error) }
        }
    }

    // Bandcamp: its own login page; when the session cookie appears, the cookies go to the service layer.
    @ViewBuilder private var bandcamp: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(DLS.bcHelp).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s3)
            Hairline(color: Tokens.lineSoft)
            if let st = step, let u = st.loginURL.flatMap(URL.init(string:)), !m.scratch {
                DLLoginWeb(url: u, domain: st.cookieDomain ?? "bandcamp.com", doneCookie: st.doneCookie ?? "identity") { cookies in
                    guard let s = m.service else { return }
                    Task {
                        do {
                            try await s.authSetCookies(service: service, cookies: cookies)
                            await m.connected()
                        } catch { self.error = DLModel.plain(error) }
                    }
                }
            } else {
                LoadingView(text: DLS.waitingSignIn)
            }
        }
    }
}

/// The system sign-in session (a browser sheet that hands back the app's private-scheme redirect).
@MainActor final class DLWebAuth: NSObject, ASWebAuthenticationPresentationContextProviding {
    private var session: ASWebAuthenticationSession?
    func start(url: URL, scheme: String, done: @escaping @MainActor (URL?) -> Void) {
        let s = ASWebAuthenticationSession(url: url, callbackURLScheme: scheme) { back, _ in
            Task { @MainActor in done(back) }
        }
        s.presentationContextProvider = self
        session = s
        s.start()
    }
    nonisolated func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        MainActor.assumeIsolated { NSApp.keyWindow ?? NSApp.windows.first ?? ASPresentationAnchor() }
    }
}

/// A web view on the service's login page with its own throw-away cookie store; reports the domain's cookies once
/// the "signed in" cookie exists. The password never passes through Summit.
struct DLLoginWeb: NSViewRepresentable {
    let url: URL
    let domain: String
    let doneCookie: String
    let done: ([[String: Any]]) -> Void

    func makeCoordinator() -> Coord { Coord(self) }

    func makeNSView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.websiteDataStore = .nonPersistent()
        let v = WKWebView(frame: .zero, configuration: cfg)
        v.navigationDelegate = context.coordinator
        v.load(URLRequest(url: url))
        return v
    }
    func updateNSView(_ v: WKWebView, context: Context) {}

    @MainActor final class Coord: NSObject, WKNavigationDelegate {
        let p: DLLoginWeb
        var sent = false
        init(_ p: DLLoginWeb) { self.p = p }

        func webView(_ v: WKWebView, didFinish navigation: WKNavigation!) {
            v.configuration.websiteDataStore.httpCookieStore.getAllCookies { [weak self] all in
                Task { @MainActor in
                    guard let self, !self.sent else { return }
                    let mine = all.filter { $0.domain.hasSuffix(self.p.domain) }
                    guard mine.contains(where: { $0.name == self.p.doneCookie && !$0.value.isEmpty }) else { return }
                    self.sent = true
                    self.p.done(mine.map { c in
                        var o: [String: Any] = ["name": c.name, "value": c.value, "domain": c.domain, "path": c.path, "secure": c.isSecure, "http_only": c.isHTTPOnly]
                        if let e = c.expiresDate { o["expires"] = Int(e.timeIntervalSince1970) }
                        return o
                    })
                }
            }
        }
    }
}
