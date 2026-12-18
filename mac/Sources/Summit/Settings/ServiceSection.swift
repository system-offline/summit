import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings › Summit service: is it running, is it the login service (`summit service install`: a LaunchAgent that
/// keeps it up so the phone can reach the Mac), start / install / restart from here, and its log.
/// Restart and install are user actions only, behind a confirmation (they briefly stop the phone's music).
struct ServiceSection: View {
    @Environment(AppModel.self) private var app
    @Environment(ServerMonitor.self) private var server
    /// Read from disk in `.task`, not in `body` (QA 38): is the LaunchAgent there, is there a log file.
    @State private var installed = false
    @State private var logExists = false
    @State private var busy: String?
    @State private var output = ""
    @State private var showLog = false
    @State private var log: [String] = []
    @State private var confirm: ServiceControl.Action?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("set.serviceTitle", en: "Summit service", ja: "Summit サービス"))
            Text(L("set.serviceSub", en: "The background service that holds the library, analyses music and serves the phone. This app is a window onto it.",
                   ja: "ライブラリを保持し、音楽を解析し、スマホに配信するバックグラウンドサービス。このアプリはその窓口です。"))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).padding(.bottom, 6)

            SyncOption(statusTitle, subtitle: statusDetail) {
                HStack(spacing: Tokens.s2) {
                    SyncLED(on: server.isOnline, busy: server.status == .starting || busy != nil)
                    if !server.isOnline && server.canStart {
                        FlatButton(L("set.serviceStart", en: "Start", ja: "起動"), icon: "play.fill", kind: .primary, compact: true) {
                            Task { await server.startService(); await refreshFiles() }
                        }
                        .disabled(server.status == .starting)
                    } else if server.isOnline && app.api.isLocal && installed {
                        FlatButton(L("set.serviceRestart", en: "Restart…", ja: "再起動…"), icon: "arrow.clockwise", compact: true) { confirm = .restart }
                            .disabled(busy != nil || !serviceIsDefault)
                            .tip(L("set.restartTip", en: "Stop and start the service (reloads the library)", ja: "サービスを止めて起動し直す (ライブラリを読み直す)"))
                    }
                }
            }
            .help(serverVersionFull)

            if app.api.isLocal {
                SyncOption(L("set.loginService", en: "Start at login", ja: "ログイン時に起動"),
                          subtitle: installed
                            ? L("set.loginOn", en: "Installed: macOS keeps Summit running after you close this window, so the phone can always reach it.",
                                ja: "インストール済み: このウィンドウを閉じても macOS が Summit を動かし続け、スマホからいつでも接続できます。")
                            : L("set.loginOff", en: "Not installed: Summit stops when what started it quits, and the phone loses it.",
                                ja: "未インストール: 起動元が終了すると Summit も止まり、スマホから接続できなくなります。")) {
                    // A switch for an on/off setting (QA P2-23); either way asks first.
                    Toggle("", isOn: Binding(get: { installed }, set: { confirm = $0 ? .install : .uninstall }))
                        .toggleStyle(.switch).controlSize(.small).labelsHidden().tint(Tokens.sign)
                        .disabled(busy != nil || !serviceIsDefault)
                }
                if !serviceIsDefault {
                    SyncNote(text: L("set.serviceTest", en: "This window is connected to {h}, not the login service (127.0.0.1:8766), so these buttons are off.",
                                 ja: "このウィンドウは {h} に接続しており、ログインサービス (127.0.0.1:8766) ではないため、これらのボタンは使えません。", ["h": app.api.hostLabel]))
                        .padding(.vertical, 4)
                }
                if let busy { HStack { Text(busy).font(Typo.small).foregroundStyle(Tokens.muted); Spacer() }; SyncProgress(fraction: nil, height: 2) }
                if !output.isEmpty || !server.startLog.isEmpty {
                    SyncLog(lines: (output.isEmpty ? server.startLog : output).split(separator: "\n").map(String.init), height: 80).padding(.top, 6)
                }
                DisclosureGroup(isExpanded: $showLog) {
                    VStack(alignment: .trailing, spacing: 4) {
                        SyncLog(lines: log, height: 200)
                        HStack {
                            FlatButton(L("set.logReload", en: "Reload", ja: "再読み込み"), kind: .ghost, compact: true) { loadLog() }
                            FlatButton(L("set.logOpen", en: "Open in Console", ja: "コンソールで開く"), kind: .ghost, compact: true) {
                                NSWorkspace.shared.open(ServiceControl.logURL)
                            }
                            .disabled(!logExists)
                        }
                    }
                    .padding(.top, 4)
                } label: {
                    Text(L("set.serviceLog", en: "Service log (why something failed)", ja: "サービスのログ（失敗の理由）"))
                        .font(Typo.body(12.5)).foregroundStyle(Tokens.muted)
                }
                .tint(Tokens.muted)
                .padding(.top, Tokens.s2)
                .onChange(of: showLog) { _, on in if on { loadLog(); Task { await refreshFiles() } } }
            } else {
                SyncNote(text: SyncText.localOnlyMessage(app.api.hostLabel)).padding(.top, 4)
            }
        }
        .task { await refreshFiles() }
        .confirmationDialog(confirmTitle,
                            isPresented: Binding(get: { confirm != nil }, set: { if !$0 { confirm = nil } })) {
            Button(confirmGo, role: confirm == .uninstall ? .destructive : nil) {
                if let a = confirm { run(a) }
                confirm = nil
            }
            Button(L("cancel"), role: .cancel) { confirm = nil }
        } message: {
            Text(confirm == .uninstall
                 ? L("set.uninstallMsg", en: "Summit stops now and no longer starts at login: the phone can't reach this Mac until you start Summit again.",
                     ja: "Summit は今すぐ止まり、ログイン時にも起動しなくなります。再び起動するまでスマホからこの Mac に接続できません。")
                 : L("set.restartMsg", en: "Summit stops for a few seconds while it reloads the library: music playing on the phone pauses, and running jobs (analysis, device sync) stop.",
                     ja: "ライブラリを読み込み直すため数秒止まります。スマホの再生は一時停止し、実行中の処理（解析・デバイス同期）は止まります。"))
        }
    }

    var confirmTitle: String {
        switch confirm {
        case .install: return L("set.installQ", en: "Install Summit as a login service?", ja: "Summit をログインサービスとしてインストールしますか？")
        case .uninstall: return L("set.uninstallQ", en: "Stop starting Summit at login?", ja: "ログイン時の Summit の起動をやめますか？")
        default: return L("set.restartQ", en: "Restart the Summit service?", ja: "Summit サービスを再起動しますか？")
        }
    }
    var confirmGo: String {
        switch confirm {
        case .install: return L("set.serviceInstallGo", en: "Install", ja: "インストール")
        case .uninstall: return L("set.serviceUninstallGo", en: "Turn off", ja: "オフにする")
        default: return L("set.serviceRestartGo", en: "Restart", ja: "再起動")
        }
    }

    /// Disk checks off the main thread, once on appear and after actions.
    func refreshFiles() async {
        let (i, l) = await Task.detached { (ServiceControl.installed, FileManager.default.fileExists(atPath: ServiceControl.logURL.path)) }.value
        installed = i; logExists = l
    }

    var serverVersionFull: String { if case .online(let v) = server.status { return v }; return "" }

    /// Only the default local service is the login service; a test server on another port isn't.
    var serviceIsDefault: Bool { server.canStart }

    var statusTitle: String {
        switch server.status {
        case .online(let v): return L("set.serviceOn", en: "Running · {v}", ja: "動作中 · {v}", ["v": SettingsVersion.short(v)])
        case .checking: return L("set.serviceChecking", en: "Checking…", ja: "確認中…")
        case .starting: return L("set.serviceStarting", en: "Starting…", ja: "起動中…")
        case .offline: return L("set.serviceOff", en: "Not running", ja: "停止中")
        }
    }
    var statusDetail: String {
        if case .offline(let msg) = server.status { return msg }
        return L("set.serviceAt", en: "At {h}", ja: "{h}", ["h": app.api.hostLabel])
    }

    func run(_ a: ServiceControl.Action) {
        busy = a == .install ? L("set.installing", en: "Installing…", ja: "インストール中…")
            : a == .uninstall ? L("set.uninstalling", en: "Turning off…", ja: "オフにしています…") : L("set.restarting", en: "Restarting…", ja: "再起動中…")
        Task {
            let (code, out) = await ServiceControl.run(a)
            output = out
            await refreshFiles()
            if code == 0 && a != .uninstall {
                for _ in 0..<60 { if await server.check() { break }; try? await Task.sleep(for: .seconds(1)) }
                await app.reload()
            }
            busy = nil
        }
    }

    func loadLog() {
        Task.detached {
            let lines = ServiceControl.tailLog(300)
            await MainActor.run { log = lines }
        }
    }
}

