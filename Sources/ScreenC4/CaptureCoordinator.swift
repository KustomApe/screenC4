import AppKit
import ScreenCaptureKit

/// すべてのキャプチャ操作の起点
@MainActor
final class CaptureCoordinator {
    static let shared = CaptureCoordinator()

    let recorder = ScreenRecorder()
    private var isBusy = false
    private var lastArea: (displayID: CGDirectDisplayID, rect: CGRect)?

    // MARK: Public actions

    func captureArea(fromMenu: Bool = false) {
        run(fromMenu) { await self.select(mode: .screenshot, windowMode: false) }
    }

    func captureWindow(fromMenu: Bool = false) {
        run(fromMenu) { await self.select(mode: .screenshot, windowMode: true) }
    }

    func captureText(fromMenu: Bool = false) {
        run(fromMenu) { await self.select(mode: .ocr, windowMode: false) }
    }

    func captureFullscreen(fromMenu: Bool = false) {
        run(fromMenu) {
            let screen = NSScreen.underMouse
            do {
                let content = try await CaptureService.shareableContent()
                let img = try await CaptureService.captureDisplay(screen, content: content)
                self.deliver(Screenshot(image: img, scale: CGFloat(img.width) / screen.frame.width))
            } catch { self.showError(error) }
        }
    }

    func capturePreviousArea(fromMenu: Bool = false) {
        guard let last = lastArea,
              let screen = NSScreen.screens.first(where: { $0.displayID == last.displayID }) else {
            Toast.show("前回の範囲がありません", symbol: "exclamationmark.triangle.fill")
            return
        }
        run(fromMenu) {
            do {
                let content = try await CaptureService.shareableContent()
                let img = try await CaptureService.captureDisplay(screen, content: content)
                if let shot = CaptureService.crop(img, screen: screen, rect: last.rect) { self.deliver(shot) }
            } catch { self.showError(error) }
        }
    }

    /// スクロールキャプチャ。実行中にもう一度呼ぶと完了する
    func captureScrolling(fromMenu: Bool = false) {
        if let session = ScrollCaptureSession.current {
            session.finish()
            return
        }
        run(fromMenu) { await self.select(mode: .scrolling, windowMode: false) }
    }

    func toggleRecording(fromMenu: Bool = false) {
        if recorder.isRecording {
            Task { await recorder.stop() }
        } else {
            run(fromMenu) { await self.select(mode: .recording, windowMode: false) }
        }
    }

    // MARK: Flow

    private func run(_ fromMenu: Bool, _ op: @escaping @MainActor () async -> Void) {
        guard !isBusy else { return }
        guard ensurePermission() else { return }
        isBusy = true
        Task {
            if fromMenu { try? await Task.sleep(for: .milliseconds(250)) } // メニューが消えるのを待つ
            await op()
            self.isBusy = false
        }
    }

    private func select(mode: SelectionMode, windowMode: Bool) async {
        do {
            let content = try await CaptureService.shareableContent()
            var frozen: [CGDirectDisplayID: CGImage] = [:]
            if mode != .recording {
                // 画面をフリーズして選択させる（CleanShot と同じ方式）
                for screen in NSScreen.screens {
                    frozen[screen.displayID] = try await CaptureService.captureDisplay(screen, content: content)
                }
            }
            let pickable = mode == .screenshot ? CaptureService.pickableWindows(content) : []
            let overlay = SelectionOverlayController(mode: mode, frozen: frozen, pickable: pickable, windowMode: windowMode)
            guard let result = await overlay.run() else { return }

            switch (mode, result) {
            case (.recording, .area(let screen, let rect)):
                await startRecording(screen: screen, rect: rect)
            case (.recording, .fullscreen(let screen)):
                await startRecording(screen: screen, rect: nil)
            case (.recording, .window), (.scrolling, .window), (.scrolling, .fullscreen):
                break
            case (.scrolling, .area(let screen, let rect)):
                if let shot = try await ScrollCaptureSession(screen: screen, rect: rect).run() { deliver(shot) }
            case (_, .area(let screen, let rect)):
                guard let full = frozen[screen.displayID],
                      let shot = CaptureService.crop(full, screen: screen, rect: rect) else { return }
                lastArea = (screen.displayID, rect)
                if mode == .ocr { await recognize(shot) } else { deliver(shot) }
            case (_, .fullscreen(let screen)):
                guard let full = frozen[screen.displayID] else { return }
                let shot = Screenshot(image: full, scale: CGFloat(full.width) / screen.frame.width)
                if mode == .ocr { await recognize(shot) } else { deliver(shot) }
            case (_, .window(let w)):
                deliver(try await CaptureService.captureWindow(w.scWindow))
            }
        } catch {
            showError(error)
        }
    }

