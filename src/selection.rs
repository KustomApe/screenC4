//! 全ディスプレイを覆うオーバーレイで範囲 / ウィンドウを選択させる

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use objc2::Message;
use objc2::rc::Retained;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSBezierPath, NSColor, NSCompositingOperation, NSCursor, NSEvent,
    NSEventModifierFlags, NSGraphicsContext, NSImage, NSRectFillUsingOperation, NSResponder,
    NSScreen, NSScreenSaverWindowLevel, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSWindingRule, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFRetained, CGFloat, CGPoint, CGRect};
use objc2_core_graphics::{CGContext, CGImage, CGInterpolationQuality};
use objc2_foundation::NSObjectProtocol;

use crate::capture::PickableWindow;
use crate::models::{crop, ns_image};
use crate::util::{
    RectExt, activate_app, black, display_id, draw_pill, mtm, rect, screen_under_mouse, screens,
    set_line_dash, white,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    Screenshot,
    Ocr,
    Recording,
    Scrolling,
}

pub enum SelectionResult {
    /// スクリーン内ローカル座標（左下原点, pt）
    Area {
        screen: Retained<NSScreen>,
        rect: CGRect,
    },
    Window(PickableWindow),
    Fullscreen {
        screen: Retained<NSScreen>,
    },
}

pub struct Overlay {
    mode: SelectionMode,
    pickable: Vec<PickableWindow>,
    hovered: RefCell<Option<PickableWindow>>,
    window_mode: Cell<bool>,
    windows: RefCell<Vec<Retained<OverlayWindow>>>,
    views: RefCell<Vec<Retained<SelectionView>>>,
    on_done: RefCell<Option<Box<dyn FnOnce(Option<SelectionResult>)>>>,
}

pub fn run(
    mode: SelectionMode,
    frozen: Rc<HashMap<u32, CFRetained<CGImage>>>,
    pickable: Vec<PickableWindow>,
    window_mode: bool,
    on_done: impl FnOnce(Option<SelectionResult>) + 'static,
) {
    let mtm = mtm();
    let overlay = Rc::new(Overlay {
        mode,
        window_mode: Cell::new(window_mode && !pickable.is_empty()),
        pickable,
        hovered: RefCell::new(None),
        windows: RefCell::new(vec![]),
        views: RefCell::new(vec![]),
        on_done: RefCell::new(Some(Box::new(on_done))),
    });

    for screen in screens(mtm) {
        let frame = screen.frame();
        let w = OverlayWindow::new(mtm, frame);
        w.setLevel(NSScreenSaverWindowLevel);
        w.setOpaque(false);
        w.setBackgroundColor(Some(&NSColor::clearColor()));
        w.setHasShadow(false);
        w.setAcceptsMouseMovedEvents(true);
        unsafe { w.setReleasedWhenClosed(false) };
        w.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        w.setFrame_display(frame, false);
        let v = SelectionView::new(
            mtm,
            &screen,
            frozen.get(&display_id(&screen)).cloned(),
            overlay.clone(),
        );
        w.setContentView(Some(&v));
        w.orderFrontRegardless();
        overlay.windows.borrow_mut().push(w);
        overlay.views.borrow_mut().push(v);
    }
    activate_app();
    let mouse = NSEvent::mouseLocation();
    let idx = screens(mtm)
        .iter()
        .position(|s| s.frame().contains_point(mouse))
        .unwrap_or(0);
    {
        let windows = overlay.windows.borrow();
        let views = overlay.views.borrow();
        if let (Some(w), Some(v)) = (windows.get(idx), views.get(idx)) {
            w.makeKeyWindow();
            w.makeFirstResponder(Some(v));
        }
    }
    overlay.update_hover(mouse);
    NSCursor::crosshairCursor().set();
}

impl Overlay {
    fn set_window_mode(&self, on: bool) {
        self.window_mode.set(on);
        self.update_hover(NSEvent::mouseLocation());
        for v in self.views.borrow().iter() {
            v.reset_selection();
        }
    }

    fn update_hover(&self, global: CGPoint) {
        let h = if self.window_mode.get() {
            self.pickable
                .iter()
                .find(|w| w.global_frame.contains_point(global))
                .cloned()
        } else {
            None
        };
        let changed = h.as_ref().map(|w| w.id()) != self.hovered.borrow().as_ref().map(|w| w.id());
        if changed {
            *self.hovered.borrow_mut() = h;
            for v in self.views.borrow().iter() {
                v.setNeedsDisplay(true);
            }
        }
    }

