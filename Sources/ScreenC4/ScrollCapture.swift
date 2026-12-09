import AppKit
import ScreenCaptureKit

/// スクロールキャプチャ: 選択範囲を連続撮影し、ユーザーのスクロールに合わせて縦につなぎ合わせる
@MainActor
final class ScrollCaptureSession {
    static private(set) var current: ScrollCaptureSession?

    private let screen: NSScreen
    private let rect: CGRect        // スクリーン内ローカル座標（左下原点, pt）
    private let stitcher = ScrollStitcher()
    private var frameWindow: RecordingFrameWindow?
    private var panel: ScrollControlPanel?
    private var finished = false
    private var cancelled = false

    init(screen: NSScreen, rect: CGRect) {
        self.screen = screen
        self.rect = rect
    }

    func finish() { finished = true }
    func cancel() { cancelled = true; finished = true }

    func run() async throws -> Screenshot? {
        Self.current = self
        defer {
            Self.current = nil
            frameWindow?.orderOut(nil)
            panel?.orderOut(nil)
        }

        let global = rect.offsetBy(dx: screen.frame.minX, dy: screen.frame.minY)
        let fw = RecordingFrameWindow(around: global, color: .systemBlue)
        fw.orderFrontRegardless()
        frameWindow = fw
        let p = ScrollControlPanel(session: self)
        p.place(near: global, on: screen)
        p.orderFrontRegardless()
        panel = p

        // 自分のウィンドウ（枠・パネル）を表示してから取得すると確実に除外できる
        let content = try await CaptureService.shareableContent()
        guard let display = content.displays.first(where: { $0.displayID == screen.displayID }) else {
            throw CaptureError.displayNotFound
        }
        let filter = SCContentFilter(display: display, excludingApplications: CaptureService.ownApps(in: content), exceptingWindows: [])
        let scale = screen.backingScaleFactor
        let config = SCStreamConfiguration()
        config.sourceRect = CGRect(x: rect.minX, y: screen.frame.height - rect.maxY, width: rect.width, height: rect.height)
        config.width = Int(rect.width * scale)
        config.height = Int(rect.height * scale)
        config.showsCursor = false
        config.captureResolution = .best

        try? await Task.sleep(for: .milliseconds(150))
        while !finished {
            let img = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
            let status = await stitcher.add(img)
            panel?.update(status, scale: scale)
            if status.isFull { break }
            try? await Task.sleep(for: .milliseconds(100))
        }
        if cancelled { return nil }
        guard let image = await stitcher.makeImage() else { return nil }
        return Screenshot(image: image, scale: scale)
    }
}

/// 進行状況と「完了」「キャンセル」ボタンを出す小さなパネル
final class ScrollControlPanel: NSPanel {
    private let label = NSTextField(labelWithString: "範囲内をゆっくり下へスクロールしてください")
    private let sizeLabel = NSTextField(labelWithString: "")
    private weak var session: ScrollCaptureSession?

    init(session: ScrollCaptureSession) {
        self.session = session
        super.init(contentRect: NSRect(x: 0, y: 0, width: 460, height: 48),
                   styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        level = .statusBar
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        appearance = NSAppearance(named: .vibrantDark)

        label.font = .systemFont(ofSize: 12, weight: .medium)
        label.textColor = .white
        sizeLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        sizeLabel.textColor = .secondaryLabelColor
        let texts = NSStackView(views: [label, sizeLabel])
        texts.orientation = .vertical
        texts.alignment = .leading
        texts.spacing = 1

        let cancel = NSButton(title: "キャンセル", target: self, action: #selector(cancelTapped))
        cancel.bezelStyle = .rounded
        let done = NSButton(title: "完了", target: self, action: #selector(doneTapped))
        done.bezelStyle = .rounded
        done.bezelColor = .controlAccentColor
        let spacer = NSView()
        spacer.setContentHuggingPriority(.init(1), for: .horizontal)

        let stack = NSStackView(views: [NSImageView(image: NSImage(systemSymbolName: "arrow.down.doc", accessibilityDescription: nil)!),
                                        texts, spacer, cancel, done])
        stack.spacing = 10
        stack.edgeInsets = NSEdgeInsets(top: 8, left: 14, bottom: 8, right: 10)
        stack.translatesAutoresizingMaskIntoConstraints = false

        let effect = NSVisualEffectView()
        effect.material = .hudWindow
        effect.state = .active
        effect.blendingMode = .behindWindow
        effect.wantsLayer = true
        effect.layer?.cornerRadius = 12
        effect.layer?.masksToBounds = true
        effect.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: effect.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: effect.trailingAnchor),
            stack.topAnchor.constraint(equalTo: effect.topAnchor),
            stack.bottomAnchor.constraint(equalTo: effect.bottomAnchor),
        ])
        contentView = effect
    }

    override var canBecomeKey: Bool { false }

    /// 撮影範囲に重ならない位置（下 → 上 → 範囲内下端）に置く
    func place(near rect: CGRect, on screen: NSScreen) {
        let vf = screen.visibleFrame
        let size = frame.size
        var x = rect.midX - size.width / 2
        x = min(max(x, vf.minX + 8), vf.maxX - size.width - 8)
        var y = rect.minY - size.height - 14
        if y < vf.minY + 8 { y = rect.maxY + 14 }
        if y + size.height > vf.maxY - 8 { y = rect.minY + 14 }
        setFrameOrigin(CGPoint(x: x, y: y))
    }