    private func recognize(_ shot: Screenshot) async {
        do {
            let text = try await OCRService.recognize(shot.image)
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Toast.show("テキストが見つかりませんでした", symbol: "text.magnifyingglass")
            } else {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
                Sound.playShutter()
                let preview = text.replacingOccurrences(of: "\n", with: " ")
                Toast.show("テキストをコピーしました：" + (preview.count > 30 ? String(preview.prefix(30)) + "…" : preview),
                           symbol: "doc.on.clipboard.fill")
            }
        } catch {
            showError(error)
        }
    }

    private func startRecording(screen: NSScreen, rect: CGRect?) async {
        recorder.onFinish = { [weak self] url in
            if Settings.recordFormat == "gif" {
                self?.convertToGIF(url, deleteOriginal: true)
            } else {
                QuickAccessManager.shared.show(.video(url))
            }
        }
        do {
            try await recorder.start(screen: screen, rect: rect, url: ImageExporter.newRecordingURL())
        } catch {
            showError(error)
        }
    }

    /// 動画を GIF に変換してクイックアクセスに表示する
    func convertToGIF(_ url: URL, deleteOriginal: Bool) {
        Toast.show("GIF を書き出し中…", symbol: "hourglass")
        Task {
            do {
                let gif = try await GIFExporter.export(video: url, fps: Settings.gifFPS, maxWidth: Settings.gifMaxWidth)
                if deleteOriginal { try? FileManager.default.removeItem(at: url) }
                Toast.show("GIF を書き出しました：\(gif.lastPathComponent)", symbol: "photo.stack.fill")
                QuickAccessManager.shared.show(.video(gif))
            } catch {
                if deleteOriginal { QuickAccessManager.shared.show(.video(url)) }
                showError(error)
            }
        }
    }

    func deliver(_ shot: Screenshot) {
        Sound.playShutter()
        if Settings.copyToClipboard { ImageExporter.copy(shot.image, scale: shot.scale) }
        if Settings.autoSave {
            do { _ = try ImageExporter.save(shot) } catch { showError(error) }
        }
        if Settings.showQuickAccess {
            QuickAccessManager.shared.show(.image(shot))
        } else if !Settings.copyToClipboard && !Settings.autoSave {
            EditorWindowController.open(shot)
        } else {
            Toast.show(Settings.autoSave ? "スクリーンショットを保存しました" : "スクリーンショットをコピーしました")
        }
    }

    // MARK: Permission / errors

    private func ensurePermission() -> Bool {
        if CGPreflightScreenCaptureAccess() { return true }
        CGRequestScreenCaptureAccess()
        let alert = NSAlert()
        alert.messageText = "画面収録の権限が必要です"
        alert.informativeText = "システム設定 › プライバシーとセキュリティ › 画面収録とシステムオーディオ録音 で ScreenC4 を許可し、アプリを再起動してください。"
        alert.addButton(withTitle: "システム設定を開く")
        alert.addButton(withTitle: "キャンセル")
        NSApp.activate()
        if alert.runModal() == .alertFirstButtonReturn,
           let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture") {
            NSWorkspace.shared.open(url)
        }
        return false
    }

    func showError(_ error: Error) {
        if let e = error as? SCStreamError, e.code == .userDeclined {
            _ = ensurePermission()
            return
        }
        let alert = NSAlert(error: error)
        alert.messageText = "キャプチャに失敗しました"
        alert.informativeText = error.localizedDescription
        NSApp.activate()
        alert.runModal()
    }
}
