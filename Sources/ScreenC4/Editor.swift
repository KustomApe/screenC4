import AppKit
import CoreImage
import CoreImage.CIFilterBuiltins
import UniformTypeIdentifiers

// MARK: - Window

@MainActor
final class EditorWindowController: NSWindowController, NSWindowDelegate {
    private static var editors: [EditorWindowController] = []

    let canvas: CanvasView
    private let scrollView = NSScrollView()
    private var toolControl: NSSegmentedControl!
    private var widthControl: NSSegmentedControl!
    private var swatches: [SwatchButton] = []
    private let colorWell = NSColorWell(style: .minimal)

    static let palette: [NSColor] = [.systemRed, .systemOrange, .systemYellow, .systemGreen, .systemBlue, .systemPurple, .black, .white]
    static let widths: [CGFloat] = [2, 4, 7]

    static func open(_ shot: Screenshot) {
        let c = EditorWindowController(shot: shot)
        editors.append(c)
        NSApp.setActivationPolicy(.regular)
        c.showWindow(nil)
        c.window?.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    static func open(url: URL) {
        guard let shot = ImageExporter.loadImage(at: url) else {
            Toast.show("画像を開けませんでした", symbol: "exclamationmark.triangle.fill")
            return
        }
        open(shot)
    }

    private init(shot: Screenshot) {
        canvas = CanvasView(shot: shot)
        let vf = NSScreen.underMouse.visibleFrame
        let toolbarH: CGFloat = 52
        let fit = min(1, (vf.width * 0.85) / shot.pointSize.width, (vf.height * 0.85 - toolbarH) / shot.pointSize.height)
        let contentSize = NSSize(width: max(860, shot.pointSize.width * fit + 40),
                                 height: max(480, shot.pointSize.height * fit + toolbarH + 40))
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: contentSize),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.title = "ScreenC4 — 注釈"
        window.titlebarAppearsTransparent = false
        window.isReleasedWhenClosed = false
        window.minSize = NSSize(width: 760, height: 360)
        super.init(window: window)
        window.delegate = self
        buildUI(contentSize: contentSize, toolbarH: toolbarH)
        window.center()
        scrollView.magnification = fit
        canvas.onToolChange = { [weak self] t in self?.toolControl.selectedSegment = t.rawValue }
    }

    required init?(coder: NSCoder) { fatalError() }