    fn finish(&self, result: Option<SelectionResult>) {
        let Some(cb) = self.on_done.borrow_mut().take() else {
            return;
        };
        let windows: Vec<_> = self.windows.borrow_mut().drain(..).collect();
        let views: Vec<_> = self.views.borrow_mut().drain(..).collect();
        for w in &windows {
            w.orderOut(None);
        }
        NSCursor::arrowCursor().set();
        // イベント処理中のビュー自身を解放しないよう、解放は次のランループで
        crate::util::on_main(move || drop((windows, views)));
        cb(result);
    }
}

// MARK: - Window

define_class!(
    #[unsafe(super(NSWindow, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4OverlayWindow"]
    pub struct OverlayWindow;

    unsafe impl NSObjectProtocol for OverlayWindow {}

    impl OverlayWindow {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            true
        }
    }
);

impl OverlayWindow {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe {
            msg_send![super(this), initWithContentRect: frame, styleMask: NSWindowStyleMask::Borderless, backing: NSBackingStoreType::Buffered, defer: false]
        }
    }
}

// MARK: - View

#[derive(Default)]
struct ViewState {
    mouse: Option<CGPoint>,
    drag_origin: Option<CGPoint>,
    selection: Option<CGRect>,
}

pub struct ViewIvars {
    overlay: Rc<Overlay>,
    screen: Retained<NSScreen>,
    frozen_cg: Option<CFRetained<CGImage>>,
    frozen_image: Option<Retained<NSImage>>,
    state: RefCell<ViewState>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4SelectionView"]
    #[ivars = ViewIvars]
    pub struct SelectionView;

    unsafe impl NSObjectProtocol for SelectionView {}

    impl SelectionView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, _e: &NSEvent) {
            NSCursor::crosshairCursor().set();
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            self.ivars().state.borrow_mut().mouse = Some(self.local(e));
            self.ivars().overlay.update_hover(NSEvent::mouseLocation());
            NSCursor::crosshairCursor().set();
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _e: &NSEvent) {
            self.ivars().state.borrow_mut().mouse = None;
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            if let Some(w) = self.window() {
                w.makeKeyWindow();
                w.makeFirstResponder(Some(self));
            }
            let p = self.local(e);
            let mut s = self.ivars().state.borrow_mut();
            s.drag_origin = Some(p);
            s.selection = None;
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            let bounds = self.bounds();
            let mut s = self.ivars().state.borrow_mut();
            let Some(o) = s.drag_origin else { return };
            let mut p = self.local(e);
            if e.modifierFlags().contains(NSEventModifierFlags::Shift) {
                // Shift: 正方形
                let side = (p.x - o.x).abs().max((p.y - o.y).abs());
                p = CGPoint::new(
                    o.x + if p.x >= o.x { side } else { -side },
                    o.y + if p.y >= o.y { side } else { -side },
                );
            }
            s.mouse = Some(p);
            s.selection = Some(crate::util::rect_from_points(o, p).intersection(bounds));
            drop(s);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _e: &NSEvent) {
            let iv = self.ivars();
            let selection = {
                let mut s = iv.state.borrow_mut();
                s.drag_origin = None;
                s.selection.take()
            };
            if let Some(r) = selection.filter(|r| r.width() >= 4.0 && r.height() >= 4.0) {
                iv.overlay.finish(Some(SelectionResult::Area { screen: iv.screen.clone(), rect: r.integral() }));
                return;
            }
            let hovered = iv.overlay.hovered.borrow().clone();
            if iv.overlay.window_mode.get() && hovered.is_some() {
                iv.overlay.finish(Some(SelectionResult::Window(hovered.unwrap())));
            } else if iv.overlay.mode == SelectionMode::Recording {
                iv.overlay.finish(Some(SelectionResult::Fullscreen { screen: iv.screen.clone() }));
            } else {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _e: &NSEvent) {
            self.ivars().overlay.finish(None);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let iv = self.ivars();
            let ov = &iv.overlay;
            match e.keyCode() {
                crate::hotkeys::vk::ESCAPE => ov.finish(None),
                crate::hotkeys::vk::SPACE => {
                    if ov.mode == SelectionMode::Screenshot && !ov.pickable.is_empty() {
                        ov.set_window_mode(!ov.window_mode.get());
                    }
                }
                crate::hotkeys::vk::RETURN | crate::hotkeys::vk::KEYPAD_ENTER => {
                    if matches!(ov.mode, SelectionMode::Screenshot | SelectionMode::Recording) {
                        ov.finish(Some(SelectionResult::Fullscreen { screen: iv.screen.clone() }));
                    }
                }
                _ => unsafe {
                    let _: () = msg_send![super(self), keyDown: e];
                },
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: CGRect) {
            self.draw(dirty);
        }
    }
);

