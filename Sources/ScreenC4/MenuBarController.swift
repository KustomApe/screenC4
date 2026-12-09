import AppKit
import SwiftUI
import UniformTypeIdentifiers

@MainActor
final class MenuBarController: NSObject, NSMenuDelegate {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private var timer: Timer?
    private var recorder: ScreenRecorder { CaptureCoordinator.shared.recorder }

    override init() {
        super.init()
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        updateIcon()
        recorder.onStateChange = { [weak self] in self?.updateIcon() }
    }

    private func updateIcon() {
        guard let button = item.button else { return }
        timer?.invalidate()
        timer = nil
        if recorder.isRecording {
            button.image = NSImage(systemSymbolName: "record.circle.fill", accessibilityDescription: "収録中")
            button.contentTintColor = .systemRed
            button.imagePosition = .imageLeading
            refreshElapsed()
            timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.refreshElapsed() }
            }
        } else {
            button.image = NSImage(systemSymbolName: "camera.viewfinder", accessibilityDescription: "ScreenC4")
            button.contentTintColor = nil
            button.title = ""
        }
    }

    private func refreshElapsed() {
        let s = Int(recorder.elapsed)
        item.button?.title = String(format: " %d:%02d", s / 60, s % 60)
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()

        if recorder.isRecording {
            add(menu, .record, title: "収録を停止", symbol: "stop.circle.fill")
            menu.addItem(.separator())
        }

        add(menu, .area, symbol: "rectangle.dashed")
        add(menu, .window, symbol: "macwindow")
        add(menu, .fullscreen, symbol: "display")
        add(menu, .previous, symbol: "arrow.counterclockwise")
        if let session = ScrollCaptureSession.current {
            let it = NSMenuItem(title: "スクロールキャプチャを完了", action: #selector(finishScrolling), keyEquivalent: "")
            it.target = self
            it.image = NSImage(systemSymbolName: "checkmark.circle", accessibilityDescription: nil)
            menu.addItem(it)
            _ = session
        } else {
            add(menu, .scrolling, symbol: "arrow.down.doc")
        }
        menu.addItem(.separator())
        add(menu, .ocr, symbol: "text.viewfinder")
        if !recorder.isRecording {
            add(menu, .record, title: "画面収録を開始", symbol: "record.circle")
        }
        menu.addItem(.separator())
        add(menu, "画像を開いて注釈…", #selector(openImage), symbol: "photo")
        add(menu, "クリップボードの画像に注釈", #selector(annotateClipboard), symbol: "doc.on.clipboard")
        add(menu, "保存先フォルダを開く", #selector(openSaveFolder), symbol: "folder")
        menu.addItem(.separator())
        let settings = add(menu, "設定…", #selector(openSettings), symbol: "gearshape")
        settings.keyEquivalent = ","
        settings.keyEquivalentModifierMask = .command
        let quit = add(menu, "ScreenC4 を終了", #selector(quit), symbol: "power")
        quit.keyEquivalent = "q"
        quit.keyEquivalentModifierMask = .command
    }

    private func add(_ menu: NSMenu, _ action: HotKeyAction, title: String? = nil, symbol: String) {
        let it = NSMenuItem(title: title ?? action.title, action: #selector(performAction(_:)), keyEquivalent: "")
        it.target = self
        it.representedObject = action.rawValue
        if let s = HotKeys.shortcut(for: action) {
            if let key = s.menuKeyEquivalent {
                it.keyEquivalent = key
                it.keyEquivalentModifierMask = s.cocoaModifiers
            } else {
                it.title += "　(\(s.displayString))"
            }
        }
        it.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        menu.addItem(it)
    }

    @discardableResult
    private func add(_ menu: NSMenu, _ title: String, _ action: Selector, symbol: String) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: action, keyEquivalent: "")
        it.target = self
        it.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        menu.addItem(it)
        return it
    }

    @objc private func performAction(_ sender: NSMenuItem) {
        guard let raw = sender.representedObject as? String, let action = HotKeyAction(rawValue: raw) else { return }
        action.perform(fromMenu: true)
    }

    @objc private func finishScrolling() { ScrollCaptureSession.current?.finish() }

    @objc private func openImage() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.allowsMultipleSelection = true
        NSApp.activate()
        if panel.runModal() == .OK {
            panel.urls.forEach { EditorWindowController.open(url: $0) }
        }
    }

    @objc private func annotateClipboard() {
        guard let img = NSImage(pasteboard: .general),
              let cg = img.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
            Toast.show("クリップボードに画像がありません", symbol: "exclamationmark.triangle.fill")
            return
        }
        let scale = img.size.width > 0 ? CGFloat(cg.width) / img.size.width : 1
        EditorWindowController.open(Screenshot(image: cg, scale: scale))
    }

    @objc private func openSaveFolder() {
        let dir = Settings.saveDirectory
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        NSWorkspace.shared.open(dir)
    }

    @objc func openSettings() { SettingsWindowController.show() }

    @objc private func quit() { NSApp.terminate(nil) }
}
