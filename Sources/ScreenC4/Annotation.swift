import AppKit

enum Tool: Int, CaseIterable {
    case select, arrow, line, rect, ellipse, pen, highlighter, text, pixelate, counter, crop

    var symbol: String {
        switch self {
        case .select: "cursorarrow"
        case .arrow: "arrow.up.right"
        case .line: "line.diagonal"
        case .rect: "rectangle"
        case .ellipse: "circle"
        case .pen: "scribble"
        case .highlighter: "highlighter"
        case .text: "textformat"
        case .pixelate: "checkerboard.rectangle"
        case .counter: "1.circle"
        case .crop: "crop"
        }
    }

    var title: String {
        switch self {
        case .select: "選択・移動 (V)"
        case .arrow: "矢印 (A)"
        case .line: "直線 (L)"
        case .rect: "四角形 (R)"
        case .ellipse: "楕円 (O)"
        case .pen: "ペン (P)"
        case .highlighter: "蛍光ペン (H)"
        case .text: "テキスト (T)"
        case .pixelate: "モザイク (B)"
        case .counter: "番号 (N)"
        case .crop: "切り抜き (C)"
        }
    }

    var shortcut: Character {
        switch self {
        case .select: "v"; case .arrow: "a"; case .line: "l"; case .rect: "r"; case .ellipse: "o"
        case .pen: "p"; case .highlighter: "h"; case .text: "t"; case .pixelate: "b"; case .counter: "n"; case .crop: "c"
        }
    }
}

struct Annotation {
    enum Kind { case arrow, line, rect, ellipse, pen, highlighter, text, pixelate, counter }

    var kind: Kind
    var points: [CGPoint]           // 2 点 (図形) / 軌跡 (ペン) / 1 点 (テキスト・番号)
    var color: NSColor
    var width: CGFloat
    var text: String = ""
    var number: Int = 0

    var rect: CGRect {
        guard let a = points.first, let b = points.last else { return .zero }
        return CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(a.x - b.x), height: abs(a.y - b.y))
    }

    var fontSize: CGFloat { 10 + width * 4 }
    var counterRadius: CGFloat { 10 + width * 1.6 }

    var textAttributes: [NSAttributedString.Key: Any] {
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.35)
        shadow.shadowBlurRadius = 2
        shadow.shadowOffset = NSSize(width: 0, height: -1)
        return [.font: NSFont.systemFont(ofSize: fontSize, weight: .bold), .foregroundColor: color, .shadow: shadow]
    }

    var bounds: CGRect {
        switch kind {
        case .text:
            let size = NSAttributedString(string: text, attributes: textAttributes).size()
            return CGRect(origin: points[0], size: size)
        case .counter:
            let r = counterRadius
            return CGRect(x: points[0].x - r, y: points[0].y - r, width: r * 2, height: r * 2)
        case .pen, .highlighter:
            let xs = points.map(\.x), ys = points.map(\.y)
            let pad = kind == .highlighter ? width * 3 : width
            return CGRect(x: xs.min()!, y: ys.min()!, width: xs.max()! - xs.min()!, height: ys.max()! - ys.min()!)
                .insetBy(dx: -pad, dy: -pad)
        default:
            return rect.insetBy(dx: -width, dy: -width)
        }
    }

    /// 描画する意味のある大きさか
    var isMeaningful: Bool {
        switch kind {
        case .text: return !text.trimmingCharacters(in: .whitespaces).isEmpty
        case .counter: return true
        case .pen, .highlighter: return points.count > 1
        case .arrow, .line:
            guard let a = points.first, let b = points.last else { return false }
            return hypot(a.x - b.x, a.y - b.y) > 4
        default: return rect.width > 3 && rect.height > 3
        }
    }

    func hitTest(_ p: CGPoint) -> Bool {
        switch kind {
        case .arrow, .line:
            return distance(p, toSegment: points[0], points[1]) < max(8, width * 2)
        case .pen, .highlighter:
            let tol = max(8, kind == .highlighter ? width * 3 : width * 2)
            return zip(points, points.dropFirst()).contains { distance(p, toSegment: $0, $1) < tol }
        default:
            return bounds.insetBy(dx: -4, dy: -4).contains(p)
        }
    }

    mutating func offset(dx: CGFloat, dy: CGFloat) {
        points = points.map { CGPoint(x: $0.x + dx, y: $0.y + dy) }
    }

    private func distance(_ p: CGPoint, toSegment a: CGPoint, _ b: CGPoint) -> CGFloat {
        let dx = b.x - a.x, dy = b.y - a.y
        let len2 = dx * dx + dy * dy
        guard len2 > 0 else { return hypot(p.x - a.x, p.y - a.y) }
        let t = max(0, min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2))
        return hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy))
    }
}

