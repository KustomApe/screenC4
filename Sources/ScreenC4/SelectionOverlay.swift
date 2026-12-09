import AppKit
import ScreenCaptureKit

enum SelectionMode { case screenshot, ocr, recording, scrolling }

enum SelectionResult {
    case area(screen: NSScreen, rect: CGRect)   // スクリーン内ローカル座標（左下原点, pt）
    case window(PickableWindow)
    case fullscreen(screen: NSScreen)
}

final class OverlayWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

/// 全ディスプレイを覆うオーバーレイで範囲 / ウィンドウを選択させる
@MainActor
final class SelectionOverlayController {
    let mode: SelectionMode
    let frozen: [CGDirectDisplayID: CGImage]
    let pickable: [PickableWindow]
    private(set) var hovered: PickableWindow?
    var windowMode: Bool {
        didSet {
            updateHover(globalPoint: NSEvent.mouseLocation)
            views.forEach { $0.resetSelection() }
        }
    }

    private var windows: [OverlayWindow] = []
    private var views: [SelectionView] = []
    private var continuation: CheckedContinuation<SelectionResult?, Never>?

    init(mode: SelectionMode, frozen: [CGDirectDisplayID: CGImage], pickable: [PickableWindow], windowMode: Bool) {
        self.mode = mode
        self.frozen = frozen
        self.pickable = pickable
        self.windowMode = windowMode && !pickable.isEmpty
    }

    func run() async -> SelectionResult? {
        await withCheckedContinuation { cont in
            continuation = cont
            show()
        }
    }

    private func show() {
        for screen in NSScreen.screens {
            let w = OverlayWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
            w.level = .screenSaver
            w.isOpaque = false
            w.backgroundColor = .clear
            w.hasShadow = false
            w.acceptsMouseMovedEvents = true
            w.isReleasedWhenClosed = false
            w.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
            w.setFrame(screen.frame, display: false)
            let v = SelectionView(frame: NSRect(origin: .zero, size: screen.frame.size),
                                  screen: screen, frozen: frozen[screen.displayID], controller: self)
            w.contentView = v
            windows.append(w)
            views.append(v)
            w.orderFrontRegardless()
        }
        NSApp.activate()
        let mouse = NSEvent.mouseLocation
        let idx = NSScreen.screens.firstIndex { NSMouseInRect(mouse, $0.frame, false) } ?? 0
        if windows.indices.contains(idx) {
            windows[idx].makeKey()
            windows[idx].makeFirstResponder(views[idx])
        }
        updateHover(globalPoint: mouse)
        NSCursor.crosshair.set()
    }

    func updateHover(globalPoint p: CGPoint) {
        let h = windowMode ? pickable.first { $0.globalFrame.contains(p) } : nil
        if h?.scWindow.windowID != hovered?.scWindow.windowID {
            hovered = h
            views.forEach { $0.needsDisplay = true }
        }
    }

    func finish(_ result: SelectionResult?) {
        guard let c = continuation else { return }
        continuation = nil
        windows.forEach { $0.orderOut(nil) }
        windows.removeAll()
        views.removeAll()
        NSCursor.arrow.set()
        c.resume(returning: result)
    }
}

final class SelectionView: NSView {
    private unowned let controller: SelectionOverlayController
    private let screen: NSScreen
    private let frozenCG: CGImage?
    private let frozenImage: NSImage?
    private var mouse: CGPoint?
    private var dragOrigin: CGPoint?
    private var selection: CGRect?