    private func buildUI(contentSize: NSSize, toolbarH: CGFloat) {
        guard let content = window?.contentView else { return }

        // ツールバー
        toolControl = NSSegmentedControl(images: Tool.allCases.map { NSImage(systemSymbolName: $0.symbol, accessibilityDescription: $0.title) ?? NSImage() },
                                         trackingMode: .selectOne, target: self, action: #selector(toolChanged))
        for t in Tool.allCases { toolControl.setToolTip(t.title, forSegment: t.rawValue) }
        toolControl.selectedSegment = canvas.tool.rawValue
        toolControl.segmentStyle = .separated

        swatches = Self.palette.map { c in
            let b = SwatchButton(color: c, target: self, action: #selector(swatchClicked(_:)))
            return b
        }
        colorWell.color = canvas.color
        colorWell.target = self
        colorWell.action = #selector(colorWellChanged)
        colorWell.toolTip = "カスタムカラー"
        updateSwatchSelection()

        widthControl = NSSegmentedControl(labels: ["細", "中", "太"], trackingMode: .selectOne, target: self, action: #selector(widthChanged))
        widthControl.selectedSegment = 1
        widthControl.toolTip = "線の太さ / 文字サイズ"

        let undo = NSButton(image: NSImage(systemSymbolName: "arrow.uturn.backward", accessibilityDescription: "取り消す")!, target: canvas, action: #selector(CanvasView.undo(_:)))
        undo.toolTip = "取り消す (⌘Z)"
        let redo = NSButton(image: NSImage(systemSymbolName: "arrow.uturn.forward", accessibilityDescription: "やり直す")!, target: canvas, action: #selector(CanvasView.redo(_:)))
        redo.toolTip = "やり直す (⇧⌘Z)"
        for b in [undo, redo] { b.bezelStyle = .texturedRounded }

        let pin = NSButton(title: "ピン", image: NSImage(systemSymbolName: "pin", accessibilityDescription: nil)!, target: self, action: #selector(pinImage))
        let copy = NSButton(title: "コピー", image: NSImage(systemSymbolName: "doc.on.doc", accessibilityDescription: nil)!, target: self, action: #selector(copyImage))
        let save = NSButton(title: "保存", image: NSImage(systemSymbolName: "square.and.arrow.down", accessibilityDescription: nil)!, target: self, action: #selector(quickSave(_:)))
        save.keyEquivalent = ""
        save.bezelColor = .controlAccentColor
        for b in [pin, copy, save] { b.bezelStyle = .rounded; b.imagePosition = .imageLeading }

        let colors = NSStackView(views: swatches + [colorWell])
        colors.spacing = 4
        let spacer = NSView()
        spacer.setContentHuggingPriority(.init(1), for: .horizontal)

        let bar = NSStackView(views: [toolControl, separator(), colors, separator(), widthControl, spacer, undo, redo, separator(), pin, copy, save])
        bar.orientation = .horizontal
        bar.spacing = 10
        bar.edgeInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12)
        bar.translatesAutoresizingMaskIntoConstraints = false

        let barBG = NSVisualEffectView()
        barBG.material = .titlebar
        barBG.blendingMode = .withinWindow
        barBG.translatesAutoresizingMaskIntoConstraints = false
        barBG.addSubview(bar)

        // キャンバス
        let clip = CenteringClipView()
        scrollView.contentView = clip
        scrollView.documentView = canvas
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.allowsMagnification = true
        scrollView.minMagnification = 0.1
        scrollView.maxMagnification = 8
        scrollView.backgroundColor = NSColor(white: 0.16, alpha: 1)
        scrollView.drawsBackground = true
        scrollView.translatesAutoresizingMaskIntoConstraints = false

        content.addSubview(scrollView)
        content.addSubview(barBG)
        let top = (window?.contentLayoutGuide as? NSLayoutGuide)?.topAnchor ?? content.topAnchor
        NSLayoutConstraint.activate([
            barBG.topAnchor.constraint(equalTo: top),
            barBG.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            barBG.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            barBG.heightAnchor.constraint(equalToConstant: toolbarH),
            bar.leadingAnchor.constraint(equalTo: barBG.leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: barBG.trailingAnchor),
            bar.centerYAnchor.constraint(equalTo: barBG.centerYAnchor),
            scrollView.topAnchor.constraint(equalTo: barBG.bottomAnchor),
            scrollView.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: content.bottomAnchor),
        ])
        window?.initialFirstResponder = canvas
    }

    private func separator() -> NSView {
        let v = NSBox()
        v.boxType = .separator
        v.translatesAutoresizingMaskIntoConstraints = false
        v.heightAnchor.constraint(equalToConstant: 24).isActive = true
        return v
    }

    private func updateSwatchSelection() {
        for s in swatches { s.isSelectedSwatch = s.color == canvas.color }
    }

    // MARK: Actions

    @objc private func toolChanged() {
        canvas.tool = Tool(rawValue: toolControl.selectedSegment) ?? .arrow
        window?.makeFirstResponder(canvas)
    }

    @objc private func swatchClicked(_ sender: SwatchButton) {
        canvas.color = sender.color
        colorWell.color = sender.color
        updateSwatchSelection()
    }

    @objc private func colorWellChanged() {
        canvas.color = colorWell.color
        updateSwatchSelection()
    }

    @objc private func widthChanged() {
        canvas.lineWidth = Self.widths[max(0, widthControl.selectedSegment)]
    }

    @objc func copyImage() {
        canvas.commitText()
        guard let img = canvas.renderedImage() else { return }
        ImageExporter.copy(img, scale: canvas.scale)
        Toast.show("コピーしました", symbol: "doc.on.doc.fill")
    }

    @objc func quickSave(_ sender: Any?) {
        canvas.commitText()
        guard let img = canvas.renderedImage() else { return }
        do {
            let url = try ImageExporter.save(img, scale: canvas.scale)
            Toast.show("保存しました：\(url.lastPathComponent)", symbol: "square.and.arrow.down.fill")
        } catch {
            CaptureCoordinator.shared.showError(error)
        }
    }

    @objc func saveAs(_ sender: Any?) {
        canvas.commitText()
        guard let img = canvas.renderedImage(), let window else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png, .jpeg]
        panel.directoryURL = Settings.saveDirectory
        panel.nameFieldStringValue = ImageExporter.uniqueURL(prefix: "ScreenC4", ext: ImageExporter.fileExtension, in: Settings.saveDirectory).lastPathComponent
        panel.beginSheetModal(for: window) { resp in
            guard resp == .OK, let url = panel.url else { return }
            MainActor.assumeIsolated {
                do { try ImageExporter.save(img, scale: self.canvas.scale, to: url) } catch { CaptureCoordinator.shared.showError(error) }
            }
        }
    }

    @objc private func pinImage() {
        canvas.commitText()
        guard let img = canvas.renderedImage() else { return }
        PinWindowController.open(Screenshot(image: img, scale: canvas.scale))
    }

    func windowWillClose(_ notification: Notification) {
        Self.editors.removeAll { $0 === self }
        if Self.editors.isEmpty {
            DispatchQueue.main.async { NSApp.setActivationPolicy(.accessory) }
        }
    }
}

final class CenteringClipView: NSClipView {
    override func constrainBoundsRect(_ proposedBounds: NSRect) -> NSRect {
        var r = super.constrainBoundsRect(proposedBounds)
        if let doc = documentView {
            if r.width > doc.frame.width { r.origin.x = (doc.frame.width - r.width) / 2 }
            if r.height > doc.frame.height { r.origin.y = (doc.frame.height - r.height) / 2 }
        }
        return r
    }
}

final class SwatchButton: NSButton {
    let color: NSColor
    var isSelectedSwatch = false { didSet { needsDisplay = true } }

    init(color: NSColor, target: AnyObject, action: Selector) {
        self.color = color
        super.init(frame: NSRect(x: 0, y: 0, width: 20, height: 20))
        self.target = target
        self.action = action
        isBordered = false
        title = ""
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 20).isActive = true
        heightAnchor.constraint(equalToConstant: 20).isActive = true
    }

    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirtyRect: NSRect) {
        let r = bounds.insetBy(dx: 3, dy: 3)
        color.setFill()
        NSBezierPath(ovalIn: r).fill()
        NSColor.separatorColor.setStroke()
        NSBezierPath(ovalIn: r).stroke()
        if isSelectedSwatch {
            let ring = NSBezierPath(ovalIn: bounds.insetBy(dx: 0.75, dy: 0.75))
            ring.lineWidth = 1.5
            NSColor.controlAccentColor.setStroke()
            ring.stroke()
        }
    }
}

// MARK: - Canvas

final class CanvasView: NSView, NSTextFieldDelegate {
    let baseCG: CGImage
    let scale: CGFloat
    private let baseImage: NSImage
    private lazy var pixelated: NSImage = makePixelated()

    private(set) var state = EditorState()
    private var undoStack: [EditorState] = []
    private var redoStack: [EditorState] = []

    var tool: Tool = .arrow { didSet { selectedIndex = nil; commitText(); window?.invalidateCursorRects(for: self); needsDisplay = true } }
    var color: NSColor = .systemRed { didSet { applyStyleToSelection() } }
    var lineWidth: CGFloat = 4 { didSet { applyStyleToSelection() } }
    var onToolChange: ((Tool) -> Void)?

    private var current: Annotation?
    private var selectedIndex: Int?
    private var dragStart: CGPoint?
    private var lastPoint: CGPoint?
    private var movedSinceDown = false
    private var cropDraft: CGRect?
    private var textField: NSTextField?

    init(shot: Screenshot) {
        baseCG = shot.image
        scale = shot.scale
        baseImage = shot.nsImage
        super.init(frame: NSRect(origin: .zero, size: shot.pointSize))
    }

    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: tool == .select ? .arrow : (tool == .text ? .iBeam : .crosshair))
    }

    private func makePixelated() -> NSImage {
        let ci = CIImage(cgImage: baseCG)
        let f = CIFilter.pixellate()
        f.inputImage = ci.clampedToExtent()
        f.scale = Float(max(10, 12 * scale))
        f.center = .zero
        guard let out = f.outputImage?.cropped(to: ci.extent),
              let cg = CIContext().createCGImage(out, from: ci.extent) else { return baseImage }
        return NSImage(cgImage: cg, size: bounds.size)
    }

    // MARK: State

    private func pushUndo() {
        undoStack.append(state)
        if undoStack.count > 200 { undoStack.removeFirst() }
        redoStack.removeAll()
    }

    private func mutate(_ change: (inout EditorState) -> Void) {
        pushUndo()
        change(&state)
        needsDisplay = true
    }

    #if DEBUG
    func setDebugState(_ s: EditorState) { state = s; needsDisplay = true }
    #endif

    @objc func undo(_ sender: Any?) {
        commitText()
        guard let prev = undoStack.popLast() else { NSSound.beep(); return }
        redoStack.append(state)
        state = prev
        selectedIndex = nil
        needsDisplay = true
    }

    @objc func redo(_ sender: Any?) {
        guard let next = redoStack.popLast() else { NSSound.beep(); return }
        undoStack.append(state)
        state = next
        selectedIndex = nil
        needsDisplay = true
    }

    @objc func copy(_ sender: Any?) {
        (window?.windowController as? EditorWindowController)?.copyImage()
    }

    private func applyStyleToSelection() {
        guard let i = selectedIndex, state.annotations.indices.contains(i) else { return }
        mutate {
            $0.annotations[i].color = color
            $0.annotations[i].width = lineWidth
        }
    }

    private var nextCounter: Int {
        (state.annotations.filter { $0.kind == .counter }.map(\.number).max() ?? 0) + 1
    }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        drawContent()

        if let c = current { AnnotationRenderer.draw(c, pixelated: pixelated, imageRect: bounds) }

        if tool == .select, let i = selectedIndex, state.annotations.indices.contains(i) {
            let r = state.annotations[i].bounds.insetBy(dx: -4, dy: -4)
            let p = NSBezierPath(rect: r)
            p.setLineDash([4, 3], count: 2, phase: 0)
            p.lineWidth = 1
            NSColor.controlAccentColor.setStroke()
            p.stroke()
        }

        let crop = cropDraft ?? state.crop
        if let crop {
            let path = NSBezierPath(rect: bounds)
            path.appendRect(crop)
            path.windingRule = .evenOdd
            NSColor.black.withAlphaComponent(0.55).setFill()
            path.fill()
            let b = NSBezierPath(rect: crop)
            b.lineWidth = 1.5
            b.setLineDash([6, 4], count: 2, phase: 0)
            NSColor.white.setStroke()
            b.stroke()
        }
    }

