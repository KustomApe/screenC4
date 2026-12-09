import AppKit
import AVFoundation

/// キャプチャ直後に画面左下へ表示されるサムネイル（CleanShot の Quick Access Overlay 相当）
@MainActor
final class QuickAccessManager {
    static let shared = QuickAccessManager()
    private var panels: [QuickAccessPanel] = []
    private var screen: NSScreen = NSScreen.underMouse
    private let maxPanels = 5

    func show(_ item: CaptureItem) {
        screen = NSScreen.underMouse
        let panel = QuickAccessPanel(item: item)
        panels.insert(panel, at: 0)
        while panels.count > maxPanels { panels.last?.dismiss() }
        layout(animated: true, newPanel: panel)
    }

    func remove(_ panel: QuickAccessPanel) {
        panels.removeAll { $0 === panel }
        layout(animated: true, newPanel: nil)
    }

    private func layout(animated: Bool, newPanel: QuickAccessPanel?) {
        let vf = screen.visibleFrame
        var y = vf.minY + 16
        for p in panels {
            let origin = CGPoint(x: vf.minX + 16, y: y)
            if p === newPanel {
                p.setFrameOrigin(CGPoint(x: origin.x - 40, y: origin.y))
                p.alphaValue = 0
                p.orderFrontRegardless()
                NSAnimationContext.runAnimationGroup { ctx in
                    ctx.duration = 0.22
                    ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                    p.animator().setFrameOrigin(origin)
                    p.animator().alphaValue = 1
                }
            } else {
                NSAnimationContext.runAnimationGroup { ctx in
                    ctx.duration = animated ? 0.2 : 0
                    p.animator().setFrameOrigin(origin)
                }
            }
            y += p.frame.height + 12
        }
    }
}

final class QuickAccessPanel: NSPanel {
    let item: CaptureItem
    private var dismissTimer: Timer?
    private var isHovering = false
    private var dismissed = false

    init(item: CaptureItem) {
        self.item = item
        let thumbImage: NSImage
        switch item {
        case .image(let shot): thumbImage = shot.nsImage
        case .video(let url):
            thumbImage = (url.pathExtension.lowercased() == "gif" ? NSImage(contentsOf: url) : QuickAccessPanel.videoThumbnail(url))
                ?? NSImage(systemSymbolName: "film", accessibilityDescription: nil)!
        }
        let size = QuickAccessPanel.panelSize(for: thumbImage.size)
        super.init(contentRect: NSRect(origin: .zero, size: size),
                   styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        level = .floating
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]

        let view = QuickAccessView(frame: NSRect(origin: .zero, size: size), image: thumbImage, panel: self)
        contentView = view
        scheduleDismiss()
    }

    override var canBecomeKey: Bool { false }

    static func panelSize(for imageSize: NSSize) -> NSSize {
        let maxW: CGFloat = 280, maxH: CGFloat = 180
        guard imageSize.width > 0, imageSize.height > 0 else { return NSSize(width: 240, height: 150) }
        let s = min(maxW / imageSize.width, maxH / imageSize.height, 1.0 * 2)
        let w = min(maxW, imageSize.width * s), h = min(maxH, imageSize.height * s)
        return NSSize(width: max(220, w.rounded()), height: max(140, h.rounded()))
    }

