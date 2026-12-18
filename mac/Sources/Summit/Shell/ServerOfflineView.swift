import SummitKit
import SummitUI
import SwiftUI

/// Shown when the Summit service isn't answering: what's wrong, and a button that starts it.
struct ServerOfflineView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let server = model.server
        VStack(spacing: Tokens.s4) {
            Image(systemName: "bolt.horizontal.circle").font(.system(size: 34, weight: .ultraLight)).foregroundStyle(Tokens.sign)
                .shadow(color: Tokens.sign, radius: 12)
            Text("Summit service isn't running").titleStyle(15)
            Text(message).font(Typo.body(13)).foregroundStyle(Tokens.muted).multilineTextAlignment(.center).frame(maxWidth: 460)
            HStack(spacing: Tokens.s3) {
                if server.canStart {
                    FlatButton(server.status == .starting ? "Starting…" : "Start Summit service", icon: "play.fill", kind: .primary) {
                        Task { await server.startService(); if server.isOnline { await model.loadLibrary() } }
                    }
                    .disabled(server.status == .starting)
                    .tip(server.serviceInstalled ? "Runs: launchctl kickstart \(ServerMonitor.serviceLabel)" : "Runs: uv run summit service install (in ~/summit)")
                }
                FlatButton("Try again", icon: "arrow.clockwise") { Task { await model.reload() } }
            }
            if server.status == .starting { ProgressView().controlSize(.small) }
            if !server.startLog.isEmpty {
                ScrollView {
                    Text(server.startLog).font(.system(size: 11, design: .monospaced)).foregroundStyle(Tokens.faint)
                        .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                }
                .frame(maxWidth: 520, maxHeight: 120)
            }
        }
        .padding(Tokens.s8)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    var message: String {
        if case .offline(let m) = model.server.status { return m }
        return "Waiting for \(model.server.serverLabel)…"
    }
}