    /// 画像 + 確定済み注釈（書き出しでも使用）
    private func drawContent() {
        baseImage.draw(in: bounds, from: .zero, operation: .copy, fraction: 1, respectFlipped: true, hints: nil)
        for a in state.annotations {
            AnnotationRenderer.draw(a, pixelated: pixelated, imageRect: bounds)
        }
    }

    func renderedImage() -> CGImage? {
        let pw = baseCG.width, ph = baseCG.height
        let cs = baseCG.colorSpace.flatMap { $0.supportsOutput ? $0 : nil } ?? CGColorSpace(name: CGColorSpace.sRGB)!
        guard let ctx = CGContext(data: nil, width: pw, height: ph, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.translateBy(x: 0, y: CGFloat(ph))
        ctx.scaleBy(x: CGFloat(pw) / bounds.width, y: -CGFloat(ph) / bounds.height)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
        drawContent()
        NSGraphicsContext.restoreGraphicsState()
        guard var img = ctx.makeImage() else { return nil }
        if let crop = state.crop {
            let sx = CGFloat(pw) / bounds.width, sy = CGFloat(ph) / bounds.height
            let r = CGRect(x: crop.minX * sx, y: crop.minY * sy, width: crop.width * sx, height: crop.height * sy).integral
            img = img.cropping(to: r) ?? img
        }
        return img
    }

    // MARK: Mouse

    private func point(_ e: NSEvent) -> CGPoint { convert(e.locationInWindow, from: nil) }

    override func mouseDown(with event: NSEvent) {
        commitText()
        window?.makeFirstResponder(self)
        let p = point(event)
        dragStart = p
        lastPoint = p
        movedSinceDown = false

        switch tool {
        case .select:
            selectedIndex = state.annotations.lastIndex { $0.hitTest(p) }
        case .text:
            if event.clickCount == 2, let i = state.annotations.lastIndex(where: { $0.kind == .text && $0.hitTest(p) }) {
                editText(at: i)
            } else {
                beginText(at: p, initial: "")
            }
        case .counter:
            mutate { $0.annotations.append(Annotation(kind: .counter, points: [p], color: color, width: lineWidth, number: nextCounter)) }
        case .crop:
            cropDraft = nil
        default:
            let kind: Annotation.Kind = switch tool {
            case .arrow: .arrow
            case .line: .line
            case .rect: .rect
            case .ellipse: .ellipse
            case .pen: .pen
            case .highlighter: .highlighter
            default: .pixelate
            }
            current = Annotation(kind: kind, points: [p, p], color: color, width: lineWidth)
            if kind == .pen || kind == .highlighter { current?.points = [p] }
        }
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start = dragStart else { return }
        var p = point(event)
        p = CGPoint(x: min(max(p.x, 0), bounds.width), y: min(max(p.y, 0), bounds.height))
        let shift = event.modifierFlags.contains(.shift)

        switch tool {
        case .select:
            guard let i = selectedIndex, let last = lastPoint else { break }
            if !movedSinceDown { pushUndo(); movedSinceDown = true }
            state.annotations[i].offset(dx: p.x - last.x, dy: p.y - last.y)
        case .crop:
            cropDraft = CGRect(x: min(start.x, p.x), y: min(start.y, p.y), width: abs(p.x - start.x), height: abs(p.y - start.y))
        case .pen, .highlighter:
            current?.points.append(p)
        case .arrow, .line:
            if shift { // 45° 単位にスナップ
                let a = atan2(p.y - start.y, p.x - start.x)
                let snapped = (a / (.pi / 4)).rounded() * (.pi / 4)
                let len = hypot(p.x - start.x, p.y - start.y)
                p = CGPoint(x: start.x + cos(snapped) * len, y: start.y + sin(snapped) * len)
            }
            current?.points = [start, p]
        default:
            if shift { // 正方形 / 正円
                let side = max(abs(p.x - start.x), abs(p.y - start.y))
                p = CGPoint(x: start.x + (p.x >= start.x ? side : -side), y: start.y + (p.y >= start.y ? side : -side))
            }
            current?.points = [start, p]
        }
        lastPoint = p
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        defer { dragStart = nil; lastPoint = nil; current = nil; needsDisplay = true }
        switch tool {
        case .crop:
            if let d = cropDraft, d.width > 5, d.height > 5 {
                mutate { $0.crop = d.integral }
            } else if state.crop != nil {
                mutate { $0.crop = nil } // クリックで切り抜き解除
            }
            cropDraft = nil
        default:
            if let c = current, c.isMeaningful {
                mutate { $0.annotations.append(c) }
            }
        }
    }

    // MARK: Keyboard

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .control, .option])
        if event.keyCode == 51 || event.keyCode == 117 { // Delete
            if let i = selectedIndex, state.annotations.indices.contains(i) {
                mutate { $0.annotations.remove(at: i) }
                selectedIndex = nil
            }
            return
        }
        if event.keyCode == 53 { selectedIndex = nil; cropDraft = nil; needsDisplay = true; return }
        if flags.isEmpty, let ch = event.charactersIgnoringModifiers?.lowercased().first,
           let t = Tool.allCases.first(where: { $0.shortcut == ch }) {
            tool = t
            onToolChange?(t)
            return
        }
        super.keyDown(with: event)
    }

    // MARK: Text

    private func beginText(at p: CGPoint, initial: String) {
        let style = Annotation(kind: .text, points: [p], color: color, width: lineWidth)
        let font = NSFont.systemFont(ofSize: style.fontSize, weight: .bold)
        let tf = NSTextField(string: initial)
        tf.font = font
        tf.textColor = color
        tf.isBordered = false
        tf.isBezeled = false
        tf.drawsBackground = true
        tf.backgroundColor = NSColor.white.withAlphaComponent(0.15)
        tf.focusRingType = .none
        tf.placeholderString = "テキスト"
        tf.delegate = self
        tf.sizeToFit()
        tf.frame = NSRect(x: p.x - 2, y: p.y, width: max(120, tf.frame.width + 20), height: tf.frame.height)
        addSubview(tf)
        textField = tf
        window?.makeFirstResponder(tf)
    }

    private func editText(at index: Int) {
        let a = state.annotations[index]
        color = a.color
        lineWidth = a.width
        mutate { $0.annotations.remove(at: index) }
        beginText(at: a.points[0], initial: a.text)
    }

    func controlTextDidChange(_ obj: Notification) {
        guard let tf = textField else { return }
        let w = tf.frame.width
        tf.sizeToFit()
        tf.frame.size.width = max(w, tf.frame.width + 20)
    }

    func controlTextDidEndEditing(_ obj: Notification) { commitText() }

    func commitText() {
        guard let tf = textField else { return }
        textField = nil
        let text = tf.stringValue
        let origin = CGPoint(x: tf.frame.minX + 2, y: tf.frame.minY)
        tf.removeFromSuperview()
        let a = Annotation(kind: .text, points: [origin], color: color, width: lineWidth, text: text)
        if a.isMeaningful { mutate { $0.annotations.append(a) } }
        window?.makeFirstResponder(self)
    }
}