    func update(_ status: ScrollStitcher.Status, scale: CGFloat) {
        let h = Int(CGFloat(status.height) / scale)
        sizeLabel.stringValue = "高さ \(h) pt・\(status.frames) コマ"
        if status.isFull {
            label.stringValue = "最大の長さに達しました"
        } else if status.lostTrack {
            label.stringValue = "⚠️ 追従できません。少し戻してゆっくりスクロールしてください"
        } else {
            label.stringValue = "範囲内をゆっくり下へスクロールしてください"
        }
    }

    @objc private func doneTapped() { session?.finish() }
    @objc private func cancelTapped() { session?.cancel() }
}

/// 連続フレームの重なり位置を行ごとの特徴量で求めて縦に連結する
actor ScrollStitcher {
    struct Status {
        var height: Int
        var frames: Int
        var lostTrack: Bool
        var isFull: Bool
    }

    private let bands = 24
    private let maxHeight = 40_000
    private var width = 0
    private var frameHeight = 0
    private var result: [UInt8] = []
    private var resultRows = 0
    private var last: [UInt8] = []
    private var lastFeatures: [Float] = []
    private var frames = 0

    func add(_ image: CGImage) -> Status {
        guard let px = Self.rgba(image) else { return status(lost: false) }
        let w = image.width, h = image.height

        if last.isEmpty || w != width || h != frameHeight {
            width = w
            frameHeight = h
            result = px
            resultRows = h
            last = px
            lastFeatures = features(px, w: w, h: h)
            frames = 1
            return status(lost: false)
        }

        let f = features(px, w: w, h: h)
        // 変化なし
        if rowsDiff(lastFeatures, 0, f, 0, count: h, step: 4) < 0.3 { return status(lost: false) }

        // 固定ヘッダー / フッター（位置が変わらない行）を検出
        var header = 0
        while header < h / 3, rowDiff(lastFeatures, header, f, header) < 0.5 { header += 1 }
        var footer = 0
        while footer < h / 3, rowDiff(lastFeatures, h - 1 - footer, f, h - 1 - footer) < 0.5 { footer += 1 }
        let top = header, bottom = h - footer
        let mid = bottom - top
        let minOverlap = max(24, mid / 8)
        guard mid > minOverlap + 1 else { return status(lost: true) }

        // A[top + dy + i] == B[top + i] となる dy を探す
        var bestDy = 0
        var bestErr = Float.greatestFiniteMagnitude
        for dy in 1...(mid - minOverlap) {
            let err = rowsDiff(lastFeatures, top + dy, f, top, count: mid - dy, step: 2, limit: bestErr)
            if err < bestErr {
                bestErr = err
                bestDy = dy
            }
        }
        guard bestDy > 0, bestErr < 2.5 else { return status(lost: true) }

        // 結果の末尾（= 前フレームの最下行）からフッター分を除き、新しい行 + フッターを追加
        let rowBytes = w * 4
        resultRows -= footer
        result.removeLast(footer * rowBytes)
        let from = bottom - bestDy
        result.append(contentsOf: px[(from * rowBytes)..<(h * rowBytes)])
        resultRows += h - from

        last = px
        lastFeatures = f
        frames += 1
        return status(lost: false)
    }

    func makeImage() -> CGImage? {
        guard resultRows > 0, width > 0 else { return nil }
        let data = Data(result) as CFData
        guard let provider = CGDataProvider(data: data) else { return nil }
        return CGImage(width: width, height: resultRows, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    private func status(lost: Bool) -> Status {
        Status(height: resultRows, frames: frames, lostTrack: lost, isFull: resultRows >= maxHeight)
    }

    // MARK: Helpers

    private static func rgba(_ image: CGImage) -> [UInt8]? {
        let w = image.width, h = image.height
        var buf = [UInt8](repeating: 0, count: w * h * 4)
        let ok = buf.withUnsafeMutableBytes { raw -> Bool in
            guard let ctx = CGContext(data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        return ok ? buf : nil
    }

    /// 各行を `bands` 個の帯に分け、帯ごとの平均輝度を特徴量にする
    private func features(_ px: [UInt8], w: Int, h: Int) -> [Float] {
        var out = [Float](repeating: 0, count: h * bands)
        px.withUnsafeBufferPointer { p in
            for y in 0..<h {
                let row = y * w * 4
                for b in 0..<bands {
                    let x0 = b * w / bands, x1 = max(x0 + 1, (b + 1) * w / bands)
                    var sum = 0
                    var x = x0
                    while x < x1 {
                        let i = row + x * 4
                        sum += Int(p[i]) * 3 + Int(p[i + 1]) * 6 + Int(p[i + 2])
                        x += 1
                    }
                    out[y * bands + b] = Float(sum) / Float((x1 - x0) * 10)
                }
            }
        }
        return out
    }

    private func rowDiff(_ a: [Float], _ ra: Int, _ b: [Float], _ rb: Int) -> Float {
        var d: Float = 0
        for k in 0..<bands { d += abs(a[ra * bands + k] - b[rb * bands + k]) }
        return d / Float(bands)
    }

    /// 行範囲の平均差分。limit を超えた時点で打ち切る
    private func rowsDiff(_ a: [Float], _ ra: Int, _ b: [Float], _ rb: Int, count: Int, step: Int,
                          limit: Float = .greatestFiniteMagnitude) -> Float {
        guard count > 0 else { return .greatestFiniteMagnitude }
        let samples = (count + step - 1) / step
        let budget = limit * Float(samples)
        var total: Float = 0
        var i = 0
        while i < count {
            total += rowDiff(a, ra + i, b, rb + i)
            if total > budget { return .greatestFiniteMagnitude }
            i += step
        }
        return total / Float(samples)
    }
}