    init(frame: NSRect, screen: NSScreen, frozen: CGImage?, controller: SelectionOverlayController) {
        self.controller = controller
        self.screen = screen
        self.frozenCG = frozen
        self.frozenImage = frozen.map { NSImage(cgImage: $0, size: frame.size) }
        super.init(frame: frame)
        addTrackingArea(NSTrackingArea(rect: .zero,
                                       options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect, .cursorUpdate],
                                       owner: self, userInfo: nil))
        let m = NSEvent.mouseLocation
        if NSMouseInRect(m, screen.frame, false) {
            mouse = CGPoint(x: m.x - screen.frame.minX, y: m.y - screen.frame.minY)
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func cursorUpdate(with event: NSEvent) { NSCursor.crosshair.set() }

    func resetSelection() {
        selection = nil
        dragOrigin = nil
        needsDisplay = true
    }

    private func local(_ e: NSEvent) -> CGPoint {
        let p = convert(e.locationInWindow, from: nil)
        return CGPoint(x: min(max(p.x, 0), bounds.width), y: min(max(p.y, 0), bounds.height))
    }

    // MARK: Mouse

    override func mouseMoved(with event: NSEvent) {
        mouse = local(event)
        controller.updateHover(globalPoint: NSEvent.mouseLocation)
        NSCursor.crosshair.set()
        needsDisplay = true
    }

    override func mouseExited(with event: NSEvent) {
        mouse = nil
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeKey()
        window?.makeFirstResponder(self)
        dragOrigin = local(event)
        selection = nil
    }

    override func mouseDragged(with event: NSEvent) {
        guard let o = dragOrigin else { return }
        var p = local(event)
        if event.modifierFlags.contains(.shift) { // Shift: 正方形
            let side = max(abs(p.x - o.x), abs(p.y - o.y))
            p = CGPoint(x: o.x + (p.x >= o.x ? side : -side), y: o.y + (p.y >= o.y ? side : -side))
        }
        mouse = p
        selection = CGRect(x: min(o.x, p.x), y: min(o.y, p.y), width: abs(p.x - o.x), height: abs(p.y - o.y))
            .intersection(bounds)
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        defer { dragOrigin = nil }
        if let s = selection, s.width >= 4, s.height >= 4 {
            controller.finish(.area(screen: screen, rect: s.integral))
            return
        }
        selection = nil
        if controller.windowMode, let h = controller.hovered {
            controller.finish(.window(h))
        } else if controller.mode == .recording {
            controller.finish(.fullscreen(screen: screen))
        }
        needsDisplay = true
    }

    override func rightMouseDown(with event: NSEvent) { controller.finish(nil) }

    override func keyDown(with event: NSEvent) {
        switch Int(event.keyCode) {
        case 53: // Esc
            controller.finish(nil)
        case 49: // Space
            if controller.mode == .screenshot, !controller.pickable.isEmpty { controller.windowMode.toggle() }
        case 36, 76: // Return
            if controller.mode == .screenshot || controller.mode == .recording { controller.finish(.fullscreen(screen: screen)) }
        default:
            super.keyDown(with: event)
        }
    }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        NSColor.clear.set()
        dirtyRect.fill(using: .copy)
        frozenImage?.draw(in: bounds)

        let dim = NSColor.black.withAlphaComponent(0.4)

        if controller.windowMode {
            if let h = controller.hovered {
                let r = CGRect(x: h.globalFrame.minX - screen.frame.minX, y: h.globalFrame.minY - screen.frame.minY,
                               width: h.globalFrame.width, height: h.globalFrame.height)
                let path = NSBezierPath(rect: bounds)
                path.appendRect(r)
                path.windingRule = .evenOdd
                dim.setFill()
                path.fill()
                NSColor.systemBlue.withAlphaComponent(0.2).setFill()
                NSBezierPath(rect: r).fill()
                NSColor.systemBlue.setStroke()
                let b = NSBezierPath(rect: r.insetBy(dx: 1.5, dy: 1.5))
                b.lineWidth = 3
                b.stroke()
                if r.intersects(bounds) {
                    drawPill(h.title, center: CGPoint(x: r.midX, y: min(max(r.midY, 30), bounds.height - 30)))
                }
            } else {
                dim.setFill()
                NSBezierPath(rect: bounds).fill()
            }
            drawHint("クリックでウィンドウを撮影　スペース: 範囲選択に切替　Esc: キャンセル")
            return
        }

        if let s = selection, s.width > 0, s.height > 0 {
            let path = NSBezierPath(rect: bounds)
            path.appendRect(s)
            path.windingRule = .evenOdd
            dim.setFill()
            path.fill()
            let border = NSBezierPath(rect: s.insetBy(dx: -0.5, dy: -0.5))
            border.lineWidth = 1
            NSColor.white.setStroke()
            border.stroke()
            let label = "\(Int(s.width)) × \(Int(s.height))"
            let below = CGPoint(x: s.midX, y: s.minY - 18)
            drawPill(label, center: below.y > 16 ? below : CGPoint(x: s.midX, y: s.maxY + 18))
        } else {
            dim.setFill()
            NSBezierPath(rect: bounds).fill()
            if let m = mouse {
                NSColor.white.withAlphaComponent(0.6).setStroke()
                let cross = NSBezierPath()
                cross.move(to: CGPoint(x: 0, y: m.y + 0.5)); cross.line(to: CGPoint(x: bounds.width, y: m.y + 0.5))
                cross.move(to: CGPoint(x: m.x + 0.5, y: 0)); cross.line(to: CGPoint(x: m.x + 0.5, y: bounds.height))
                cross.lineWidth = 1
                cross.setLineDash([4, 4], count: 2, phase: 0)
                cross.stroke()
            }
        }

        if let m = mouse { drawLoupe(at: m) }

        switch controller.mode {
        case .screenshot:
            drawHint(controller.pickable.isEmpty
                     ? "ドラッグで範囲を選択　Return: 全画面　Esc: キャンセル"
                     : "ドラッグで範囲を選択　スペース: ウィンドウ選択　Return: 全画面　Esc: キャンセル")
        case .ocr:
            drawHint("テキストを認識する範囲をドラッグ　Esc: キャンセル")
        case .recording:
            drawHint("収録する範囲をドラッグ（クリックで画面全体）　Esc: キャンセル")
        case .scrolling:
            drawHint("スクロールキャプチャする範囲をドラッグ　Esc: キャンセル")
        }
    }

