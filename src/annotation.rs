//! 注釈のモデルと描画（フリップした座標系＝左上原点で描く）

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSColorSpace, NSCompositingOperation,
    NSFont, NSFontAttributeName, NSFontWeightBold, NSForegroundColorAttributeName,
    NSGraphicsContext, NSImage, NSLineCapStyle, NSLineJoinStyle, NSShadow, NSShadowAttributeName,
};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSAttributedString, NSAttributedStringKey, NSDictionary};

use crate::util::{RectExt, black, ns, rect, rect_from_points};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Pen,
    Highlighter,
    Text,
    Pixelate,
    Counter,
    Crop,
}

impl Tool {
    pub const ALL: [Tool; 11] = [
        Self::Select,
        Self::Arrow,
        Self::Line,
        Self::Rect,
        Self::Ellipse,
        Self::Pen,
        Self::Highlighter,
        Self::Text,
        Self::Pixelate,
        Self::Counter,
        Self::Crop,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Select => "cursorarrow",
            Self::Arrow => "arrow.up.right",
            Self::Line => "line.diagonal",
            Self::Rect => "rectangle",
            Self::Ellipse => "circle",
            Self::Pen => "scribble",
            Self::Highlighter => "highlighter",
            Self::Text => "textformat",
            Self::Pixelate => "checkerboard.rectangle",
            Self::Counter => "1.circle",
            Self::Crop => "crop",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Select => "選択・移動 (V)",
            Self::Arrow => "矢印 (A)",
            Self::Line => "直線 (L)",
            Self::Rect => "四角形 (R)",
            Self::Ellipse => "楕円 (O)",
            Self::Pen => "ペン (P)",
            Self::Highlighter => "蛍光ペン (H)",
            Self::Text => "テキスト (T)",
            Self::Pixelate => "モザイク (B)",
            Self::Counter => "番号 (N)",
            Self::Crop => "切り抜き (C)",
        }
    }

    pub fn shortcut(self) -> char {
        match self {
            Self::Select => 'v',
            Self::Arrow => 'a',
            Self::Line => 'l',
            Self::Rect => 'r',
            Self::Ellipse => 'o',
            Self::Pen => 'p',
            Self::Highlighter => 'h',
            Self::Text => 't',
            Self::Pixelate => 'b',
            Self::Counter => 'n',
            Self::Crop => 'c',
        }
    }
}

/// sRGB の色
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba(pub CGFloat, pub CGFloat, pub CGFloat, pub CGFloat);

impl Rgba {
    pub fn from_ns(c: &NSColor) -> Self {
        let c = c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace());
        match c {
            Some(c) => Self(
                c.redComponent(),
                c.greenComponent(),
                c.blueComponent(),
                c.alphaComponent(),
            ),
            None => Self(0.0, 0.0, 0.0, 1.0),
        }
    }

    pub fn ns(self) -> Retained<NSColor> {
        NSColor::colorWithSRGBRed_green_blue_alpha(self.0, self.1, self.2, self.3)
    }

    pub fn is_light(self) -> bool {
        0.299 * self.0 + 0.587 * self.1 + 0.114 * self.2 > 0.7
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Arrow,
    Line,
    Rect,
    Ellipse,
    Pen,
    Highlighter,
    Text,
    Pixelate,
    Counter,
}

#[derive(Debug, Clone)]
pub struct Annotation {
    pub kind: Kind,
    /// 2 点 (図形) / 軌跡 (ペン) / 1 点 (テキスト・番号)
    pub points: Vec<CGPoint>,
    pub color: Rgba,
    pub width: CGFloat,
    pub text: String,
    pub number: usize,
}

impl Annotation {
    pub fn new(kind: Kind, points: Vec<CGPoint>, color: Rgba, width: CGFloat) -> Self {
        Self {
            kind,
            points,
            color,
            width,
            text: String::new(),
            number: 0,
        }
    }

    pub fn rect(&self) -> CGRect {
        match (self.points.first(), self.points.last()) {
            (Some(a), Some(b)) => rect_from_points(*a, *b),
            _ => CGRect::ZERO,
        }
    }

    pub fn font_size(&self) -> CGFloat {
        10.0 + self.width * 4.0
    }

    pub fn counter_radius(&self) -> CGFloat {
        10.0 + self.width * 1.6
    }

    pub fn text_attributes(&self) -> Retained<NSDictionary<NSAttributedStringKey, AnyObject>> {
        let shadow = NSShadow::new();
        shadow.setShadowColor(Some(&black(0.35)));
        shadow.setShadowBlurRadius(2.0);
        shadow.setShadowOffset(CGSize::new(0.0, -1.0));
        let font = NSFont::boldSystemFontOfSize(self.font_size());
        let color = self.color.ns();
        let keys: [&NSAttributedStringKey; 3] = unsafe {
            [
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSShadowAttributeName,
            ]
        };
        let vals: [&AnyObject; 3] = [font.as_ref(), color.as_ref(), shadow.as_ref()];
        NSDictionary::from_slices(&keys, &vals)
    }

