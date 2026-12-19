import AppKit
import AuthenticationServices
import SummitUI
import SwiftUI
import WebKit

// [sources] The two sign-in flows of perform/sources (`sources.auth.begin` says which one a service uses):
//
// - SoundCloud: OAuth in the system's browser sheet (`SourcesSignIn.oauth`). Returns the callback URL for
//   `sources.auth.complete`.
// - Bandcamp: its own login page in a web view (`SourcesWebSignInSheet`). When the session cookie appears, the
//   cookies are handed back for `sources.auth.set_cookies`.
//
// Neither keeps anything: the web view's data store is in memory only, and the cookies go straight to the core,
// which puts them in the Keychain. Nothing here logs a URL, a cookie or a token.

@MainActor
enum SourcesSignIn {
    /// Run an OAuth sign-in in the system browser sheet. Returns the full callback URL, or nil when the user
    /// closed the sheet.
    static func oauth(authorizeURL: String, callbackScheme: String) async throws -> String? {
        guard let url = URL(string: authorizeURL), url.scheme == "https" else { throw SourcesSignInError.badURL }
        let anchor = SourcesAnchor()
        return try await withCheckedThrowingContinuation { cont in
            let s = ASWebAuthenticationSession(url: url, callbackURLScheme: callbackScheme) { callback, error in
                _ = anchor // keep the presentation anchor alive until the sheet is gone
                if let callback {
                    cont.resume(returning: callback.absoluteString)
                } else if let e = error as? ASWebAuthenticationSessionError, e.code == .canceledLogin {
                    cont.resume(returning: nil)
                } else {
                    cont.resume(throwing: SourcesSignInError.failed)
                }
            }
            s.presentationContextProvider = anchor
            // The user's own browser session: usually already signed in to SoundCloud.
            s.prefersEphemeralWebBrowserSession = false
            if !s.start() { cont.resume(throwing: SourcesSignInError.failed) }
        }
    }
}

enum SourcesSignInError: Error {
    case badURL, failed

    /// Plain words for the page.
    @MainActor var words: String {
        switch self {
        case .badURL: L("src.signin.badURL", en: "The sign-in address is not usable.", ja: "サインイン用のアドレスが正しくありません。")
        case .failed: L("src.signin.failed", en: "The sign-in window could not be opened.", ja: "サインイン ウインドウを開けませんでした。")
        }
    }
}

private final class SourcesAnchor: NSObject, ASWebAuthenticationPresentationContextProviding {
    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        MainActor.assumeIsolated { NSApp.keyWindow ?? NSApp.mainWindow ?? ASPresentationAnchor() }
    }
}

/// A service's own login page. Calls `onDone` with the site's cookies once `doneCookie` exists; Esc or Cancel
/// calls `onCancel`. Present it in a `.sheet`.
struct SourcesWebSignInSheet: View {
    let title: String
    let loginURL: String
    /// Only cookies of this domain (and its subdomains) are handed back.
    let cookieDomain: String
    let doneCookie: String
    /// Each cookie as `sources.auth.set_cookies` wants it: name, value, domain, path, expires (unix seconds).
    let onDone: ([[String: Any]]) -> Void
    let onCancel: () -> Void

    @State private var loading = true
    @State private var host = ""

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Tokens.s3) {
                Text(title).font(Typo.body(13, .medium)).foregroundStyle(Tokens.text)
                // Where the page really is, so a sign-in form is never typed into blind.
                Text(host).font(Typo.mono(11.5)).foregroundStyle(Tokens.muted).lineLimit(1)
                if loading { ProgressView().controlSize(.small) }
                Spacer(minLength: Tokens.s3)
                FlatButton(L("cancel", en: "Cancel", ja: "キャンセル"), compact: true, action: onCancel)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, Tokens.s4).frame(height: 40)
            Hairline()
            SourcesWebView(loginURL: loginURL, cookieDomain: cookieDomain, doneCookie: doneCookie, loading: $loading, host: $host, onDone: onDone)
            Hairline()
            Text(L("src.signin.note", en: "This is the site's own page. Summit keeps only the sign-in it ends with, in your Keychain; your password is never seen or stored.",
                   ja: "これはサイト自身のページです。Summit はサインインの結果だけをキーチェーンに保存し、パスワードを見たり保存したりしません。"))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Tokens.s4).padding(.vertical, 8)
        }
        .frame(width: 520, height: 680)
        .background(Tokens.bg)
    }
}

private struct SourcesWebView: NSViewRepresentable {
    let loginURL: String
    let cookieDomain: String
    let doneCookie: String
    @Binding var loading: Bool
    @Binding var host: String
    let onDone: ([[String: Any]]) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        // In memory only: nothing of the session is written to disk by the web view.
        cfg.websiteDataStore = .nonPersistent()
        let v = WKWebView(frame: .zero, configuration: cfg)
        v.navigationDelegate = context.coordinator
        cfg.websiteDataStore.httpCookieStore.add(context.coordinator)
        if let u = URL(string: loginURL), u.scheme == "https" { v.load(URLRequest(url: u)) }
        return v
    }

    func updateNSView(_ v: WKWebView, context: Context) { context.coordinator.parent = self }

    static func dismantleNSView(_ v: WKWebView, coordinator: Coordinator) {
        v.configuration.websiteDataStore.httpCookieStore.remove(coordinator)
        v.stopLoading()
        // Forget the session held in memory.
        v.configuration.websiteDataStore.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) {}
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate, WKHTTPCookieStoreObserver {
        var parent: SourcesWebView
        private var finished = false
        init(_ p: SourcesWebView) { parent = p }

        private func belongs(_ c: HTTPCookie) -> Bool {
            let d = c.domain.hasPrefix(".") ? String(c.domain.dropFirst()) : c.domain
            return d == parent.cookieDomain || d.hasSuffix("." + parent.cookieDomain)
        }

        private func check(_ store: WKHTTPCookieStore) {
            guard !finished else { return }
            store.getAllCookies { [weak self] all in
                MainActor.assumeIsolated {
                    guard let self, !self.finished else { return }
                    let mine = all.filter { self.belongs($0) }
                    guard mine.contains(where: { $0.name == self.parent.doneCookie && !$0.value.isEmpty }) else { return }
                    self.finished = true
                    self.parent.onDone(mine.map { c in
                        var d: [String: Any] = ["name": c.name, "value": c.value, "domain": c.domain, "path": c.path]
                        if let e = c.expiresDate { d["expires"] = Int64(e.timeIntervalSince1970) }
                        return d
                    })
                }
            }
        }

        nonisolated func cookiesDidChange(in cookieStore: WKHTTPCookieStore) {
            Task { @MainActor in self.check(cookieStore) }
        }

        func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) { parent.loading = true }

        func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) { parent.host = webView.url?.host ?? "" }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            parent.loading = false
            parent.host = webView.url?.host ?? ""
            check(webView.configuration.websiteDataStore.httpCookieStore)
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { parent.loading = false }
        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { parent.loading = false }

        /// Only web pages: no downloads, no handing off to other apps from inside the sign-in sheet.
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            let s = action.request.url?.scheme?.lowercased()
            decisionHandler(s == "https" || s == "about" ? .allow : .cancel)
        }
    }
}
