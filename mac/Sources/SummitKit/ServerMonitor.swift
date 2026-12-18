import Foundation
import Observation

/// Is the Summit service up? Checks `/api/version`; when it isn't, the shell shows a "Start Summit service" state.
/// Starting: `launchctl kickstart` the login service if it's installed (never `-k`: never restarts a running one),
/// else `uv run summit service install` in the repo. Never restarts or reloads a running service.
@MainActor @Observable
public final class ServerMonitor {
    public enum Status: Equatable { case checking, online(version: String), offline(String), starting }

    public private(set) var status: Status = .checking
    public private(set) var startLog: String = ""
    @ObservationIgnored let api: APIClient
    @ObservationIgnored private var pollTask: Task<Void, Never>?

    nonisolated public static let serviceLabel = "com.willlauer.summit.server"
    nonisolated public static var repoRoot: URL {
        ProcessInfo.processInfo.environment["SUMMIT_ROOT"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("summit")
    }
    nonisolated static var plist: URL {
        FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/LaunchAgents/\(serviceLabel).plist")
    }

    public init(api: APIClient) { self.api = api }

    public var isOnline: Bool { if case .online = status { return true } else { return false } }
    public var serverLabel: String { api.hostLabel }
    /// Only the default local service can be started from the app.
    public var canStart: Bool { ["127.0.0.1", "localhost"].contains(api.base.host ?? "") && api.base.port == 8766 }
    public var serviceInstalled: Bool { FileManager.default.fileExists(atPath: Self.plist.path) }

    /// Check once. Returns true when online.
    @discardableResult
    public func check() async -> Bool {
        do {
            let v = try await api.version()
            status = .online(version: v.version)
            return true
        } catch {
            guard status != .starting else { return false }
            switch error as? SummitError {
            case .http?, .decoding?:
                status = .offline("Something answers at \(api.hostLabel), but it isn't the Summit service. Check SUMMIT_SERVER or the port.")
            default:
                status = .offline(error.summitMessage)
            }
            return false
        }
    }

    /// Keep checking every `every` seconds while offline (and once a minute while online).
    public func startPolling(every: Double = 3) {
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                let up = await self.check()
                try? await Task.sleep(for: .seconds(up ? 60 : every))
            }
        }
    }

    /// Start the service (see type docs) and wait up to 60 s for it to answer.
    public func startService() async {
        guard canStart else {
            status = .offline("This app talks to \(api.hostLabel) (SUMMIT_SERVER). Start that server yourself.")
            return
        }
        status = .starting
        startLog = ""
        let cmd: [String]
        if serviceInstalled {
            cmd = ["/bin/launchctl", "kickstart", "gui/\(getuid())/\(Self.serviceLabel)"]
        } else {
            let uv = ["/opt/homebrew/bin/uv", "/usr/local/bin/uv", FileManager.default.homeDirectoryForCurrentUser.path + "/.local/bin/uv"]
                .first { FileManager.default.isExecutableFile(atPath: $0) } ?? "uv"
            cmd = [uv, "run", "summit", "service", "install"]
        }
        let (code, out) = await Self.run(cmd, cwd: Self.repoRoot)
        startLog = "$ \(cmd.joined(separator: " "))\n\(out)"
        if code != 0 {
            status = .offline("Couldn't start the service (exit \(code)). \(out.split(separator: "\n").last.map(String.init) ?? "")")
            return
        }
        for _ in 0..<60 {
            if await check() { return }
            try? await Task.sleep(for: .seconds(1))
        }
        status = .offline("The service was started but isn't answering yet. It may still be loading the library; see ~/Library/Logs/Summit-server.log.")
    }

    nonisolated static func run(_ argv: [String], cwd: URL) async -> (Int32, String) {
        await withCheckedContinuation { cont in
            let p = Process()
            p.executableURL = URL(fileURLWithPath: argv[0].hasPrefix("/") ? argv[0] : "/usr/bin/env")
            p.arguments = argv[0].hasPrefix("/") ? Array(argv.dropFirst()) : argv
            p.currentDirectoryURL = cwd
            var env = ProcessInfo.processInfo.environment
            env["PATH"] = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
            p.environment = env
            let pipe = Pipe()
            p.standardOutput = pipe; p.standardError = pipe
            p.terminationHandler = { p in
                let out = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
                cont.resume(returning: (p.terminationStatus, out))
            }
            do { try p.run() } catch { cont.resume(returning: (-1, error.localizedDescription)) }
        }
    }
}
