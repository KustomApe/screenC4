//! 注釈エディタ

use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSAutoresizingMaskOptions, NSBezelStyle,
    NSBezierPath, NSBox, NSBoxType, NSButton, NSCellImagePosition, NSClipView, NSColor,
    NSColorWell, NSColorWellStyle, NSControlTextEditingDelegate, NSCursor, NSEvent,
    NSEventModifierFlags, NSFocusRingType, NSFont, NSFontWeightBold, NSGraphicsContext, NSImage,
    NSModalResponseOK, NSResponder, NSSavePanel, NSScrollView, NSSegmentStyle,
    NSSegmentSwitchTracking, NSSegmentedControl, NSStackView, NSTextField, NSTextFieldDelegate,
    NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectView, NSWindow,
    NSWindowDelegate, NSWindowStyleMask,
};
use objc2_core_foundation::{CFRetained, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreateImage, CGContext, CGImage};
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSString};

use crate::annotation::{self, Annotation, EditorState, Kind, Rgba, Tool};
use crate::models::{self, Screenshot, bitmap_context, ns_image};
use crate::util::{
    RectExt, activate_app, mtm, ns, on_main, rect, rect_from_points, screen_under_mouse,
    set_action, set_line_dash, symbol, white,
};
use crate::{capture::CaptureError, coordinator, pin, settings, toast};

const TOOLBAR_H: CGFloat = 52.0;
const WIDTHS: [CGFloat; 3] = [2.0, 4.0, 7.0];

fn palette() -> Vec<Rgba> {
    [
        NSColor::systemRedColor(),
        NSColor::systemOrangeColor(),
        NSColor::systemYellowColor(),
        NSColor::systemGreenColor(),
        NSColor::systemBlueColor(),
        NSColor::systemPurpleColor(),
        NSColor::blackColor(),
        NSColor::whiteColor(),
    ]
    .iter()
    .map(|c| Rgba::from_ns(c))
    .collect()
}

struct Editor {
    window: Retained<NSWindow>,
    #[allow(dead_code)]
    delegate: Retained<EditorWindowDelegate>,
    canvas: Retained<CanvasView>,
}

thread_local! {
    static EDITORS: RefCell<Vec<Rc<Editor>>> = const { RefCell::new(Vec::new()) };
}

pub fn open_path(path: &Path) {
    match models::load_image(path) {
        Some(shot) => open(shot),
        None => toast::show_with("画像を開けませんでした", "exclamationmark.triangle.fill"),
    }
}

pub fn open(shot: Rc<Screenshot>) {
    let mtm = mtm();
    let editor = build(mtm, &shot);
    EDITORS.with(|e| e.borrow_mut().push(editor.clone()));
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Regular);
    editor.window.makeKeyAndOrderFront(None);
    activate_app();
}

fn build(mtm: MainThreadMarker, shot: &Rc<Screenshot>) -> Rc<Editor> {
    let size = shot.point_size();
    let vf = screen_under_mouse(mtm).visibleFrame();
    let fit = 1f64
        .min(vf.width() * 0.85 / size.width)
        .min((vf.height() * 0.85 - TOOLBAR_H) / size.height);
    let content = CGSize::new(
        (size.width * fit + 40.0).max(1060.0),
        (size.height * fit + TOOLBAR_H + 40.0).max(480.0),
    );
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            CGRect::new(CGPoint::new(0.0, 0.0), content),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            objc2_app_kit::NSBackingStoreType::Buffered,
            false,
        )
    };
    window.setTitle(&ns("ScreenC4 — 注釈"));
    unsafe { window.setReleasedWhenClosed(false) };
    window.setMinSize(CGSize::new(1060.0, 360.0));

    let canvas = CanvasView::new(mtm, shot);
    let root = window.contentView().expect("content view");

    // キャンバス
    let scroll = NSScrollView::initWithFrame(
        NSScrollView::alloc(mtm),
        rect(0.0, 0.0, content.width, content.height - TOOLBAR_H),
    );
    let clip = CenteringClipView::new(mtm);
    scroll.setContentView(&clip);
    scroll.setDocumentView(Some(&canvas));
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setAllowsMagnification(true);
    scroll.setMinMagnification(0.1);
    scroll.setMaxMagnification(8.0);
    scroll.setBackgroundColor(&NSColor::colorWithWhite_alpha(0.16, 1.0));
    scroll.setDrawsBackground(true);
    scroll.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    root.addSubview(&scroll);

    // ツールバー
    let bar_bg = NSVisualEffectView::initWithFrame(
        NSVisualEffectView::alloc(mtm),
        rect(0.0, content.height - TOOLBAR_H, content.width, TOOLBAR_H),
    );
    bar_bg.setMaterial(NSVisualEffectMaterial::Titlebar);
    bar_bg.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    bar_bg.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
    );
    let bar = build_toolbar(mtm, &canvas, &window);
    bar.setFrame(rect(0.0, 0.0, content.width, TOOLBAR_H));
    bar.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    bar_bg.addSubview(&bar);
    root.addSubview(&bar_bg);

    window.setInitialFirstResponder(Some(&canvas));
    window.center();
    scroll.setMagnification(fit);

    let delegate = EditorWindowDelegate::new(mtm);
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    Rc::new(Editor {
        window,
        delegate,
        canvas,
    })
}