    fn text_string(&self) -> Retained<NSAttributedString> {
        unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &ns(&self.text),
                Some(&self.text_attributes()),
            )
        }
    }

    pub fn bounds(&self) -> CGRect {
        match self.kind {
            Kind::Text => {
                let size = self.text_string().size();
                CGRect::new(self.points[0], size)
            }
            Kind::Counter => {
                let r = self.counter_radius();
                rect(self.points[0].x - r, self.points[0].y - r, r * 2.0, r * 2.0)
            }
            Kind::Pen | Kind::Highlighter => {
                let xs = self.points.iter().map(|p| p.x);
                let ys = self.points.iter().map(|p| p.y);
                let (x0, x1) = (
                    xs.clone().fold(f64::MAX, f64::min),
                    xs.fold(f64::MIN, f64::max),
                );
                let (y0, y1) = (
                    ys.clone().fold(f64::MAX, f64::min),
                    ys.fold(f64::MIN, f64::max),
                );
                let pad = if self.kind == Kind::Highlighter {
                    self.width * 3.0
                } else {
                    self.width
                };
                rect(x0, y0, x1 - x0, y1 - y0).inset(-pad, -pad)
            }
            _ => self.rect().inset(-self.width, -self.width),
        }
    }

    /// 描画する意味のある大きさか
    pub fn is_meaningful(&self) -> bool {
        match self.kind {
            Kind::Text => !self.text.trim().is_empty(),
            Kind::Counter => true,
            Kind::Pen | Kind::Highlighter => self.points.len() > 1,
            Kind::Arrow | Kind::Line => match (self.points.first(), self.points.last()) {
                (Some(a), Some(b)) => (a.x - b.x).hypot(a.y - b.y) > 4.0,
                _ => false,
            },
            _ => {
                let r = self.rect();
                r.width() > 3.0 && r.height() > 3.0
            }
        }
    }

    pub fn hit_test(&self, p: CGPoint) -> bool {
        match self.kind {
            Kind::Arrow | Kind::Line => {
                distance(p, self.points[0], self.points[1]) < (self.width * 2.0).max(8.0)
            }
            Kind::Pen | Kind::Highlighter => {
                let tol = if self.kind == Kind::Highlighter {
                    self.width * 3.0
                } else {
                    self.width * 2.0
                }
                .max(8.0);
                self.points
                    .windows(2)
                    .any(|w| distance(p, w[0], w[1]) < tol)
            }
            _ => self.bounds().inset(-4.0, -4.0).contains_point(p),
        }
    }

    pub fn offset(&mut self, dx: CGFloat, dy: CGFloat) {
        for p in &mut self.points {
            p.x += dx;
            p.y += dy;
        }
    }
}

fn distance(p: CGPoint, a: CGPoint, b: CGPoint) -> CGFloat {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.0 {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    (p.x - (a.x + t * dx)).hypot(p.y - (a.y + t * dy))
}

#[derive(Debug, Clone, Default)]
pub struct EditorState {
    pub annotations: Vec<Annotation>,
    pub crop: Option<CGRect>,
}

// MARK: - Rendering

pub fn draw(a: &Annotation, pixelated: Option<&NSImage>, image_rect: CGRect) {
    NSGraphicsContext::saveGraphicsState_class();

    if !matches!(a.kind, Kind::Pixelate | Kind::Highlighter | Kind::Text) {
        let shadow = NSShadow::new();
        shadow.setShadowColor(Some(&black(0.3)));
        shadow.setShadowBlurRadius(3.0);
        shadow.setShadowOffset(CGSize::new(0.0, -1.0));
        shadow.set();
    }
    let color = a.color.ns();

    match a.kind {
        Kind::Arrow => draw_arrow(a.points[0], a.points[1], &color, a.width),
        Kind::Line => {
            let path = NSBezierPath::bezierPath();
            path.moveToPoint(a.points[0]);
            path.lineToPoint(a.points[1]);
            path.setLineWidth(a.width);
            path.setLineCapStyle(NSLineCapStyle::Round);
            color.setStroke();
            path.stroke();
        }
        Kind::Rect => {
            let path =
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(a.rect(), a.width, a.width);
            path.setLineWidth(a.width);
            color.setStroke();
            path.stroke();
        }
        Kind::Ellipse => {
            let path = NSBezierPath::bezierPathWithOvalInRect(a.rect());
            path.setLineWidth(a.width);
            color.setStroke();
            path.stroke();
        }
        Kind::Pen | Kind::Highlighter => {
            if let Some(first) = a.points.first() {
                let path = NSBezierPath::bezierPath();
                path.moveToPoint(*first);
                for p in &a.points[1..] {
                    path.lineToPoint(*p);
                }
                path.setLineCapStyle(NSLineCapStyle::Round);
                path.setLineJoinStyle(NSLineJoinStyle::Round);
                if a.kind == Kind::Highlighter {
                    path.setLineWidth(a.width * 5.0);
                    if let Some(ctx) = NSGraphicsContext::currentContext() {
                        ctx.setCompositingOperation(NSCompositingOperation::Multiply);
                    }
                    color.colorWithAlphaComponent(0.45).setStroke();
                } else {
                    path.setLineWidth(a.width);
                    color.setStroke();
                }
                path.stroke();
            }
        }
        Kind::Text => {
            a.text_string().drawAtPoint(a.points[0]);
        }
        Kind::Pixelate => {
            NSBezierPath::bezierPathWithRect(a.rect()).addClip();
            if let Some(img) = pixelated {
                unsafe {
                    img.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                        image_rect,
                        CGRect::ZERO,
                        NSCompositingOperation::Copy,
                        1.0,
                        true,
                        None,
                    )
                };
            }
        }
        Kind::Counter => {
            let r = a.counter_radius();
            let c = a.points[0];
            color.setFill();
            NSBezierPath::bezierPathWithOvalInRect(rect(c.x - r, c.y - r, r * 2.0, r * 2.0)).fill();
            NSShadow::new().set();
            let text_color = if a.color.is_light() {
                NSColor::blackColor()
            } else {
                NSColor::whiteColor()
            };
            let font = NSFont::systemFontOfSize_weight(r * 1.1, unsafe { NSFontWeightBold });
            let s = crate::util::attributed(&a.number.to_string(), &font, &text_color);
            let size = s.size();
            s.drawAtPoint(CGPoint::new(
                c.x - size.width / 2.0,
                c.y - size.height / 2.0,
            ));
        }
    }

    NSGraphicsContext::restoreGraphicsState_class();
}