enum ServiceControl {
    enum Action { case install, uninstall, restart }
    static let label = ServerMonitor.serviceLabel
    static var plist: URL { FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/LaunchAgents/\(label).plist") }
    static var logURL: URL { FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/Summit-server.log") }
    static var installed: Bool { FileManager.default.fileExists(atPath: plist.path) }

    /// The last `n` lines of the service log (reads only the end of the file).
    static func tailLog(_ n: Int) -> [String] {
        guard let h = try? FileHandle(forReadingFrom: logURL) else { return [] }
        defer { try? h.close() }
        let size = (try? h.seekToEnd()) ?? 0
        try? h.seek(toOffset: size > 200_000 ? size - 200_000 : 0)
        let data = (try? h.readToEnd()) ?? Data()
        let lines = String(decoding: data, as: UTF8.self).split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        return Array(lines.suffix(n))
    }

    static func run(_ a: Action) async -> (Int32, String) {
        let argv: [String]
        switch a {
        case .restart: argv = ["/bin/launchctl", "kickstart", "-k", "gui/\(getuid())/\(label)"]
        case .install, .uninstall:
            let verb = a == .install ? "install" : "uninstall"
            let uv = ["/opt/homebrew/bin/uv", "/usr/local/bin/uv", FileManager.default.homeDirectoryForCurrentUser.path + "/.local/bin/uv"]
                .first { FileManager.default.isExecutableFile(atPath: $0) } ?? "/usr/bin/env"
            argv = uv == "/usr/bin/env" ? [uv, "uv", "run", "summit", "service", verb] : [uv, "run", "summit", "service", verb]
        }
        return await withCheckedContinuation { cont in
            let p = Process()
            p.executableURL = URL(fileURLWithPath: argv[0])
            p.arguments = Array(argv.dropFirst())
            p.currentDirectoryURL = ServerMonitor.repoRoot
            var env = ProcessInfo.processInfo.environment
            env["PATH"] = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
            p.environment = env
            let pipe = Pipe()
            p.standardOutput = pipe; p.standardError = pipe
            p.terminationHandler = { p in
                let out = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
                cont.resume(returning: (p.terminationStatus, "$ \(argv.joined(separator: " "))\n" + out))
            }
            do { try p.run() } catch { cont.resume(returning: (-1, error.localizedDescription)) }
        }
    }
}