fn separator(mtm: MainThreadMarker) -> Retained<NSView> {
    let b = NSBox::initWithFrame(NSBox::alloc(mtm), rect(0.0, 0.0, 1.0, 24.0));
    b.setBoxType(NSBoxType::Separator);
    b.setTranslatesAutoresizingMaskIntoConstraints(false);
    b.heightAnchor()
        .constraintEqualToConstant(24.0)
        .setActive(true);
    b.widthAnchor()
        .constraintEqualToConstant(1.0)
        .setActive(true);
    b.into_super()
}

fn build_toolbar(
    mtm: MainThreadMarker,
    canvas: &Retained<CanvasView>,
    window: &NSWindow,
) -> Retained<NSStackView> {
    let weak = Weak::from_retained(canvas);

    // ツール
    let images: Vec<Retained<NSImage>> = Tool::ALL
        .iter()
        .map(|t| symbol(t.symbol()).unwrap_or_default())
        .collect();
    let tool_control = unsafe {
        NSSegmentedControl::segmentedControlWithImages_trackingMode_target_action(
            &NSArray::from_retained_slice(&images),
            NSSegmentSwitchTracking::SelectOne,
            None,
            None,
            mtm,
        )
    };
    for t in Tool::ALL {
        tool_control.setToolTip_forSegment(Some(&ns(t.title())), t.index() as isize);
    }
    tool_control.setSelectedSegment(canvas.tool().index() as isize);
    tool_control.setSegmentStyle(NSSegmentStyle::Separated);
    {
        let w = weak.clone();
        let tc = Weak::from_retained(&tool_control);
        set_action(&tool_control, move |_| {
            let (Some(c), Some(tc)) = (w.load(), tc.load()) else {
                return;
            };
            let i = tc.selectedSegment().max(0) as usize;
            c.set_tool(Tool::ALL.get(i).copied().unwrap_or(Tool::Arrow));
            if let Some(win) = c.window() {
                win.makeFirstResponder(Some(&c));
            }
        });
    }
    {
        let tc = Weak::from_retained(&tool_control);
        *canvas.ivars().on_tool_change.borrow_mut() = Some(Box::new(move |t: Tool| {
            if let Some(tc) = tc.load() {
                tc.setSelectedSegment(t.index() as isize);
            }
        }));
    }

    // 色
    let swatches: Rc<RefCell<Vec<Retained<SwatchView>>>> = Rc::new(RefCell::new(vec![]));
    let color_well = NSColorWell::colorWellWithStyle(NSColorWellStyle::Minimal, mtm);
    color_well.setColor(&canvas.color().ns());
    color_well.setToolTip(Some(&ns("カスタムカラー")));
    color_well.setTranslatesAutoresizingMaskIntoConstraints(false);
    color_well
        .widthAnchor()
        .constraintEqualToConstant(38.0)
        .setActive(true);
    color_well
        .heightAnchor()
        .constraintEqualToConstant(24.0)
        .setActive(true);
    let refresh_swatches = {
        let swatches = swatches.clone();
        let w = weak.clone();
        let cw = Weak::from_retained(&color_well);
        Rc::new(move |sync_well: bool| {
            let Some(c) = w.load() else { return };
            let color = c.color();
            for s in swatches.borrow().iter() {
                s.set_selected(s.ivars().color == color);
            }
            if sync_well {
                if let Some(cw) = cw.load() {
                    cw.setColor(&color.ns());
                }
            }
        })
    };
    for color in palette() {
        let w = weak.clone();
        let r = refresh_swatches.clone();
        let s = SwatchView::new(mtm, color, move || {
            if let Some(c) = w.load() {
                c.set_color(color);
            }
            r(true);
        });
        swatches.borrow_mut().push(s);
    }
    {
        let w = weak.clone();
        let r = refresh_swatches.clone();
        let cw = Weak::from_retained(&color_well);
        set_action(&color_well, move |_| {
            let (Some(c), Some(cw)) = (w.load(), cw.load()) else {
                return;
            };
            c.set_color(Rgba::from_ns(&cw.color()));
            r(false);
        });
    }
    {
        let r = refresh_swatches.clone();
        *canvas.ivars().on_color_change.borrow_mut() = Some(Box::new(move || r(true)));
    }
    refresh_swatches(false);

    // 太さ
    let labels: Vec<Retained<NSString>> = ["細", "中", "太"].iter().map(|s| ns(s)).collect();
    let width_control = unsafe {
        NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
            &NSArray::from_retained_slice(&labels),
            NSSegmentSwitchTracking::SelectOne,
            None,
            None,
            mtm,
        )
    };
    width_control.setSelectedSegment(1);
    width_control.setToolTip(Some(&ns("線の太さ / 文字サイズ")));
    {
        let w = weak.clone();
        let wc = Weak::from_retained(&width_control);
        set_action(&width_control, move |_| {
            let (Some(c), Some(wc)) = (w.load(), wc.load()) else {
                return;
            };
            c.set_width(WIDTHS[wc.selectedSegment().clamp(0, 2) as usize]);
        });
    }

    let icon_button = |name: &str, tip: &str, f: Box<dyn Fn(&CanvasView)>| {
        let b = NSButton::new(mtm);
        if let Some(img) = symbol(name) {
            b.setImage(Some(&img));
        }
        b.setTitle(&ns(""));
        b.setBezelStyle(NSBezelStyle::Toolbar);
        b.setToolTip(Some(&ns(tip)));
        let w = weak.clone();
        set_action(&b, move |_| {
            if let Some(c) = w.load() {
                f(&c);
            }
        });
        b
    };
    let undo = icon_button(
        "arrow.uturn.backward",
        "取り消す (⌘Z)",
        Box::new(|c| c.undo()),
    );
    let redo = icon_button(
        "arrow.uturn.forward",
        "やり直す (⇧⌘Z)",
        Box::new(|c| c.redo()),
    );

    let text_button = |title: &str, name: &str, f: Box<dyn Fn(&CanvasView)>| {
        let b = NSButton::new(mtm);
        b.setTitle(&ns(title));
        if let Some(img) = symbol(name) {
            b.setImage(Some(&img));
        }
        b.setImagePosition(NSCellImagePosition::ImageLeading);
        b.setBezelStyle(NSBezelStyle::Push);
        let w = weak.clone();
        set_action(&b, move |_| {
            if let Some(c) = w.load() {
                f(&c);
            }
        });
        b
    };
    let pin_b = text_button("ピン", "pin", Box::new(|c| c.pin()));
    let copy_b = text_button("コピー", "doc.on.doc", Box::new(|c| c.copy_image()));
    let save_b = text_button(
        "保存",
        "square.and.arrow.down",
        Box::new(|c| c.quick_save()),
    );
    save_b.setBezelColor(Some(&NSColor::controlAccentColor()));

    let mut color_views: Vec<Retained<NSView>> = swatches
        .borrow()
        .iter()
        .map(|s| s.clone().into_super())
        .collect();
    color_views.push(color_well.clone().into_super().into_super());
    let colors = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&color_views), mtm);
    colors.setSpacing(4.0);
    let spacer = NSView::new(mtm);
    spacer.setContentHuggingPriority_forOrientation(
        1.0,
        objc2_app_kit::NSLayoutConstraintOrientation::Horizontal,
    );

    let views: Vec<Retained<NSView>> = vec![
        tool_control.into_super().into_super(),
        separator(mtm),
        colors.into_super(),
        separator(mtm),
        width_control.into_super().into_super(),
        spacer,
        undo.into_super().into_super(),
        redo.into_super().into_super(),
        separator(mtm),
        pin_b.into_super().into_super(),
        copy_b.into_super().into_super(),
        save_b.into_super().into_super(),
    ];
    let bar = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&views), mtm);
    bar.setSpacing(10.0);
    bar.setEdgeInsets(objc2_foundation::NSEdgeInsets {
        top: 0.0,
        left: 12.0,
        bottom: 0.0,
        right: 12.0,
    });
    let _ = window;
    bar
}