    static func videoThumbnail(_ url: URL) -> NSImage? {
        let gen = AVAssetImageGenerator(asset: AVURLAsset(url: url))
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: 600, height: 600)
        guard let cg = try? gen.copyCGImage(at: .zero, actualTime: nil) else { return nil }
        return NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height))
    }

    // MARK: Timer / hover

    func setHovering(_ h: Bool) {
        isHovering = h
        if h { dismissTimer?.invalidate() } else { scheduleDismiss() }
    }

    private func scheduleDismiss() {
        dismissTimer?.invalidate()
        let t = Settings.quickAccessTimeout
        guard t > 0 else { return }
        dismissTimer = Timer.scheduledTimer(withTimeInterval: t, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.dismiss() }
        }
    }

    func dismiss() {
        guard !dismissed else { return }
        dismissed = true
        dismissTimer?.invalidate()
        QuickAccessManager.shared.remove(self)
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.18
            self.animator().alphaValue = 0
        }, completionHandler: {
            MainActor.assumeIsolated { self.orderOut(nil) }
        })
    }

    // MARK: Actions

    @objc func copyItem() {
        switch item {
        case .image(let shot):
            ImageExporter.copy(shot.image, scale: shot.scale)
        case .video(let url):
            let pb = NSPasteboard.general
            pb.clearContents()
            pb.writeObjects([url as NSURL])
            if isGIF, let data = try? Data(contentsOf: url) {
                pb.setData(data, forType: NSPasteboard.PasteboardType("com.compuserve.gif"))
            }
        }
        Toast.show("コピーしました", symbol: "doc.on.doc.fill")
        dismiss()
    }

    @objc func saveItem() {
        switch item {
        case .image(let shot):
            do {
                let url = try shot.savedURL ?? ImageExporter.save(shot)
                Toast.show("保存しました：\(url.lastPathComponent)", symbol: "square.and.arrow.down.fill")
            } catch {
                CaptureCoordinator.shared.showError(error)
                return
            }
        case .video(let url):
            NSWorkspace.shared.activateFileViewerSelecting([url])
        }
        dismiss()
    }

    @objc func annotateItem() {
        if case .image(let shot) = item { EditorWindowController.open(shot) }
        if case .video(let url) = item { NSWorkspace.shared.open(url) }
        dismiss()
    }

    @objc func pinItem() {
        if case .image(let shot) = item { PinWindowController.open(shot) }
        dismiss()
    }

    @objc func closeItem() { dismiss() }

    @objc func convertToGIF() {
        if case .video(let url) = item { CaptureCoordinator.shared.convertToGIF(url, deleteOriginal: false) }
        dismiss()
    }

    var isGIF: Bool { if case .video(let url) = item { return url.pathExtension.lowercased() == "gif" } else { return false } }

    func fileURLForDrag() -> URL? {
        switch item {
        case .image(let shot): return ImageExporter.fileForDrag(shot)
        case .video(let url): return url
        }
    }

    var isVideo: Bool { if case .video = item { return true } else { return false } }
}

final class QuickAccessView: NSView, NSDraggingSource {
    private let image: NSImage
    private unowned let panel: QuickAccessPanel
    private let overlay = NSView()
    private var mouseDownEvent: NSEvent?
    private var didDrag = false

