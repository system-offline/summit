import AppKit

/// [crashproof] Verification hook: `SUMMIT_RECOVERY_SHOT=/path.png` saves the main window (cacheDisplay: no screen
/// recording permission needed) a moment after a crash restore has shown its toast, then logs the path. Test
/// launches only; does nothing otherwise.
@MainActor
enum RecoveryShot {
    static func captureIfRequested() {
        guard let out = ProcessInfo.processInfo.environment["SUMMIT_RECOVERY_SHOT"], !out.isEmpty else { return }
        Task { @MainActor in
            guard let w = NSApp.windows.first(where: { $0.contentView != nil && $0.frame.width > 600 }),
                  let content = w.contentView else { return }
            // an occluded window doesn't draw: bring it forward for the shot
            NSApp.activate(ignoringOtherApps: true)
            w.makeKeyAndOrderFront(nil)
            try? await Task.sleep(for: .milliseconds(3000))
            let view = content.superview ?? content
            view.layoutSubtreeIfNeeded(); view.displayIfNeeded()
            guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
            view.cacheDisplay(in: view.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: out))
            FileHandle.standardError.write("recovery-shot: \(out)\n".data(using: .utf8)!)
        }
    }
}