// MARK: - Window delegate

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4EditorWindowDelegate"]
    struct EditorWindowDelegate;

    unsafe impl NSObjectProtocol for EditorWindowDelegate {}

    unsafe impl NSWindowDelegate for EditorWindowDelegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, n: &NSNotification) {
            let obj = n.object();
            let (removed, empty) = EDITORS.with(|e| {
                let mut e = e.borrow_mut();
                let (gone, keep): (Vec<Rc<Editor>>, Vec<Rc<Editor>>) =
                    e.drain(..).partition(|ed| {
                        obj.as_deref()
                            .is_some_and(|o| std::ptr::eq(o, ed.window.as_ref() as &AnyObject))
                    });
                *e = keep;
                (gone, e.is_empty())
            });
            on_main(move || {
                drop(removed);
                if empty {
                    NSApplication::sharedApplication(mtm())
                        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
                }
            });
        }
    }
);

impl EditorWindowDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

// MARK: - Clip view

define_class!(
    #[unsafe(super(NSClipView, NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4CenteringClipView"]
    struct CenteringClipView;

    unsafe impl NSObjectProtocol for CenteringClipView {}

    impl CenteringClipView {
        #[unsafe(method(constrainBoundsRect:))]
        fn constrain_bounds_rect(&self, proposed: CGRect) -> CGRect {
            let mut r: CGRect = unsafe { msg_send![super(self), constrainBoundsRect: proposed] };
            if let Some(doc) = self.documentView() {
                let f = doc.frame();
                if r.size.width > f.size.width {
                    r.origin.x = (f.size.width - r.size.width) / 2.0;
                }
                if r.size.height > f.size.height {
                    r.origin.y = (f.size.height - r.size.height) / 2.0;
                }
            }
            r
        }
    }
);

impl CenteringClipView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

// MARK: - Swatch

pub struct SwatchIvars {
    color: Rgba,
    selected: Cell<bool>,
    on_click: Box<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4SwatchView"]
    #[ivars = SwatchIvars]
    struct SwatchView;

    unsafe impl NSObjectProtocol for SwatchView {}

    impl SwatchView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _e: &NSEvent) {
            (self.ivars().on_click)();
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: CGRect) {
            let b = self.bounds();
            let r = b.inset(3.0, 3.0);
            self.ivars().color.ns().setFill();
            NSBezierPath::bezierPathWithOvalInRect(r).fill();
            NSColor::separatorColor().setStroke();
            NSBezierPath::bezierPathWithOvalInRect(r).stroke();
            if self.ivars().selected.get() {
                let ring = NSBezierPath::bezierPathWithOvalInRect(b.inset(0.75, 0.75));
                ring.setLineWidth(1.5);
                NSColor::controlAccentColor().setStroke();
                ring.stroke();
            }
        }
    }
);