pub fn draw_arrow(p0: CGPoint, p1: CGPoint, color: &NSColor, width: CGFloat) {
    let angle = (p1.y - p0.y).atan2(p1.x - p0.x);
    let len = (p1.x - p0.x).hypot(p1.y - p0.y);
    let head_len = (width * 4.5).max(14.0).min(len * 0.6);
    let head_angle = std::f64::consts::PI / 7.0;
    let shaft_end = CGPoint::new(
        p1.x - angle.cos() * head_len * 0.8,
        p1.y - angle.sin() * head_len * 0.8,
    );

    color.setStroke();
    color.setFill();
    let shaft = NSBezierPath::bezierPath();
    shaft.moveToPoint(p0);
    shaft.lineToPoint(shaft_end);
    shaft.setLineWidth(width);
    shaft.setLineCapStyle(NSLineCapStyle::Round);
    shaft.stroke();

    let head = NSBezierPath::bezierPath();
    head.moveToPoint(p1);
    head.lineToPoint(CGPoint::new(
        p1.x - (angle - head_angle).cos() * head_len,
        p1.y - (angle - head_angle).sin() * head_len,
    ));
    head.lineToPoint(CGPoint::new(
        p1.x - (angle + head_angle).cos() * head_len,
        p1.y - (angle + head_angle).sin() * head_len,
    ));
    head.closePath();
    head.setLineJoinStyle(NSLineJoinStyle::Round);
    head.setLineWidth((width * 0.5).max(1.0));
    head.fill();
    head.stroke();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f64, y: f64) -> CGPoint {
        CGPoint::new(x, y)
    }

    #[test]
    fn line_hit_test_uses_segment_distance() {
        let a = Annotation::new(
            Kind::Line,
            vec![pt(0.0, 0.0), pt(100.0, 0.0)],
            Rgba(1.0, 0.0, 0.0, 1.0),
            4.0,
        );
        assert!(a.hit_test(pt(50.0, 5.0)));
        assert!(!a.hit_test(pt(50.0, 20.0)));
        assert!(!a.hit_test(pt(130.0, 0.0)));
    }

    #[test]
    fn tiny_shapes_are_not_meaningful() {
        let red = Rgba(1.0, 0.0, 0.0, 1.0);
        assert!(
            !Annotation::new(Kind::Rect, vec![pt(0.0, 0.0), pt(2.0, 2.0)], red, 4.0)
                .is_meaningful()
        );
        assert!(
            Annotation::new(Kind::Rect, vec![pt(0.0, 0.0), pt(20.0, 20.0)], red, 4.0)
                .is_meaningful()
        );
        assert!(!Annotation::new(Kind::Pen, vec![pt(0.0, 0.0)], red, 4.0).is_meaningful());
    }

    #[test]
    fn light_colors_get_dark_counter_text() {
        assert!(Rgba(1.0, 1.0, 0.0, 1.0).is_light());
        assert!(!Rgba(0.0, 0.0, 1.0, 1.0).is_light());
    }
}
