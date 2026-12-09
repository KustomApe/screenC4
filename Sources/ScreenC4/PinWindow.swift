import AppKit

/// スクリーンショットを最前面に浮かべて表示する（ピン留め）
@MainActor
final class PinWindowController: NSObject, NSWindowDelegate {
    private static var pins: [PinWindowController] = []
    let panel: PinPanel
    let shot: Screenshot

    static func open(_ shot: Screenshot) {
        let c = PinWindowController(shot: shot)
        pins.append(c)
        c.panel.makeKeyAndOrderFront(nil)
    }

    private init(shot: Screenshot) {
        self.shot = shot
        var size = shot.pointSize
        let vf = NSScreen.underMouse.visibleFrame
        let limit = min(vf.width * 0.6 / size.width, vf.height * 0.6 / size.height, 1)
        size = NSSize(width: max(40, size.width * limit), height: max(40, size.height * limit))
        let m = NSEvent.mouseLocation
        var origin = CGPoint(x: m.x - size.width / 2, y: m.y - size.height / 2)
        origin.x = min(max(origin.x, vf.minX), vf.maxX - size.width)
        origin.y = min(max(origin.y, vf.minY), vf.maxY - size.height)

        panel = PinPanel(contentRect: NSRect(origin: origin, size: size),
                         styleMask: [.borderless, .resizable, .nonactivatingPanel], backing: .buffered, defer: false)
        super.init()
        panel.level = .floating
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.isMovableByWindowBackground = true
        panel.isReleasedWhenClosed = false
        panel.contentAspectRatio = shot.pointSize
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.delegate = self
        let view = PinView(frame: NSRect(origin: .zero, size: size), image: shot.nsImage)
        view.autoresizingMask = [.width, .height]
        view.controller = self
        panel.contentView = view
    }

    func close() { panel.close() }

    func windowWillClose(_ notification: Notification) {
        PinWindowController.pins.removeAll { $0 === self }
    }

    @objc func copyImage() { ImageExporter.copy(shot.image, scale: shot.scale); Toast.show("コピーしました", symbol: "doc.on.doc.fill") }
    @objc func saveImage() {
        if let url = try? ImageExporter.save(shot) { Toast.show("保存しました：\(url.lastPathComponent)", symbol: "square.and.arrow.down.fill") }
    }
    @objc func annotate() { EditorWindowController.open(shot); close() }
    @objc func closePin() { close() }
    @objc func setOpacity(_ sender: NSMenuItem) { panel.alphaValue = CGFloat(sender.tag) / 100 }
    @objc func resetSize() {
        let f = panel.frame
        panel.setFrame(NSRect(x: f.minX, y: f.maxY - shot.pointSize.height, width: shot.pointSize.width, height: shot.pointSize.height), display: true)
    }
}

final class PinPanel: NSPanel {
    override var canBecomeKey: Bool { true }
}

final class PinView: NSView {
    weak var controller: PinWindowController?
    private let image: NSImage

    init(frame: NSRect, image: NSImage) {
        self.image = image
        super.init(frame: frame)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override var acceptsFirstResponder: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        image.draw(in: bounds, from: .zero, operation: .copy, fraction: 1)
        NSColor.white.withAlphaComponent(0.35).setStroke()
        let b = NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5))
        b.lineWidth = 1
        b.stroke()
    }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 { controller?.close(); return }
        window?.performDrag(with: event)
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 53 { controller?.close() } else { super.keyDown(with: event) }
    }

    @objc func copy(_ sender: Any?) { controller?.copyImage() }

    /// スクロールで拡大縮小
    override func scrollWheel(with event: NSEvent) {
        guard let w = window else { return }
        let factor = 1 + event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 0.005 : 0.05)
        let f = w.frame
        let newW = max(60, f.width * factor)
        let newH = newW * f.height / f.width
        w.setFrame(NSRect(x: f.midX - newW / 2, y: f.midY - newH / 2, width: newW, height: newH), display: true)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let c = controller else { return nil }
        let m = NSMenu()
        m.addItem(withTitle: "コピー", action: #selector(PinWindowController.copyImage), keyEquivalent: "").target = c
        m.addItem(withTitle: "保存", action: #selector(PinWindowController.saveImage), keyEquivalent: "").target = c
        m.addItem(withTitle: "注釈を付ける", action: #selector(PinWindowController.annotate), keyEquivalent: "").target = c
        m.addItem(withTitle: "元のサイズ", action: #selector(PinWindowController.resetSize), keyEquivalent: "").target = c
        let opacity = NSMenuItem(title: "不透明度", action: nil, keyEquivalent: "")
        let sub = NSMenu()
        for v in [100, 80, 60, 40, 20] {
            let it = sub.addItem(withTitle: "\(v)%", action: #selector(PinWindowController.setOpacity(_:)), keyEquivalent: "")
            it.tag = v
            it.target = c
            it.state = Int((window?.alphaValue ?? 1) * 100) == v ? .on : .off
        }
        opacity.submenu = sub
        m.addItem(opacity)
        m.addItem(.separator())
        m.addItem(withTitle: "閉じる", action: #selector(PinWindowController.closePin), keyEquivalent: "").target = c
        return m
    }
}
