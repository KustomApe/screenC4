import AVFoundation
import ImageIO
import UniformTypeIdentifiers

/// 収録した動画をアニメーション GIF に変換する
enum GIFExporter {
    static func export(video: URL, fps requestedFPS: Int, maxWidth: Int) async throws -> URL {
        let asset = AVURLAsset(url: video)
        let duration = try await asset.load(.duration).seconds
        guard duration > 0 else { throw error("動画の長さを取得できませんでした") }

        // フレーム数が多すぎるときは fps を下げる
        var fps = Double(max(1, requestedFPS))
        let maxFrames = 1200.0
        if duration * fps > maxFrames { fps = maxFrames / duration }
        let count = max(1, Int(duration * fps))
        let times = (0..<count).map { CMTime(seconds: Double($0) / fps, preferredTimescale: 600) }

        let gen = AVAssetImageGenerator(asset: asset)
        gen.appliesPreferredTrackTransform = true
        let tol = CMTime(seconds: 0.5 / fps, preferredTimescale: 600)
        gen.requestedTimeToleranceBefore = tol
        gen.requestedTimeToleranceAfter = tol
        if maxWidth > 0 { gen.maximumSize = CGSize(width: maxWidth, height: maxWidth * 4) }

        let out = uniqueURL(video.deletingPathExtension().appendingPathExtension("gif"))
        guard let dest = CGImageDestinationCreateWithURL(out as CFURL, UTType.gif.identifier as CFString, count, nil) else {
            throw error("GIF ファイルを作成できませんでした")
        }
        CGImageDestinationSetProperties(dest, [
            kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFLoopCount: 0],
        ] as CFDictionary)
        let delay = 1 / fps
        let frameProps = [
            kCGImagePropertyGIFDictionary: [
                kCGImagePropertyGIFDelayTime: delay,
                kCGImagePropertyGIFUnclampedDelayTime: delay,
            ],
        ] as CFDictionary

        var previous: CGImage?
        var added = 0
        for await result in gen.images(for: times) {
            // 取得に失敗したコマは直前のコマで埋めて枚数を合わせる
            if let img = (try? result.image) ?? previous {
                CGImageDestinationAddImage(dest, img, frameProps)
                previous = img
                added += 1
            }
        }
        while added < count, let p = previous {
            CGImageDestinationAddImage(dest, p, frameProps)
            added += 1
        }
        guard added == count, CGImageDestinationFinalize(dest) else {
            try? FileManager.default.removeItem(at: out)
            throw error("GIF の書き出しに失敗しました")
        }
        return out
    }

    private static func uniqueURL(_ url: URL) -> URL {
        var u = url
        var i = 2
        let base = url.deletingPathExtension().lastPathComponent
        while FileManager.default.fileExists(atPath: u.path) {
            u = url.deletingLastPathComponent().appendingPathComponent("\(base) (\(i)).gif")
            i += 1
        }
        return u
    }

    private static func error(_ msg: String) -> NSError {
        NSError(domain: "ScreenC4", code: 2, userInfo: [NSLocalizedDescriptionKey: msg])
    }
}