struct EditorState {
    var annotations: [Annotation] = []
    var crop: CGRect?
}

/// 注釈の描画（フリップした座標系＝左上原点で描く）
enum AnnotationRenderer {
    static func draw(_ a: Annotation, pixelated: NSImage?, imageRect: CGRect) {
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }

        if a.kind != .pixelate && a.kind != .highlighter && a.kind != .text {
            let shadow = NSShadow()
            shadow.shadowColor = NSColor.black.withAlphaComponent(0.3)
            shadow.shadowBlurRadius = 3
            shadow.shadowOffset = NSSize(width: 0, height: -1)
            shadow.set()
        }

        switch a.kind {
        case .arrow:
            drawArrow(from: a.points[0], to: a.points[1], color: a.color, width: a.width)
        case .line:
            let path = NSBezierPath()
            path.move(to: a.points[0]); path.line(to: a.points[1])
            path.lineWidth = a.width
            path.lineCapStyle = .round
            a.color.setStroke()
            path.stroke()
        case .rect:
            let path = NSBezierPath(roundedRect: a.rect, xRadius: a.width, yRadius: a.width)
            path.lineWidth = a.width
            a.color.setStroke()
            path.stroke()
        case .ellipse:
            let path = NSBezierPath(ovalIn: a.rect)
            path.lineWidth = a.width
            a.color.setStroke()
            path.stroke()
        case .pen, .highlighter:
            guard let first = a.points.first else { return }
            let path = NSBezierPath()
            path.move(to: first)
            for p in a.points.dropFirst() { path.line(to: p) }
            path.lineCapStyle = .round
            path.lineJoinStyle = .round
            if a.kind == .highlighter {
                path.lineWidth = a.width * 5
                NSGraphicsContext.current?.compositingOperation = .multiply
                a.color.withAlphaComponent(0.45).setStroke()
            } else {
                path.lineWidth = a.width
                a.color.setStroke()
            }
            path.stroke()
        case .text:
            NSAttributedString(string: a.text, attributes: a.textAttributes).draw(at: a.points[0])
        case .pixelate:
            NSBezierPath(rect: a.rect).addClip()
            pixelated?.draw(in: imageRect, from: .zero, operation: .copy, fraction: 1, respectFlipped: true, hints: nil)
        case .counter:
            let r = a.counterRadius
            let c = a.points[0]
            let circle = CGRect(x: c.x - r, y: c.y - r, width: r * 2, height: r * 2)
            a.color.setFill()
            NSBezierPath(ovalIn: circle).fill()
            NSShadow().set()
            let textColor: NSColor = a.color.isLight ? .black : .white
            let str = NSAttributedString(string: "\(a.number)", attributes: [
                .font: NSFont.systemFont(ofSize: r * 1.1, weight: .bold),
                .foregroundColor: textColor,
            ])
            let s = str.size()
            str.draw(at: CGPoint(x: c.x - s.width / 2, y: c.y - s.height / 2))
        }
    }

    static func drawArrow(from p0: CGPoint, to p1: CGPoint, color: NSColor, width: CGFloat) {
        let angle = atan2(p1.y - p0.y, p1.x - p0.x)
        let len = hypot(p1.x - p0.x, p1.y - p0.y)
        let headLen = min(max(14, width * 4.5), len * 0.6)
        let headAngle = CGFloat.pi / 7
        let shaftEnd = CGPoint(x: p1.x - cos(angle) * headLen * 0.8, y: p1.y - sin(angle) * headLen * 0.8)

        color.setStroke()
        color.setFill()
        let shaft = NSBezierPath()
        shaft.move(to: p0)
        shaft.line(to: shaftEnd)
        shaft.lineWidth = width
        shaft.lineCapStyle = .round
        shaft.stroke()

        let head = NSBezierPath()
        head.move(to: p1)
        head.line(to: CGPoint(x: p1.x - cos(angle - headAngle) * headLen, y: p1.y - sin(angle - headAngle) * headLen))
        head.line(to: CGPoint(x: p1.x - cos(angle + headAngle) * headLen, y: p1.y - sin(angle + headAngle) * headLen))
        head.close()
        head.lineJoinStyle = .round
        head.lineWidth = max(1, width * 0.5)
        head.fill()
        head.stroke()
    }
}

extension NSColor {
    var isLight: Bool {
        guard let c = usingColorSpace(.sRGB) else { return false }
        return (0.299 * c.redComponent + 0.587 * c.greenComponent + 0.114 * c.blueComponent) > 0.7
    }
}
