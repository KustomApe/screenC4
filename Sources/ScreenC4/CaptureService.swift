import AppKit
import ScreenCaptureKit

struct PickableWindow {
    let scWindow: SCWindow
    /// AppKit のグローバル座標（左下原点）
    let globalFrame: CGRect
    var title: String {
        let app = scWindow.owningApplication?.applicationName ?? ""
        let t = scWindow.title ?? ""
        return t.isEmpty ? app : (app.isEmpty ? t : "\(app) — \(t)")
    }
}

enum CaptureError: LocalizedError {
    case displayNotFound
    var errorDescription: String? { "対象のディスプレイが見つかりませんでした" }
}

@MainActor
enum CaptureService {
    static func shareableContent() async throws -> SCShareableContent {
        try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
    }

    static func ownApps(in content: SCShareableContent) -> [SCRunningApplication] {
        let pid = ProcessInfo.processInfo.processIdentifier
        return content.applications.filter { $0.processID == pid }
    }

    /// ディスプレイ全体を（自アプリのウィンドウを除いて）キャプチャ
    static func captureDisplay(_ screen: NSScreen, content: SCShareableContent) async throws -> CGImage {
        guard let display = content.displays.first(where: { $0.displayID == screen.displayID }) else {
            throw CaptureError.displayNotFound
        }
        let filter = SCContentFilter(display: display, excludingApplications: ownApps(in: content), exceptingWindows: [])
        let config = SCStreamConfiguration()
        let scale = screen.backingScaleFactor
        config.width = Int(screen.frame.width * scale)
        config.height = Int(screen.frame.height * scale)
        config.showsCursor = false
        config.captureResolution = .best
        return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
    }

    static func captureWindow(_ window: SCWindow) async throws -> Screenshot {
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let config = SCStreamConfiguration()
        let scale = CGFloat(filter.pointPixelScale)
        config.width = Int(filter.contentRect.width * scale)
        config.height = Int(filter.contentRect.height * scale)
        config.showsCursor = false
        config.captureResolution = .best
        config.ignoreShadowsSingleWindow = !Settings.windowShadow
        let img = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        return Screenshot(image: img, scale: scale)
    }

    /// 選択可能なウィンドウを前面から順に並べて返す
    static func pickableWindows(_ content: SCShareableContent) -> [PickableWindow] {
        let pid = ProcessInfo.processInfo.processIdentifier
        let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
        var rank: [CGWindowID: Int] = [:]
        for (i, w) in info.enumerated() {
            if let id = w[kCGWindowNumber as String] as? CGWindowID { rank[id] = i }
        }
        let primaryHeight = NSScreen.screens.first?.frame.height ?? 0
        return content.windows
            .filter {
                $0.isOnScreen && $0.windowLayer == 0
                    && $0.owningApplication != nil
                    && $0.owningApplication?.processID != pid
                    && $0.frame.width > 40 && $0.frame.height > 40
            }
            .sorted { rank[$0.windowID, default: .max] < rank[$1.windowID, default: .max] }
            .map { w in
                let f = w.frame // CoreGraphics 座標（左上原点）
                return PickableWindow(scWindow: w,
                                      globalFrame: CGRect(x: f.minX, y: primaryHeight - f.maxY, width: f.width, height: f.height))
            }
    }

    /// スクリーン内ローカル座標（左下原点, pt）で指定した範囲を切り出す
    static func crop(_ full: CGImage, screen: NSScreen, rect: CGRect) -> Screenshot? {
        let scale = CGFloat(full.width) / screen.frame.width
        let r = CGRect(x: rect.minX * scale,
                       y: (screen.frame.height - rect.maxY) * scale,
                       width: rect.width * scale,
                       height: rect.height * scale).integral
        guard let c = full.cropping(to: r) else { return nil }
        return Screenshot(image: c, scale: scale)
    }
}