impl SwatchView {
    fn new(mtm: MainThreadMarker, color: Rgba, on_click: impl Fn() + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SwatchIvars {
            color,
            selected: Cell::new(false),
            on_click: Box::new(on_click),
        });
        let v: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, 20.0, 20.0)] };
        v.setTranslatesAutoresizingMaskIntoConstraints(false);
        v.widthAnchor()
            .constraintEqualToConstant(20.0)
            .setActive(true);
        v.heightAnchor()
            .constraintEqualToConstant(20.0)
            .setActive(true);
        v
    }

    fn set_selected(&self, s: bool) {
        self.ivars().selected.set(s);
        self.setNeedsDisplay(true);
    }
}

// MARK: - Canvas

struct CanvasState {
    state: EditorState,
    undo: Vec<EditorState>,
    redo: Vec<EditorState>,
    tool: Tool,
    color: Rgba,
    width: CGFloat,
    current: Option<Annotation>,
    selected: Option<usize>,
    drag_start: Option<CGPoint>,
    last_point: Option<CGPoint>,
    moved_since_down: bool,
    crop_draft: Option<CGRect>,
    text_field: Option<Retained<NSTextField>>,
}

pub struct CanvasIvars {
    base_cg: CFRetained<CGImage>,
    scale: CGFloat,
    base_image: Retained<NSImage>,
    pixelated: OnceCell<Option<Retained<NSImage>>>,
    st: RefCell<CanvasState>,
    on_tool_change: RefCell<Option<Box<dyn Fn(Tool)>>>,
    on_color_change: RefCell<Option<Box<dyn Fn()>>>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4CanvasView"]
    #[ivars = CanvasIvars]
    pub struct CanvasView;

    unsafe impl NSObjectProtocol for CanvasView {}
    unsafe impl NSControlTextEditingDelegate for CanvasView {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, _n: &NSNotification) {
            let tf = self.ivars().st.borrow().text_field.clone();
            if let Some(tf) = tf {
                let w = tf.frame().size.width;
                tf.sizeToFit();
                let mut f = tf.frame();
                f.size.width = w.max(f.size.width + 20.0);
                tf.setFrame(f);
            }
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn control_text_did_end_editing(&self, _n: &NSNotification) {
            self.commit_text();
        }
    }
    unsafe impl NSTextFieldDelegate for CanvasView {}

    impl CanvasView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let cursor = match self.tool() {
                Tool::Select => NSCursor::arrowCursor(),
                Tool::Text => NSCursor::IBeamCursor(),
                _ => NSCursor::crosshairCursor(),
            };
            self.addCursorRect_cursor(self.bounds(), &cursor);
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: CGRect) {
            self.draw();
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            self.on_mouse_down(e);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            self.on_mouse_dragged(e);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _e: &NSEvent) {
            self.on_mouse_up();
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            if !self.on_key_down(e) {
                unsafe {
                    let _: () = msg_send![super(self), keyDown: e];
                }
            }
        }

        #[unsafe(method(undo:))]
        fn undo_action(&self, _s: Option<&AnyObject>) {
            self.undo();
        }

        #[unsafe(method(redo:))]
        fn redo_action(&self, _s: Option<&AnyObject>) {
            self.redo();
        }

        #[unsafe(method(copy:))]
        fn copy_action(&self, _s: Option<&AnyObject>) {
            self.copy_image();
        }

        #[unsafe(method(quickSave:))]
        fn quick_save_action(&self, _s: Option<&AnyObject>) {
            self.quick_save();
        }

        #[unsafe(method(saveAs:))]
        fn save_as_action(&self, _s: Option<&AnyObject>) {
            self.save_as();
        }
    }
);

