import AppKit
import UniformTypeIdentifiers
import ImageIO

/// キャプチャ結果（ピクセル画像 + 1pt あたりのピクセル数）
final class Screenshot {
    let image: CGImage
    let scale: CGFloat
    var savedURL: URL?

    init(image: CGImage, scale: CGFloat) {
        self.image = image
        self.scale = max(scale, 1)
    }

    var pointSize: NSSize {
        NSSize(width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale)
    }

    var nsImage: NSImage { NSImage(cgImage: image, size: pointSize) }
}

enum CaptureItem {
    case image(Screenshot)
    case video(URL)
}

extension NSScreen {
    static var underMouse: NSScreen {
        let p = NSEvent.mouseLocation
        return screens.first { NSMouseInRect(p, $0.frame, false) } ?? main ?? screens[0]
    }

    var displayID: CGDirectDisplayID {
        (deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? CGMainDisplayID()
    }
}

enum ImageExporter {
    private static let dateFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd 'at' HH.mm.ss"
        return f
    }()

    static func uniqueURL(prefix: String, ext: String, in dir: URL) -> URL {
        let base = "\(prefix) \(dateFormatter.string(from: Date()))"
        var url = dir.appendingPathComponent("\(base).\(ext)")
        var i = 2
        while FileManager.default.fileExists(atPath: url.path) {
            url = dir.appendingPathComponent("\(base) (\(i)).\(ext)")
            i += 1
        }
        return url
    }

    static var fileExtension: String { Settings.imageFormat == "jpg" ? "jpg" : "png" }

    static func data(for image: CGImage, scale: CGFloat, type: UTType? = nil) -> Data? {
        let t = type ?? (Settings.imageFormat == "jpg" ? UTType.jpeg : UTType.png)
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, t.identifier as CFString, 1, nil) else { return nil }
        var props: [CFString: Any] = [
            kCGImagePropertyDPIWidth: 72 * scale,
            kCGImagePropertyDPIHeight: 72 * scale,
        ]
        if t == .jpeg { props[kCGImageDestinationLossyCompressionQuality] = 0.9 }
        CGImageDestinationAddImage(dest, image, props as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { return nil }
        return data as Data
    }

    @discardableResult
    static func save(_ image: CGImage, scale: CGFloat, to url: URL? = nil) throws -> URL {
        let dir = Settings.saveDirectory
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let dest = url ?? uniqueURL(prefix: "ScreenC4", ext: fileExtension, in: dir)
        let type = UTType(filenameExtension: dest.pathExtension) ?? .png
        guard let data = data(for: image, scale: scale, type: type) else {
            throw NSError(domain: "ScreenC4", code: 1, userInfo: [NSLocalizedDescriptionKey: "画像のエンコードに失敗しました"])
        }
        try data.write(to: dest)
        return dest
    }

    static func save(_ shot: Screenshot) throws -> URL {
        let url = try save(shot.image, scale: shot.scale)
        shot.savedURL = url
        return url
    }

    static func copy(_ image: CGImage, scale: CGFloat) {
        let pb = NSPasteboard.general
        pb.clearContents()
        let ns = NSImage(cgImage: image, size: NSSize(width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale))
        if let png = data(for: image, scale: scale, type: .png) {
            pb.declareTypes([.png, .tiff], owner: nil)
            pb.setData(png, forType: .png)
            if let tiff = ns.tiffRepresentation { pb.setData(tiff, forType: .tiff) }
        } else {
            pb.writeObjects([ns])
        }
    }

    /// ドラッグ＆ドロップ用の一時ファイル（保存済みならそのファイル）
    static func fileForDrag(_ shot: Screenshot) -> URL? {
        if let u = shot.savedURL, FileManager.default.fileExists(atPath: u.path) { return u }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ScreenC4", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = uniqueURL(prefix: "ScreenC4", ext: "png", in: dir)
        guard let data = data(for: shot.image, scale: shot.scale, type: .png), (try? data.write(to: url)) != nil else { return nil }
        return url
    }

    static func newRecordingURL() -> URL {
        let dir = Settings.saveDirectory
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return uniqueURL(prefix: "ScreenC4 Recording", ext: "mov", in: dir)
    }

    static func loadImage(at url: URL) -> Screenshot? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
              let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else { return nil }
        var scale: CGFloat = 1
        if let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any],
           let dpi = props[kCGImagePropertyDPIWidth] as? Double, dpi > 72 {
            scale = (dpi / 72).rounded()
        }
        return Screenshot(image: img, scale: scale)
    }
}

enum Sound {
    private static let shutter: NSSound? = {
        let path = "/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/Screen Capture.aif"
        return NSSound(contentsOfFile: path, byReference: true) ?? NSSound(named: "Tink")
    }()

    static func playShutter() {
        guard Settings.playSound else { return }
        shutter?.stop()
        shutter?.play()
    }
}