impl SelectionView {
    fn new(
        mtm: MainThreadMarker,
        screen: &NSScreen,
        frozen: Option<CFRetained<CGImage>>,
        overlay: Rc<Overlay>,
    ) -> Retained<Self> {
        let frame = screen.frame();
        let size = frame.size;
        let mouse = NSEvent::mouseLocation();
        let state = ViewState {
            mouse: frame
                .contains_point(mouse)
                .then(|| CGPoint::new(mouse.x - frame.min_x(), mouse.y - frame.min_y())),
            ..Default::default()
        };
        let this = Self::alloc(mtm).set_ivars(ViewIvars {
            overlay,
            screen: screen.retain(),
            frozen_image: frozen.as_ref().map(|f| ns_image(f, size)),
            frozen_cg: frozen,
            state: RefCell::new(state),
        });
        let view: Retained<Self> = unsafe {
            msg_send![super(this), initWithFrame: CGRect::new(CGPoint::new(0.0, 0.0), size)]
        };
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                CGRect::ZERO,
                NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect
                    | NSTrackingAreaOptions::CursorUpdate,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);
        view
    }

    fn reset_selection(&self) {
        let mut s = self.ivars().state.borrow_mut();
        s.selection = None;
        s.drag_origin = None;
        drop(s);
        self.setNeedsDisplay(true);
    }

    fn local(&self, e: &NSEvent) -> CGPoint {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        let b = self.bounds();
        CGPoint::new(p.x.clamp(0.0, b.width()), p.y.clamp(0.0, b.height()))
    }

    fn draw(&self, dirty: CGRect) {
        let iv = self.ivars();
        let bounds = self.bounds();
        NSColor::clearColor().set();
        NSRectFillUsingOperation(dirty, NSCompositingOperation::Copy);
        if let Some(img) = &iv.frozen_image {
            img.drawInRect(bounds);
        }
        let dim = black(0.4);
        let ov = &iv.overlay;
        let state = iv.state.borrow();

        if ov.window_mode.get() {
            if let Some(h) = ov.hovered.borrow().as_ref() {
                let sf = iv.screen.frame();
                let r = h.global_frame.offset(-sf.min_x(), -sf.min_y());
                let path = NSBezierPath::bezierPathWithRect(bounds);
                path.appendBezierPathWithRect(r);
                path.setWindingRule(NSWindingRule::EvenOdd);
                dim.setFill();
                path.fill();
                NSColor::systemBlueColor()
                    .colorWithAlphaComponent(0.2)
                    .setFill();
                NSBezierPath::bezierPathWithRect(r).fill();
                NSColor::systemBlueColor().setStroke();
                let b = NSBezierPath::bezierPathWithRect(r.inset(1.5, 1.5));
                b.setLineWidth(3.0);
                b.stroke();
                if r.intersects(bounds) {
                    let cy = r.mid_y().clamp(30.0, (bounds.height() - 30.0).max(30.0));
                    draw_pill(&h.title(), CGPoint::new(r.mid_x(), cy), 12.0);
                }
            } else {
                dim.setFill();
                NSBezierPath::bezierPathWithRect(bounds).fill();
            }
            self.draw_hint("クリックでウィンドウを撮影　スペース: 範囲選択に切替　Esc: キャンセル");
            return;
        }

        if let Some(s) = state
            .selection
            .filter(|s| s.width() > 0.0 && s.height() > 0.0)
        {
            let path = NSBezierPath::bezierPathWithRect(bounds);
            path.appendBezierPathWithRect(s);
            path.setWindingRule(NSWindingRule::EvenOdd);
            dim.setFill();
            path.fill();
            let border = NSBezierPath::bezierPathWithRect(s.inset(-0.5, -0.5));
            border.setLineWidth(1.0);
            NSColor::whiteColor().setStroke();
            border.stroke();
            let label = format!("{} × {}", s.width() as i64, s.height() as i64);
            let below = CGPoint::new(s.mid_x(), s.min_y() - 18.0);
            draw_pill(
                &label,
                if below.y > 16.0 {
                    below
                } else {
                    CGPoint::new(s.mid_x(), s.max_y() + 18.0)
                },
                12.0,
            );
        } else {
            dim.setFill();
            NSBezierPath::bezierPathWithRect(bounds).fill();
            if let Some(m) = state.mouse {
                white(0.6).setStroke();
                let cross = NSBezierPath::bezierPath();
                cross.moveToPoint(CGPoint::new(0.0, m.y + 0.5));
                cross.lineToPoint(CGPoint::new(bounds.width(), m.y + 0.5));
                cross.moveToPoint(CGPoint::new(m.x + 0.5, 0.0));
                cross.lineToPoint(CGPoint::new(m.x + 0.5, bounds.height()));
                cross.setLineWidth(1.0);
                set_line_dash(&cross, &[4.0, 4.0]);
                cross.stroke();
            }
        }

        if let Some(m) = state.mouse {
            self.draw_loupe(m);
        }

        self.draw_hint(match ov.mode {
            SelectionMode::Screenshot if ov.pickable.is_empty() => {
                "ドラッグで範囲を選択　Return: 全画面　Esc: キャンセル"
            }
            SelectionMode::Screenshot => {
                "ドラッグで範囲を選択　スペース: ウィンドウ選択　Return: 全画面　Esc: キャンセル"
            }
            SelectionMode::Ocr => "テキストを認識する範囲をドラッグ　Esc: キャンセル",
            SelectionMode::Recording => {
                "収録する範囲をドラッグ（クリックで画面全体）　Esc: キャンセル"
            }
            SelectionMode::Scrolling => "スクロールキャプチャする範囲をドラッグ　Esc: キャンセル",
        });
    }

    fn draw_loupe(&self, p: CGPoint) {
        let iv = self.ivars();
        let Some(cg) = &iv.frozen_cg else { return };
        let Some(gctx) = NSGraphicsContext::currentContext() else {
            return;
        };
        let ctx = gctx.CGContext();
        let bounds = self.bounds();
        let s = CGImage::width(Some(cg)) as CGFloat / bounds.width();
        let n: CGFloat = 15.0;
        let src = rect(
            (p.x - n / 2.0) * s,
            (bounds.height() - p.y - n / 2.0) * s,
            n * s,
            n * s,
        )
        .integral();
        let Some(c) = crop(cg, src) else { return };
        let size: CGFloat = 120.0;
        let mut b = rect(p.x + 22.0, p.y - 22.0 - size, size, size);
        if b.max_x() > bounds.max_x() {
            b.origin.x = p.x - 22.0 - size;
        }
        if b.min_y() < bounds.min_y() {
            b.origin.y = p.y + 22.0;
        }

        CGContext::save_g_state(Some(&ctx));
        let clip = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(b, 10.0, 10.0);
        clip.addClip();
        CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::None);
        CGContext::draw_image(Some(&ctx), b, Some(&c));
        // 中心ピクセル
        let cell = size / n;
        NSColor::whiteColor().setStroke();
        let center = NSBezierPath::bezierPathWithRect(rect(
            b.mid_x() - cell / 2.0,
            b.mid_y() - cell / 2.0,
            cell,
            cell,
        ));
        center.setLineWidth(1.5);
        center.stroke();
        CGContext::restore_g_state(Some(&ctx));

        white(0.9).setStroke();
        clip.setLineWidth(2.0);
        clip.stroke();

        let gx = (p.x + iv.screen.frame().min_x()) as i64;
        let gy = (bounds.height() - p.y) as i64;
        draw_pill(
            &format!("{gx}, {gy}"),
            CGPoint::new(b.mid_x(), b.min_y() - 14.0),
            11.0,
        );
    }

    fn draw_hint(&self, text: &str) {
        let mtm = self.mtm();
        let under = screen_under_mouse(mtm);
        if display_id(&under) != display_id(&self.ivars().screen) && screens(mtm).len() > 1 {
            return;
        }
        let b = self.bounds();
        draw_pill(text, CGPoint::new(b.mid_x(), b.height() - 60.0), 13.0);
    }
}
