#if DEBUG
import AppKit

/// 開発用: `ScreenC4 --snapshot <image> <out-dir>` でエディタ / クイックアクセスを描画して PNG 出力する
@MainActor
enum DebugSnapshot {
    static func runIfRequested() -> Bool {
        let args = CommandLine.arguments
        guard let i = args.firstIndex(of: "--snapshot"), args.count > i + 2 else { return false }
        let input = URL(fileURLWithPath: args[i + 1]), out = URL(fileURLWithPath: args[i + 2])
        guard let shot = ImageExporter.loadImage(at: input) else { exit(1) }
        EditorWindowController.open(shot)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            MainActor.assumeIsolated {
                guard let win = NSApp.windows.first(where: { $0.windowController is EditorWindowController }),
                      let ctl = win.windowController as? EditorWindowController else { exit(2) }
                let c = ctl.canvas
                let w = c.bounds.width, h = c.bounds.height
                c.debugAdd(Annotation(kind: .arrow, points: [CGPoint(x: w * 0.1, y: h * 0.1), CGPoint(x: w * 0.4, y: h * 0.4)], color: .systemRed, width: 4))
                c.debugAdd(Annotation(kind: .rect, points: [CGPoint(x: w * 0.5, y: h * 0.1), CGPoint(x: w * 0.9, y: h * 0.35)], color: .systemBlue, width: 4))
                c.debugAdd(Annotation(kind: .pixelate, points: [CGPoint(x: w * 0.3, y: h * 0.55), CGPoint(x: w * 0.7, y: h * 0.75)], color: .black, width: 4))
                c.debugAdd(Annotation(kind: .text, points: [CGPoint(x: w * 0.1, y: h * 0.8)], color: .systemGreen, width: 4, text: "テキスト注釈"))
                c.debugAdd(Annotation(kind: .counter, points: [CGPoint(x: w * 0.85, y: h * 0.8)], color: .systemOrange, width: 4, number: 1))
                c.debugAdd(Annotation(kind: .highlighter, points: [CGPoint(x: w * 0.1, y: h * 0.5), CGPoint(x: w * 0.3, y: h * 0.5)], color: .systemYellow, width: 4))
                win.displayIfNeeded()
                if let view = win.contentView?.superview, let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
                    view.cacheDisplay(in: view.bounds, to: rep)
                    try? rep.representation(using: .png, properties: [:])?.write(to: out.appendingPathComponent("editor.png"))
                }
                if let img = c.renderedImage() {
                    try? ImageExporter.save(img, scale: c.scale, to: out.appendingPathComponent("export.png"))
                }
                QuickAccessManager.shared.show(.image(shot))
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
                    MainActor.assumeIsolated {
                        if let qa = NSApp.windows.first(where: { $0 is QuickAccessPanel }), let v = qa.contentView,
                           let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
                            v.subviews.first?.isHidden = false // ホバー時の表示
                            v.cacheDisplay(in: v.bounds, to: rep)
                            try? rep.representation(using: .png, properties: [:])?.write(to: out.appendingPathComponent("quickaccess.png"))
                        }
                        exit(0)
                    }
                }
            }
        }
        return true
    }
}

extension CanvasView {
    func debugAdd(_ a: Annotation) {
        var s = state
        s.annotations.append(a)
        setDebugState(s)
    }
}
#endif

#if DEBUG
/// 開発用: `ScreenC4 --test-stitch <out-dir>` / `ScreenC4 --test-gif <video> <out-dir>`
@MainActor
enum DebugTests {
    static func runIfRequested() -> Bool {
        let args = CommandLine.arguments
        if let i = args.firstIndex(of: "--snapshot-settings"), args.count > i + 1 {
            SettingsWindowController.show()
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
                MainActor.assumeIsolated {
                    if let w = NSApp.windows.first(where: { $0.title == "ScreenC4 設定" }), let v = w.contentView?.superview,
                       let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
                        v.cacheDisplay(in: v.bounds, to: rep)
                        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: args[i + 1]).appendingPathComponent("settings.png"))
                    }
                    exit(0)
                }
            }
            return true
        }
        if let i = args.firstIndex(of: "--test-stitch"), args.count > i + 1 {
            Task { await testStitch(out: URL(fileURLWithPath: args[i + 1])); exit(0) }
            return true
        }
        if let i = args.firstIndex(of: "--test-gif"), args.count > i + 2 {
            Task {
                do {
                    let gif = try await GIFExporter.export(video: URL(fileURLWithPath: args[i + 1]), fps: 15, maxWidth: 480)
                    let dest = URL(fileURLWithPath: args[i + 2]).appendingPathComponent(gif.lastPathComponent)
                    try? FileManager.default.removeItem(at: dest)
                    try FileManager.default.moveItem(at: gif, to: dest)
                    print("GIF OK:", dest.path)
                    exit(0)
                } catch { print("GIF FAIL:", error); exit(1) }
            }
            return true
        }
        return false
    }

    /// 縦長のページ画像を作り、固定ヘッダー/フッター付きでスクロールした連続フレームを模擬する
    static func testStitch(out: URL) async {
        let w = 600, pageH = 3000, viewH = 500, header = 50, footer = 40
        let cs = CGColorSpace(name: CGColorSpace.sRGB)!
        func ctx(_ h: Int) -> CGContext {
            CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs,
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        }
        // ページ本体
        let page = ctx(pageH)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: page, flipped: false)
        NSColor.white.setFill(); NSRect(x: 0, y: 0, width: w, height: pageH).fill()
        var rng = SystemRandomNumberGenerator()
        for line in 0..<(pageH / 28) {
            let y = CGFloat(pageH - 30 - line * 28)
            NSString(string: "Line \(line): " + String(repeating: "あいうえおABC ", count: Int.random(in: 1...4, using: &rng)))
                .draw(at: CGPoint(x: 20, y: y), withAttributes: [.font: NSFont.systemFont(ofSize: 15)])
            if line % 7 == 0 {
                NSColor(hue: CGFloat(line % 13) / 13, saturation: 0.6, brightness: 0.9, alpha: 1).setFill()
                NSRect(x: 420, y: y - 4, width: 150, height: 22).fill()
            }
        }
        NSGraphicsContext.restoreGraphicsState()
        let pageImg = page.makeImage()!

        // 各スクロール位置のフレーム（上端 header 行 / 下端 footer 行は固定）
        let offsets = [0, 23, 80, 80, 170, 260, 333, 500, 690, 900, 1150, 1400, 1700, 2000, 2300, 2500]
        let stitcher = ScrollStitcher()
        for off in offsets {
            let f = ctx(viewH)
            // CGContext は左下原点: ページの上から off 行目がフレーム上端になるよう配置
            f.draw(pageImg, in: CGRect(x: 0, y: viewH - pageH + off, width: w, height: pageH))
            f.setFillColor(NSColor.systemIndigo.cgColor); f.fill(CGRect(x: 0, y: viewH - header, width: w, height: header))
            f.setFillColor(NSColor.darkGray.cgColor); f.fill(CGRect(x: 0, y: 0, width: w, height: footer))
            let s = await stitcher.add(f.makeImage()!)
            print("offset \(off): height=\(s.height) frames=\(s.frames) lost=\(s.lostTrack)")
        }
        guard let result = await stitcher.makeImage() else { print("STITCH FAIL"); return }
        let expected = offsets.last! + viewH
        print("result height \(result.height) / expected \(expected) →", result.height == expected ? "OK" : "MISMATCH")
        try? ImageExporter.save(result, scale: 1, to: out.appendingPathComponent("stitched.png"))
    }
}
#endif
