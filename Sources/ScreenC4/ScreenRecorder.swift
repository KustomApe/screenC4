import AppKit
import ScreenCaptureKit
import AVFoundation

/// ScreenCaptureKit + SCRecordingOutput による画面収録
@MainActor
final class ScreenRecorder: NSObject {
    private(set) var isRecording = false
    private var stream: SCStream?
    private var output: SCRecordingOutput?
    private var url: URL?
    private var frameWindow: RecordingFrameWindow?
    private var startedAt: Date?
    private var finished = false

    var onFinish: ((URL) -> Void)?
    var onStateChange: (() -> Void)?

    var elapsed: TimeInterval { startedAt.map { Date().timeIntervalSince($0) } ?? 0 }

    func start(screen: NSScreen, rect: CGRect?, url: URL) async throws {
        guard !isRecording else { return }

        if let rect {
            let global = rect.offsetBy(dx: screen.frame.minX, dy: screen.frame.minY)
            let fw = RecordingFrameWindow(around: global)
            fw.orderFrontRegardless()
            frameWindow = fw
        }

        let content = try await CaptureService.shareableContent()
        guard let display = content.displays.first(where: { $0.displayID == screen.displayID }) else {
            cleanupFrame()
            throw CaptureError.displayNotFound
        }
        let filter = SCContentFilter(display: display, excludingApplications: CaptureService.ownApps(in: content), exceptingWindows: [])
        let config = SCStreamConfiguration()
        let scale = screen.backingScaleFactor
        func even(_ v: CGFloat) -> Int { max(2, Int(v) / 2 * 2) }
        if let rect {
            config.sourceRect = CGRect(x: rect.minX, y: screen.frame.height - rect.maxY, width: rect.width, height: rect.height)
            config.width = even(rect.width * scale)
            config.height = even(rect.height * scale)
        } else {
            config.width = even(screen.frame.width * scale)
            config.height = even(screen.frame.height * scale)
        }
        config.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(Settings.recordFPS))
        config.showsCursor = Settings.recordShowCursor
        config.queueDepth = 6

        let rc = SCRecordingOutputConfiguration()
        rc.outputURL = url
        rc.outputFileType = .mov
        rc.videoCodecType = .h264

        let stream = SCStream(filter: filter, configuration: config, delegate: nil)
        let output = SCRecordingOutput(configuration: rc, delegate: self)
        do {
            try stream.addRecordingOutput(output)
            try await stream.startCapture()
        } catch {
            cleanupFrame()
            throw error
        }
        self.stream = stream
        self.output = output
        self.url = url
        self.finished = false
        isRecording = true
        startedAt = Date()
        onStateChange?()
    }

    func stop() async {
        guard isRecording, let stream else { return }
        isRecording = false
        try? await stream.stopCapture()
        cleanupFrame()
        // デリゲートの完了通知が来ない場合のフォールバック
        try? await Task.sleep(for: .milliseconds(800))
        finishIfNeeded()
    }

    fileprivate func finishIfNeeded() {
        guard !finished, let url else { return }
        finished = true
        isRecording = false
        stream = nil
        output = nil
        startedAt = nil
        cleanupFrame()
        onStateChange?()
        if FileManager.default.fileExists(atPath: url.path) {
            Sound.playShutter()
            onFinish?(url)
        }
        self.url = nil
    }

    private func cleanupFrame() {
        frameWindow?.orderOut(nil)
        frameWindow = nil
    }
}

extension ScreenRecorder: SCRecordingOutputDelegate {
    nonisolated func recordingOutputDidFinishRecording(_ recordingOutput: SCRecordingOutput) {
        Task { @MainActor in self.finishIfNeeded() }
    }

    nonisolated func recordingOutput(_ recordingOutput: SCRecordingOutput, didFailWithError error: any Error) {
        Task { @MainActor in
            self.finishIfNeeded()
            CaptureCoordinator.shared.showError(error)
        }
    }
}

/// 収録範囲を示す赤い枠（自アプリは収録から除外されるので映らない）
final class RecordingFrameWindow: NSWindow {
    init(around rect: CGRect, color: NSColor = .systemRed) {
        let frame = rect.insetBy(dx: -4, dy: -4)
        super.init(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        ignoresMouseEvents = true
        level = .statusBar
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        isReleasedWhenClosed = false
        let v = FrameView(frame: NSRect(origin: .zero, size: frame.size))
        v.color = color
        contentView = v
    }

    private final class FrameView: NSView {
        var color: NSColor = .systemRed
        override func draw(_ dirtyRect: NSRect) {
            let path = NSBezierPath(rect: bounds.insetBy(dx: 2, dy: 2))
            path.lineWidth = 2
            path.setLineDash([8, 5], count: 2, phase: 0)
            color.setStroke()
            path.stroke()
        }
    }
}