    init(frame: NSRect, image: NSImage, panel: QuickAccessPanel) {
        self.image = image
        self.panel = panel
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = 12
        layer?.masksToBounds = true
        layer?.borderWidth = 1
        layer?.borderColor = NSColor.white.withAlphaComponent(0.25).cgColor
        layer?.backgroundColor = NSColor(white: 0.12, alpha: 1).cgColor
        buildOverlay()
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                       owner: self, userInfo: nil))
    }

    required init?(coder: NSCoder) { fatalError() }

    private func buildOverlay() {
        overlay.frame = bounds
        overlay.autoresizingMask = [.width, .height]
        overlay.wantsLayer = true
        overlay.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.45).cgColor
        overlay.isHidden = true
        addSubview(overlay)

        let primary = PillButton(title: "コピー", target: panel, action: #selector(QuickAccessPanel.copyItem))
        let secondary = PillButton(title: panel.isVideo ? "Finder で表示" : "保存", target: panel, action: #selector(QuickAccessPanel.saveItem))
        let stack = NSStackView(views: [primary, secondary])
        stack.orientation = .vertical
        stack.spacing = 8
        stack.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: overlay.centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: overlay.centerYAnchor),
        ])

        let close = IconButton(symbol: "xmark", tip: "閉じる", target: panel, action: #selector(QuickAccessPanel.closeItem))
        place(close, top: true, left: true)
        if panel.isVideo {
            let play = IconButton(symbol: "play.fill", tip: "再生", target: panel, action: #selector(QuickAccessPanel.annotateItem))
            place(play, top: true, left: false)
            if !panel.isGIF {
                let gif = IconButton(symbol: "photo.stack", tip: "GIF に変換", target: panel, action: #selector(QuickAccessPanel.convertToGIF))
                place(gif, top: false, left: false)
            }
        } else {
            let edit = IconButton(symbol: "pencil.tip.crop.circle", tip: "注釈を付ける", target: panel, action: #selector(QuickAccessPanel.annotateItem))
            place(edit, top: true, left: false)
            let pin = IconButton(symbol: "pin.fill", tip: "画面にピン留め", target: panel, action: #selector(QuickAccessPanel.pinItem))
            place(pin, top: false, left: false)
        }
    }

    private func place(_ v: NSView, top: Bool, left: Bool) {
        v.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(v)
        NSLayoutConstraint.activate([
            top ? v.topAnchor.constraint(equalTo: overlay.topAnchor, constant: 8)
                : v.bottomAnchor.constraint(equalTo: overlay.bottomAnchor, constant: -8),
            left ? v.leadingAnchor.constraint(equalTo: overlay.leadingAnchor, constant: 8)
                 : v.trailingAnchor.constraint(equalTo: overlay.trailingAnchor, constant: -8),
        ])
    }

    override func draw(_ dirtyRect: NSRect) {
        let s = min(bounds.width / image.size.width, bounds.height / image.size.height)
        let w = image.size.width * s, h = image.size.height * s
        let r = CGRect(x: (bounds.width - w) / 2, y: (bounds.height - h) / 2, width: w, height: h)
        image.draw(in: r, from: .zero, operation: .sourceOver, fraction: 1)
        if panel.isVideo {
            let icon = NSImage(systemSymbolName: panel.isGIF ? "photo.stack.fill" : "video.fill", accessibilityDescription: nil)
            icon?.draw(in: CGRect(x: 10, y: 10, width: 20, height: 14))
        }
    }

    override func mouseEntered(with event: NSEvent) {
        overlay.isHidden = false
        panel.setHovering(true)
    }

    override func mouseExited(with event: NSEvent) {
        overlay.isHidden = true
        panel.setHovering(false)
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        mouseDownEvent = event
        didDrag = false
    }

    override func mouseDragged(with event: NSEvent) {
        guard !didDrag, let down = mouseDownEvent else { return }
        let dx = event.locationInWindow.x - down.locationInWindow.x
        let dy = event.locationInWindow.y - down.locationInWindow.y
        guard hypot(dx, dy) > 4, let url = panel.fileURLForDrag() else { return }
        didDrag = true
        let item = NSDraggingItem(pasteboardWriter: url as NSURL)
        item.setDraggingFrame(bounds, contents: image)
        beginDraggingSession(with: [item], event: down, source: self)
    }

    override func mouseUp(with event: NSEvent) {
        if !didDrag, event.clickCount >= 1 { panel.annotateItem() }
        mouseDownEvent = nil
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        .copy
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        if operation != [] { panel.dismiss() }
    }
}

final class PillButton: NSButton {
    convenience init(title: String, target: AnyObject?, action: Selector) {
        self.init(frame: NSRect(x: 0, y: 0, width: 120, height: 30))
        self.target = target
        self.action = action
        isBordered = false
        wantsLayer = true
        layer?.backgroundColor = NSColor.white.withAlphaComponent(0.92).cgColor
        layer?.cornerRadius = 8
        attributedTitle = NSAttributedString(string: title, attributes: [
            .font: NSFont.systemFont(ofSize: 13, weight: .semibold),
            .foregroundColor: NSColor.black,
        ])
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 120).isActive = true
        heightAnchor.constraint(equalToConstant: 30).isActive = true
    }
}

final class IconButton: NSButton {
    convenience init(symbol: String, tip: String, target: AnyObject?, action: Selector) {
        self.init(frame: NSRect(x: 0, y: 0, width: 26, height: 26))
        self.target = target
        self.action = action
        image = NSImage(systemSymbolName: symbol, accessibilityDescription: tip)
        symbolConfiguration = .init(pointSize: 11, weight: .bold)
        contentTintColor = .white
        isBordered = false
        toolTip = tip
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.withAlphaComponent(0.55).cgColor
        layer?.cornerRadius = 13
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 26).isActive = true
        heightAnchor.constraint(equalToConstant: 26).isActive = true
    }
}