impl CanvasView {
    fn new(mtm: MainThreadMarker, shot: &Screenshot) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(CanvasIvars {
            base_cg: shot.image.clone(),
            scale: shot.scale,
            base_image: shot.ns_image(),
            pixelated: OnceCell::new(),
            st: RefCell::new(CanvasState {
                state: EditorState::default(),
                undo: vec![],
                redo: vec![],
                tool: Tool::Arrow,
                color: Rgba::from_ns(&NSColor::systemRedColor()),
                width: 4.0,
                current: None,
                selected: None,
                drag_start: None,
                last_point: None,
                moved_since_down: false,
                crop_draft: None,
                text_field: None,
            }),
            on_tool_change: RefCell::new(None),
            on_color_change: RefCell::new(None),
        });
        unsafe {
            msg_send![super(this), initWithFrame: CGRect::new(CGPoint::new(0.0, 0.0), shot.point_size())]
        }
    }

    fn tool(&self) -> Tool {
        self.ivars().st.borrow().tool
    }

    fn color(&self) -> Rgba {
        self.ivars().st.borrow().color
    }

    fn set_tool(&self, t: Tool) {
        {
            let mut st = self.ivars().st.borrow_mut();
            st.tool = t;
            st.selected = None;
        }
        self.commit_text();
        if let Some(w) = self.window() {
            w.invalidateCursorRectsForView(self);
        }
        self.setNeedsDisplay(true);
    }

    fn set_color(&self, c: Rgba) {
        self.ivars().st.borrow_mut().color = c;
        self.apply_style_to_selection();
    }

    fn set_width(&self, w: CGFloat) {
        self.ivars().st.borrow_mut().width = w;
        self.apply_style_to_selection();
    }

    fn pixelated(&self) -> Option<&NSImage> {
        self.ivars()
            .pixelated
            .get_or_init(|| {
                let iv = self.ivars();
                let block = (12.0 * iv.scale).max(10.0) as usize;
                models::pixelate(&iv.base_cg, block).map(|img| ns_image(&img, self.bounds().size))
            })
            .as_deref()
    }

    // MARK: State

    fn push_undo(st: &mut CanvasState) {
        st.undo.push(st.state.clone());
        if st.undo.len() > 200 {
            st.undo.remove(0);
        }
        st.redo.clear();
    }

    fn mutate(&self, change: impl FnOnce(&mut EditorState)) {
        {
            let mut st = self.ivars().st.borrow_mut();
            Self::push_undo(&mut st);
            change(&mut st.state);
        }
        self.setNeedsDisplay(true);
    }

    fn undo(&self) {
        self.commit_text();
        let ok = {
            let mut st = self.ivars().st.borrow_mut();
            match st.undo.pop() {
                Some(prev) => {
                    let cur = std::mem::replace(&mut st.state, prev);
                    st.redo.push(cur);
                    st.selected = None;
                    true
                }
                None => false,
            }
        };
        if !ok {
            objc2_app_kit::NSBeep();
        }
        self.setNeedsDisplay(true);
    }

    fn redo(&self) {
        let ok = {
            let mut st = self.ivars().st.borrow_mut();
            match st.redo.pop() {
                Some(next) => {
                    let cur = std::mem::replace(&mut st.state, next);
                    st.undo.push(cur);
                    st.selected = None;
                    true
                }
                None => false,
            }
        };
        if !ok {
            objc2_app_kit::NSBeep();
        }
        self.setNeedsDisplay(true);
    }

    fn apply_style_to_selection(&self) {
        let (sel, color, width, len) = {
            let st = self.ivars().st.borrow();
            (st.selected, st.color, st.width, st.state.annotations.len())
        };
        let Some(i) = sel.filter(|i| *i < len) else {
            return;
        };
        self.mutate(|s| {
            s.annotations[i].color = color;
            s.annotations[i].width = width;
        });
    }

    fn next_counter(&self) -> usize {
        let st = self.ivars().st.borrow();
        st.state
            .annotations
            .iter()
            .filter(|a| a.kind == Kind::Counter)
            .map(|a| a.number)
            .max()
            .unwrap_or(0)
            + 1
    }

    // MARK: Drawing

    fn draw(&self) {
        self.draw_content();
        let bounds = self.bounds();
        let st = self.ivars().st.borrow();
        if let Some(c) = &st.current {
            annotation::draw(c, self.pixelated(), bounds);
        }
        if st.tool == Tool::Select {
            if let Some(a) = st.selected.and_then(|i| st.state.annotations.get(i)) {
                let p = NSBezierPath::bezierPathWithRect(a.bounds().inset(-4.0, -4.0));
                set_line_dash(&p, &[4.0, 3.0]);
                p.setLineWidth(1.0);
                NSColor::controlAccentColor().setStroke();
                p.stroke();
            }
        }
        if let Some(crop) = st.crop_draft.or(st.state.crop) {
            let path = NSBezierPath::bezierPathWithRect(bounds);
            path.appendBezierPathWithRect(crop);
            path.setWindingRule(objc2_app_kit::NSWindingRule::EvenOdd);
            NSColor::colorWithWhite_alpha(0.0, 0.55).setFill();
            path.fill();
            let b = NSBezierPath::bezierPathWithRect(crop);
            b.setLineWidth(1.5);
            set_line_dash(&b, &[6.0, 4.0]);
            NSColor::whiteColor().setStroke();
            b.stroke();
        }
    }

    /// 画像 + 確定済み注釈（書き出しでも使用）
    fn draw_content(&self) {
        let bounds = self.bounds();
        unsafe {
            self.ivars()
                .base_image
                .drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    bounds,
                    CGRect::ZERO,
                    objc2_app_kit::NSCompositingOperation::Copy,
                    1.0,
                    true,
                    None,
                );
        }
        let annotations = self.ivars().st.borrow().state.annotations.clone();
        for a in &annotations {
            annotation::draw(a, self.pixelated(), bounds);
        }
    }

    pub fn rendered_image(&self) -> Option<CFRetained<CGImage>> {
        let iv = self.ivars();
        let pw = CGImage::width(Some(&iv.base_cg));
        let ph = CGImage::height(Some(&iv.base_cg));
        let bounds = self.bounds();
        let ctx = bitmap_context(std::ptr::null_mut(), pw, ph)?;
        CGContext::translate_ctm(Some(&ctx), 0.0, ph as CGFloat);
        CGContext::scale_ctm(
            Some(&ctx),
            pw as CGFloat / bounds.width(),
            -(ph as CGFloat) / bounds.height(),
        );
        let g = NSGraphicsContext::graphicsContextWithCGContext_flipped(&ctx, true);
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&g));
        self.draw_content();
        NSGraphicsContext::restoreGraphicsState_class();
        let img = CGBitmapContextCreateImage(Some(&ctx))?;
        if let Some(crop) = iv.st.borrow().state.crop {
            let sx = pw as CGFloat / bounds.width();
            let sy = ph as CGFloat / bounds.height();
            let r = rect(
                crop.min_x() * sx,
                crop.min_y() * sy,
                crop.width() * sx,
                crop.height() * sy,
            )
            .integral();
            return Some(models::crop(&img, r).unwrap_or(img));
        }
        Some(img)
    }

    // MARK: Mouse

    fn point(&self, e: &NSEvent) -> CGPoint {
        self.convertPoint_fromView(e.locationInWindow(), None)
    }

    fn on_mouse_down(&self, e: &NSEvent) {
        self.commit_text();
        if let Some(w) = self.window() {
            w.makeFirstResponder(Some(self));
        }
        let p = self.point(e);
        let (tool, color, width) = {
            let mut st = self.ivars().st.borrow_mut();
            st.drag_start = Some(p);
            st.last_point = Some(p);
            st.moved_since_down = false;
            (st.tool, st.color, st.width)
        };
        match tool {
            Tool::Select => {
                let mut st = self.ivars().st.borrow_mut();
                st.selected = st.state.annotations.iter().rposition(|a| a.hit_test(p));
            }
            Tool::Text => {
                let hit = {
                    let st = self.ivars().st.borrow();
                    st.state
                        .annotations
                        .iter()
                        .rposition(|a| a.kind == Kind::Text && a.hit_test(p))
                };
                match hit {
                    Some(i) if e.clickCount() == 2 => self.edit_text(i),
                    _ => self.begin_text(p, ""),
                }
            }
            Tool::Counter => {
                let mut a = Annotation::new(Kind::Counter, vec![p], color, width);
                a.number = self.next_counter();
                self.mutate(|s| s.annotations.push(a));
            }
            Tool::Crop => self.ivars().st.borrow_mut().crop_draft = None,
            _ => {
                let kind = match tool {
                    Tool::Arrow => Kind::Arrow,
                    Tool::Line => Kind::Line,
                    Tool::Rect => Kind::Rect,
                    Tool::Ellipse => Kind::Ellipse,
                    Tool::Pen => Kind::Pen,
                    Tool::Highlighter => Kind::Highlighter,
                    _ => Kind::Pixelate,
                };
                let points = if matches!(kind, Kind::Pen | Kind::Highlighter) {
                    vec![p]
                } else {
                    vec![p, p]
                };
                self.ivars().st.borrow_mut().current =
                    Some(Annotation::new(kind, points, color, width));
            }
        }
        self.setNeedsDisplay(true);
    }

    fn on_mouse_dragged(&self, e: &NSEvent) {
        let bounds = self.bounds();
        let mut st = self.ivars().st.borrow_mut();
        let Some(start) = st.drag_start else { return };
        let mut p = self.point(e);
        p = CGPoint::new(
            p.x.clamp(0.0, bounds.width()),
            p.y.clamp(0.0, bounds.height()),
        );
        let shift = e.modifierFlags().contains(NSEventModifierFlags::Shift);

        match st.tool {
            Tool::Select => {
                if let (Some(i), Some(last)) = (st.selected, st.last_point) {
                    if !st.moved_since_down {
                        Self::push_undo(&mut st);
                        st.moved_since_down = true;
                    }
                    if let Some(a) = st.state.annotations.get_mut(i) {
                        a.offset(p.x - last.x, p.y - last.y);
                    }
                }
            }
            Tool::Crop => st.crop_draft = Some(rect_from_points(start, p)),
            Tool::Pen | Tool::Highlighter => {
                if let Some(c) = st.current.as_mut() {
                    c.points.push(p);
                }
            }
            Tool::Arrow | Tool::Line => {
                if shift {
                    // 45° 単位にスナップ
                    let q = std::f64::consts::FRAC_PI_4;
                    let a = ((p.y - start.y).atan2(p.x - start.x) / q).round() * q;
                    let len = (p.x - start.x).hypot(p.y - start.y);
                    p = CGPoint::new(start.x + a.cos() * len, start.y + a.sin() * len);
                }
                if let Some(c) = st.current.as_mut() {
                    c.points = vec![start, p];
                }
            }
            _ => {
                if shift {
                    // 正方形 / 正円
                    let side = (p.x - start.x).abs().max((p.y - start.y).abs());
                    p = CGPoint::new(
                        start.x + if p.x >= start.x { side } else { -side },
                        start.y + if p.y >= start.y { side } else { -side },
                    );
                }
                if let Some(c) = st.current.as_mut() {
                    c.points = vec![start, p];
                }
            }
        }
        st.last_point = Some(p);
        drop(st);
        self.setNeedsDisplay(true);
    }

    fn on_mouse_up(&self) {
        let (tool, draft, has_crop, current) = {
            let mut st = self.ivars().st.borrow_mut();
            st.drag_start = None;
            st.last_point = None;
            (
                st.tool,
                st.crop_draft.take(),
                st.state.crop.is_some(),
                st.current.take(),
            )
        };
        if tool == Tool::Crop {
            match draft {
                Some(d) if d.width() > 5.0 && d.height() > 5.0 => {
                    self.mutate(|s| s.crop = Some(d.integral()))
                }
                _ if has_crop => self.mutate(|s| s.crop = None), // クリックで切り抜き解除
                _ => {}
            }
        } else if let Some(c) = current.filter(|c| c.is_meaningful()) {
            self.mutate(|s| s.annotations.push(c));
        }
        self.setNeedsDisplay(true);
    }

    // MARK: Keyboard

    fn on_key_down(&self, e: &NSEvent) -> bool {
        let code = e.keyCode();
        if code == crate::hotkeys::vk::DELETE || code == crate::hotkeys::vk::FORWARD_DELETE {
            let sel = {
                let st = self.ivars().st.borrow();
                st.selected.filter(|i| *i < st.state.annotations.len())
            };
            if let Some(i) = sel {
                self.mutate(|s| {
                    s.annotations.remove(i);
                });
                self.ivars().st.borrow_mut().selected = None;
            }
            return true;
        }
        if code == crate::hotkeys::vk::ESCAPE {
            let mut st = self.ivars().st.borrow_mut();
            st.selected = None;
            st.crop_draft = None;
            drop(st);
            self.setNeedsDisplay(true);
            return true;
        }
        let flags = e.modifierFlags()
            & (NSEventModifierFlags::Command
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Option);
        if flags.is_empty() {
            if let Some(ch) = e
                .charactersIgnoringModifiers()
                .map(|s| s.to_string().to_lowercase())
            {
                if let Some(t) = ch
                    .chars()
                    .next()
                    .and_then(|c| Tool::ALL.into_iter().find(|t| t.shortcut() == c))
                {
                    self.set_tool(t);
                    if let Some(f) = self.ivars().on_tool_change.borrow().as_ref() {
                        f(t);
                    }
                    return true;
                }
            }
        }
        false
    }

    // MARK: Text

    fn begin_text(&self, p: CGPoint, initial: &str) {
        let mtm = self.mtm();
        let (color, width) = {
            let st = self.ivars().st.borrow();
            (st.color, st.width)
        };
        let style = Annotation::new(Kind::Text, vec![p], color, width);
        let tf = NSTextField::textFieldWithString(&ns(initial), mtm);
        tf.setFont(Some(&NSFont::systemFontOfSize_weight(
            style.font_size(),
            unsafe { NSFontWeightBold },
        )));
        tf.setTextColor(Some(&color.ns()));
        tf.setBordered(false);
        tf.setBezeled(false);
        tf.setDrawsBackground(true);
        tf.setBackgroundColor(Some(&white(0.15)));
        tf.setFocusRingType(NSFocusRingType::None);
        tf.setPlaceholderString(Some(&ns("テキスト")));
        unsafe { tf.setDelegate(Some(ProtocolObject::from_ref(self))) };
        tf.sizeToFit();
        let h = tf.frame().size.height;
        let w = (tf.frame().size.width + 20.0).max(120.0);
        tf.setFrame(rect(p.x - 2.0, p.y, w, h));
        self.addSubview(&tf);
        self.ivars().st.borrow_mut().text_field = Some(tf.clone());
        if let Some(win) = self.window() {
            win.makeFirstResponder(Some(&tf));
        }
    }

    fn edit_text(&self, index: usize) {
        let a = self.ivars().st.borrow().state.annotations[index].clone();
        {
            let mut st = self.ivars().st.borrow_mut();
            st.color = a.color;
            st.width = a.width;
        }
        if let Some(f) = self.ivars().on_color_change.borrow().as_ref() {
            f();
        }
        self.mutate(|s| {
            s.annotations.remove(index);
        });
        self.begin_text(a.points[0], &a.text);
    }

    fn commit_text(&self) {
        let Some(tf) = self.ivars().st.borrow_mut().text_field.take() else {
            return;
        };
        let text = tf.stringValue().to_string();
        let f = tf.frame();
        tf.removeFromSuperview();
        let (color, width) = {
            let st = self.ivars().st.borrow();
            (st.color, st.width)
        };
        let mut a = Annotation::new(
            Kind::Text,
            vec![CGPoint::new(f.origin.x + 2.0, f.origin.y)],
            color,
            width,
        );
        a.text = text;
        if a.is_meaningful() {
            self.mutate(|s| s.annotations.push(a));
        }
        if let Some(w) = self.window() {
            w.makeFirstResponder(Some(self));
        }
    }

    // MARK: Output

    fn copy_image(&self) {
        self.commit_text();
        let Some(img) = self.rendered_image() else {
            return;
        };
        models::copy_image(&img, self.ivars().scale);
        toast::show_with("コピーしました", "doc.on.doc.fill");
    }

    fn quick_save(&self) {
        self.commit_text();
        let Some(img) = self.rendered_image() else {
            return;
        };
        match models::save_image(&img, self.ivars().scale, None) {
            Ok(p) => toast::show_with(
                &format!(
                    "保存しました：{}",
                    p.file_name().unwrap_or_default().to_string_lossy()
                ),
                "square.and.arrow.down.fill",
            ),
            Err(e) => coordinator::show_error(&CaptureError::msg(&e)),
        }
    }

    fn save_as(&self) {
        self.commit_text();
        let (Some(img), Some(window)) = (self.rendered_image(), self.window()) else {
            return;
        };
        let mtm = self.mtm();
        let panel = NSSavePanel::savePanel(mtm);
        let types = unsafe {
            [
                objc2_uniform_type_identifiers::UTTypePNG,
                objc2_uniform_type_identifiers::UTTypeJPEG,
            ]
        };
        panel.setAllowedContentTypes(&NSArray::from_slice(&types));
        let dir = PathBuf::from(settings::save_directory());
        panel.setDirectoryURL(Some(&models::file_url(&dir)));
        let name = models::unique_path("ScreenC4", models::file_extension(), &dir);
        panel.setNameFieldStringValue(&ns(&name.file_name().unwrap_or_default().to_string_lossy()));
        let scale = self.ivars().scale;
        let p2 = panel.clone();
        let handler = RcBlock::new(move |resp: isize| {
            if resp != NSModalResponseOK {
                return;
            }
            let Some(path) = p2.URL().and_then(|u| u.path()) else {
                return;
            };
            if let Err(e) = models::save_image(&img, scale, Some(Path::new(&path.to_string()))) {
                coordinator::show_error(&CaptureError::msg(&e));
            }
        });
        panel.beginSheetModalForWindow_completionHandler(&window, &handler);
    }

    fn pin(&self) {
        self.commit_text();
        let Some(img) = self.rendered_image() else {
            return;
        };
        pin::open(Screenshot::new(img, self.ivars().scale));
    }

    #[allow(dead_code)]
    pub fn debug_add(&self, a: Annotation) {
        self.ivars().st.borrow_mut().state.annotations.push(a);
        self.setNeedsDisplay(true);
    }
}