    private func drawLoupe(at p: CGPoint) {
        guard let cg = frozenCG, let ctx = NSGraphicsContext.current?.cgContext else { return }
        let s = CGFloat(cg.width) / bounds.width
        let n: CGFloat = 15
        let src = CGRect(x: (p.x - n / 2) * s, y: (bounds.height - p.y - n / 2) * s, width: n * s, height: n * s).integral
        guard let crop = cg.cropping(to: src) else { return }
        let size: CGFloat = 120
        var box = CGRect(x: p.x + 22, y: p.y - 22 - size, width: size, height: size)
        if box.maxX > bounds.maxX { box.origin.x = p.x - 22 - size }
        if box.minY < bounds.minY { box.origin.y = p.y + 22 }

        ctx.saveGState()
        let clip = NSBezierPath(roundedRect: box, xRadius: 10, yRadius: 10)
        clip.addClip()
        ctx.interpolationQuality = .none
        ctx.draw(crop, in: box)
        // 中心ピクセル
        let cell = size / n
        NSColor.white.setStroke()
        let center = NSBezierPath(rect: CGRect(x: box.midX - cell / 2, y: box.midY - cell / 2, width: cell, height: cell))
        center.lineWidth = 1.5
        center.stroke()
        ctx.restoreGState()

        NSColor.white.withAlphaComponent(0.9).setStroke()
        clip.lineWidth = 2
        clip.stroke()

        let gx = Int(p.x + screen.frame.minX), gy = Int(bounds.height - p.y)
        drawPill("\(gx), \(gy)", center: CGPoint(x: box.midX, y: box.minY - 14), fontSize: 11)
    }

    private func drawPill(_ text: String, center: CGPoint, fontSize: CGFloat = 12) {
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedDigitSystemFont(ofSize: fontSize, weight: .medium),
            .foregroundColor: NSColor.white,
        ]
        let str = NSAttributedString(string: text, attributes: attrs)
        let size = str.size()
        let rect = CGRect(x: center.x - size.width / 2 - 8, y: center.y - size.height / 2 - 3,
                          width: size.width + 16, height: size.height + 6)
        NSColor.black.withAlphaComponent(0.75).setFill()
        NSBezierPath(roundedRect: rect, xRadius: rect.height / 2, yRadius: rect.height / 2).fill()
        str.draw(at: CGPoint(x: rect.minX + 8, y: rect.minY + 3))
    }

    private func drawHint(_ text: String) {
        guard screen == NSScreen.underMouse || NSScreen.screens.count == 1 else { return }
        drawPill(text, center: CGPoint(x: bounds.midX, y: bounds.height - 60), fontSize: 13)
    }
}