// MARK: - Debug snapshot

/// 開発用: `screenc4 --snapshot <image> <out-dir>` でエディタを描画して PNG を書き出す
pub fn run_debug_snapshot_if_requested() -> bool {
    let args: Vec<String> = std::env::args().collect();
    let Some(i) = args.iter().position(|a| a == "--snapshot") else {
        return false;
    };
    let (Some(input), Some(out)) = (args.get(i + 1), args.get(i + 2)) else {
        return false;
    };
    let Some(shot) = models::load_image(Path::new(input)) else {
        std::process::exit(1)
    };
    let out = PathBuf::from(out);
    open(shot);
    crate::util::after(1.0, move || {
        let Some(ed) = EDITORS.with(|e| e.borrow().last().cloned()) else {
            std::process::exit(2)
        };
        let c = &ed.canvas;
        let b = c.bounds();
        let (w, h) = (b.width(), b.height());
        let rgba = |c: Retained<NSColor>| Rgba::from_ns(&c);
        let pt = CGPoint::new;
        c.debug_add(Annotation::new(
            Kind::Arrow,
            vec![pt(w * 0.1, h * 0.1), pt(w * 0.4, h * 0.4)],
            rgba(NSColor::systemRedColor()),
            4.0,
        ));
        c.debug_add(Annotation::new(
            Kind::Rect,
            vec![pt(w * 0.5, h * 0.1), pt(w * 0.9, h * 0.35)],
            rgba(NSColor::systemBlueColor()),
            4.0,
        ));
        c.debug_add(Annotation::new(
            Kind::Pixelate,
            vec![pt(w * 0.3, h * 0.55), pt(w * 0.7, h * 0.75)],
            rgba(NSColor::blackColor()),
            4.0,
        ));
        let mut t = Annotation::new(
            Kind::Text,
            vec![pt(w * 0.1, h * 0.8)],
            rgba(NSColor::systemGreenColor()),
            4.0,
        );
        t.text = "テキスト注釈".into();
        c.debug_add(t);
        let mut n = Annotation::new(
            Kind::Counter,
            vec![pt(w * 0.85, h * 0.8)],
            rgba(NSColor::systemOrangeColor()),
            4.0,
        );
        n.number = 1;
        c.debug_add(n);
        c.debug_add(Annotation::new(
            Kind::Highlighter,
            vec![pt(w * 0.1, h * 0.5), pt(w * 0.3, h * 0.5)],
            rgba(NSColor::systemYellowColor()),
            4.0,
        ));
        ed.window.displayIfNeeded();
        if let Some(view) = ed.window.contentView() {
            if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) {
                view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
                if let Some(cg) = rep.CGImage() {
                    let _ = models::save_image(
                        &crate::util::cf_retain(&*cg),
                        2.0,
                        Some(&out.join("editor.png")),
                    );
                }
            }
        }
        if let Some(img) = c.rendered_image() {
            let _ = models::save_image(&img, c.ivars().scale, Some(&out.join("rendered.png")));
        }
        crate::hotkeys::register_all();
        crate::hotkeys::unregister_all();
        for line in crate::menubar::debug_menu_titles() {
            eprintln!("menu: {line}");
        }
        crate::settings_window::show();
        crate::quick_access::show(models::CaptureItem::Image(Screenshot::new(
            c.ivars().base_cg.clone(),
            1.0,
        )));
        let out2 = out.clone();
        crate::util::after(0.8, move || {
            for w in NSApplication::sharedApplication(mtm()).windows().iter() {
                let title = w.title().to_string();
                let name = if title.contains("設定") {
                    "settings.png"
                } else if w.level() == objc2_app_kit::NSFloatingWindowLevel {
                    "quick.png"
                } else {
                    continue;
                };
                if let Some(view) = w.contentView() {
                    if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) {
                        view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
                        if let Some(cg) = rep.CGImage() {
                            let _ = models::save_image(
                                &crate::util::cf_retain(&*cg),
                                2.0,
                                Some(&out2.join(name)),
                            );
                        }
                    }
                }
            }
            std::process::exit(0);
        });
    });
    true
}
