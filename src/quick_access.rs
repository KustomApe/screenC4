//! キャプチャ直後に画面左下へ表示されるサムネイル（CleanShot の Quick Access Overlay 相当）

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSButton, NSColor, NSDragOperation, NSDraggingContext,
    NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSFloatingWindowLevel, NSFont,
    NSFontWeightBold, NSFontWeightSemibold, NSImage, NSPasteboard, NSPasteboardWriting,
    NSResponder, NSScreen, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSData, NSObjectProtocol, NSTimer, NSURL};

use crate::models::{self, CaptureItem, file_url, ns_image};
use crate::util::{
    NoKeyPanel, RectExt, attributed, black, every, mtm, ns, rect, same, screen_under_mouse,
    set_action, symbol, symbol_sized, white,
};
use crate::{coordinator, editor, gif, pin, settings, toast};

const MAX_PANELS: usize = 5;

pub struct Card {
    panel: Retained<NoKeyPanel>,
    item: CaptureItem,
    timer: RefCell<Option<Retained<NSTimer>>>,
    dismissed: Cell<bool>,
}

struct Manager {
    cards: Vec<Rc<Card>>,
    screen: Option<Retained<NSScreen>>,
}

thread_local! {
    static MANAGER: RefCell<Manager> = const { RefCell::new(Manager { cards: Vec::new(), screen: None }) };
}

pub fn show(item: CaptureItem) {
    let mtm = mtm();
    let card = Card::new(mtm, item);
    let overflow: Vec<Rc<Card>> = MANAGER.with(|m| {
        let mut m = m.borrow_mut();
        m.screen = Some(screen_under_mouse(mtm));
        m.cards.insert(0, card.clone());
        m.cards.iter().skip(MAX_PANELS).cloned().collect()
    });
    for c in overflow {
        c.dismiss();
    }
    layout(Some(&card));
}

fn remove(card: &Card) {
    MANAGER.with(|m| {
        m.borrow_mut()
            .cards
            .retain(|c| !same(&c.panel, &card.panel))
    });
    layout(None);
}

fn layout(new_card: Option<&Rc<Card>>) {
    let (cards, screen) = MANAGER.with(|m| {
        let m = m.borrow();
        (m.cards.clone(), m.screen.clone())
    });
    let Some(screen) = screen else { return };
    let vf = screen.visibleFrame();
    let mut y = vf.min_y() + 16.0;
    for c in &cards {
        let origin = CGPoint::new(vf.min_x() + 16.0, y);
        let is_new = new_card.is_some_and(|n| Rc::ptr_eq(n, c));
        if is_new {
            c.panel
                .setFrameOrigin(CGPoint::new(origin.x - 40.0, origin.y));
            c.panel.setAlphaValue(0.0);
            c.panel.orderFrontRegardless();
        }
        let p = c.panel.clone();
        animate(0.22, move || {
            let a = p.animator();
            a.setFrameOrigin(origin);
            if is_new {
                a.setAlphaValue(1.0);
            }
        });
        y += c.panel.frame().height() + 12.0;
    }
}

fn animate(duration: f64, f: impl Fn() + 'static) {
    let group = block2::RcBlock::new(
        move |ctx: std::ptr::NonNull<objc2_app_kit::NSAnimationContext>| {
            unsafe { ctx.as_ref() }.setDuration(duration);
            f();
        },
    );
    objc2_app_kit::NSAnimationContext::runAnimationGroup_completionHandler(&group, None);
}

fn panel_size(image: CGSize) -> CGSize {
    let (max_w, max_h) = (280.0, 180.0);
    if image.width <= 0.0 || image.height <= 0.0 {
        return CGSize::new(240.0, 150.0);
    }
    let s = (max_w / image.width).min(max_h / image.height).min(2.0);
    let w = max_w.min(image.width * s);
    let h = max_h.min(image.height * s);
    CGSize::new(w.round().max(220.0), h.round().max(140.0))
}

impl Card {
    fn new(mtm: MainThreadMarker, item: CaptureItem) -> Rc<Self> {
        let thumb: Retained<NSImage> = match &item {
            CaptureItem::Image(shot) => shot.ns_image(),
            CaptureItem::Video(path) => {
                let img = if is_gif_path(path) {
                    NSImage::initWithContentsOfFile(NSImage::alloc(), &ns(&path.to_string_lossy()))
                } else {
                    gif::video_thumbnail(path, 600.0).map(|cg| {
                        let s = CGSize::new(
                            objc2_core_graphics::CGImage::width(Some(&cg)) as CGFloat,
                            objc2_core_graphics::CGImage::height(Some(&cg)) as CGFloat,
                        );
                        ns_image(&cg, s)
                    })
                };
                img.or_else(|| symbol("film")).unwrap_or_else(NSImage::new)
            }
        };
        let size = panel_size(thumb.size());
        let panel = NoKeyPanel::new(
            CGRect::new(CGPoint::new(0.0, 0.0), size),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        );
        panel.setLevel(NSFloatingWindowLevel);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setHidesOnDeactivate(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        let card = Rc::new(Card {
            panel: panel.clone(),
            item,
            timer: RefCell::new(None),
            dismissed: Cell::new(false),
        });
        let view = CardView::new(mtm, size, thumb, Rc::downgrade(&card));
        panel.setContentView(Some(&view));
        card.schedule_dismiss();
        card
    }

    fn is_video(&self) -> bool {
        matches!(self.item, CaptureItem::Video(_))
    }

    fn is_gif(&self) -> bool {
        matches!(&self.item, CaptureItem::Video(p) if is_gif_path(p))
    }

    fn set_hovering(self: &Rc<Self>, h: bool) {
        if h {
            if let Some(t) = self.timer.borrow_mut().take() {
                t.invalidate();
            }
        } else {
            self.schedule_dismiss();
        }
    }

    fn schedule_dismiss(self: &Rc<Self>) {
        if let Some(t) = self.timer.borrow_mut().take() {
            t.invalidate();
        }
        let t = settings::quick_access_timeout();
        if t <= 0.0 {
            return;
        }
        let weak = Rc::downgrade(self);
        let fired = Cell::new(false);
        let timer = every(t, move || {
            if fired.replace(true) {
                return;
            }
            if let Some(c) = weak.upgrade() {
                c.dismiss();
            }
        });
        *self.timer.borrow_mut() = Some(timer);
    }

    pub fn dismiss(&self) {
        if self.dismissed.replace(true) {
            return;
        }
        if let Some(t) = self.timer.borrow_mut().take() {
            t.invalidate();
        }
        remove(self);
        let p = self.panel.clone();
        let p2 = p.clone();
        crate::toast::fade(&p, 0.0, 0.18, move || p2.orderOut(None));
    }

    fn copy_item(&self) {
        match &self.item {
            CaptureItem::Image(shot) => models::copy_image(&shot.image, shot.scale),
            CaptureItem::Video(path) => {
                let pb = NSPasteboard::generalPasteboard();
                pb.clearContents();
                let url = file_url(path);
                let objs = NSArray::from_retained_slice(&[
                    ProtocolObject::<dyn NSPasteboardWriting>::from_retained(url),
                ]);
                pb.writeObjects(&objs);
                if self.is_gif() {
                    if let Ok(bytes) = std::fs::read(path) {
                        pb.setData_forType(
                            Some(&NSData::with_bytes(&bytes)),
                            &ns("com.compuserve.gif"),
                        );
                    }
                }
            }
        }
        toast::show_with("コピーしました", "doc.on.doc.fill");
        self.dismiss();
    }

    fn save_item(&self) {
        match &self.item {
            CaptureItem::Image(shot) => {
                let existing = shot.saved_path.borrow().clone();
                let r = match existing {
                    Some(p) => Ok(p),
                    None => models::save_shot(shot),
                };
                match r {
                    Ok(p) => toast::show_with(
                        &format!(
                            "保存しました：{}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        "square.and.arrow.down.fill",
                    ),
                    Err(e) => {
                        coordinator::show_error(&crate::capture::CaptureError::msg(&e));
                        return;
                    }
                }
            }
            CaptureItem::Video(path) => {
                let urls = NSArray::from_retained_slice(&[file_url(path)]);
                NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
            }
        }
        self.dismiss();
    }

    fn annotate_item(&self) {
        match &self.item {
            CaptureItem::Image(shot) => editor::open(shot.clone()),
            CaptureItem::Video(path) => {
                NSWorkspace::sharedWorkspace().openURL(&file_url(path));
            }
        }
        self.dismiss();
    }

    fn pin_item(&self) {
        if let CaptureItem::Image(shot) = &self.item {
            pin::open(shot.clone());
        }
        self.dismiss();
    }

    fn convert_to_gif(&self) {
        if let CaptureItem::Video(path) = &self.item {
            coordinator::convert_to_gif(path.clone(), false);
        }
        self.dismiss();
    }

    fn file_for_drag(&self) -> Option<PathBuf> {
        match &self.item {
            CaptureItem::Image(shot) => models::file_for_drag(shot),
            CaptureItem::Video(path) => Some(path.clone()),
        }
    }
}

fn is_gif_path(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

// MARK: - View

pub struct CardIvars {
    image: Retained<NSImage>,
    card: Weak<Card>,
    overlay: RefCell<Option<Retained<NSView>>>,
    mouse_down: RefCell<Option<Retained<NSEvent>>>,
    did_drag: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4QuickAccessView"]
    #[ivars = CardIvars]
    struct CardView;

    unsafe impl NSObjectProtocol for CardView {}

    unsafe impl NSDraggingSource for CardView {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operation_mask(&self, _s: &NSDraggingSession, _c: NSDraggingContext) -> NSDragOperation {
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _s: &NSDraggingSession, _p: CGPoint, op: NSDragOperation) {
            if !op.is_empty() {
                if let Some(c) = self.ivars().card.upgrade() {
                    c.dismiss();
                }
            }
        }
    }

    impl CardView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: CGRect) {
            self.draw();
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _e: &NSEvent) {
            if let Some(o) = self.ivars().overlay.borrow().as_ref() {
                o.setHidden(false);
            }
            if let Some(c) = self.ivars().card.upgrade() {
                c.set_hovering(true);
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _e: &NSEvent) {
            if let Some(o) = self.ivars().overlay.borrow().as_ref() {
                o.setHidden(true);
            }
            if let Some(c) = self.ivars().card.upgrade() {
                c.set_hovering(false);
            }
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            *self.ivars().mouse_down.borrow_mut() = Some(e.retain());
            self.ivars().did_drag.set(false);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            self.on_drag(e);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _e: &NSEvent) {
            let down = self.ivars().mouse_down.borrow_mut().take();
            if !self.ivars().did_drag.get() && down.is_some() {
                if let Some(c) = self.ivars().card.upgrade() {
                    c.annotate_item();
                }
            }
        }
    }
);

use objc2::Message;

impl CardView {
    fn new(
        mtm: MainThreadMarker,
        size: CGSize,
        image: Retained<NSImage>,
        card: Weak<Card>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(CardIvars {
            image,
            card,
            overlay: RefCell::new(None),
            mouse_down: RefCell::new(None),
            did_drag: Cell::new(false),
        });
        let v: Retained<Self> = unsafe {
            msg_send![super(this), initWithFrame: CGRect::new(CGPoint::new(0.0, 0.0), size)]
        };
        v.setWantsLayer(true);
        if let Some(layer) = v.layer() {
            layer.setCornerRadius(12.0);
            layer.setMasksToBounds(true);
            layer.setBorderWidth(1.0);
            layer.setBorderColor(Some(&white(0.25).CGColor()));
            layer.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.12, 1.0).CGColor()));
        }
        v.build_overlay(mtm);
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                CGRect::ZERO,
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&v),
                None,
            )
        };
        v.addTrackingArea(&area);
        v
    }

    fn build_overlay(&self, mtm: MainThreadMarker) {
        let Some(card) = self.ivars().card.upgrade() else {
            return;
        };
        let b = self.bounds();
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), b);
        overlay.setWantsLayer(true);
        if let Some(layer) = overlay.layer() {
            layer.setBackgroundColor(Some(&black(0.45).CGColor()));
        }
        overlay.setHidden(true);
        self.addSubview(&overlay);

        let weak = Rc::downgrade(&card);
        let action = |f: fn(&Card)| {
            let w = weak.clone();
            move |_: Option<&AnyObject>| {
                if let Some(c) = w.upgrade() {
                    f(&c);
                }
            }
        };

        // 中央の 2 ボタン
        let (bw, bh) = (120.0, 30.0);
        let primary = pill_button(mtm, "コピー");
        primary.setFrame(rect(b.mid_x() - bw / 2.0, b.mid_y() + 4.0, bw, bh));
        set_action(&primary, action(Card::copy_item));
        overlay.addSubview(&primary);
        let secondary = pill_button(
            mtm,
            if card.is_video() {
                "Finder で表示"
            } else {
                "保存"
            },
        );
        secondary.setFrame(rect(b.mid_x() - bw / 2.0, b.mid_y() - 4.0 - bh, bw, bh));
        set_action(&secondary, action(Card::save_item));
        overlay.addSubview(&secondary);

        // 角のアイコンボタン
        let place = |btn: &NSButton, top: bool, left: bool| {
            let s = 26.0;
            let x = if left { 8.0 } else { b.width() - 8.0 - s };
            let y = if top { b.height() - 8.0 - s } else { 8.0 };
            btn.setFrame(rect(x, y, s, s));
            overlay.addSubview(btn);
        };
        let close = icon_button(mtm, "xmark", "閉じる");
        set_action(&close, action(Card::dismiss));
        place(&close, true, true);
        if card.is_video() {
            let play = icon_button(mtm, "play.fill", "再生");
            set_action(&play, action(Card::annotate_item));
            place(&play, true, false);
            if !card.is_gif() {
                let g = icon_button(mtm, "photo.stack", "GIF に変換");
                set_action(&g, action(Card::convert_to_gif));
                place(&g, false, false);
            }
        } else {
            let edit = icon_button(mtm, "pencil.tip.crop.circle", "注釈を付ける");
            set_action(&edit, action(Card::annotate_item));
            place(&edit, true, false);
            let p = icon_button(mtm, "pin.fill", "画面にピン留め");
            set_action(&p, action(Card::pin_item));
            place(&p, false, false);
        }
        *self.ivars().overlay.borrow_mut() = Some(overlay);
    }

    fn draw(&self) {
        let b = self.bounds();
        let img = &self.ivars().image;
        let is = img.size();
        if is.width > 0.0 && is.height > 0.0 {
            let s = (b.width() / is.width).min(b.height() / is.height);
            let (w, h) = (is.width * s, is.height * s);
            img.drawInRect_fromRect_operation_fraction(
                rect((b.width() - w) / 2.0, (b.height() - h) / 2.0, w, h),
                CGRect::ZERO,
                objc2_app_kit::NSCompositingOperation::SourceOver,
                1.0,
            );
        }
        if let Some(c) = self.ivars().card.upgrade() {
            if c.is_video() {
                let name = if c.is_gif() {
                    "photo.stack.fill"
                } else {
                    "video.fill"
                };
                if let Some(icon) = symbol(name) {
                    icon.drawInRect(rect(10.0, 10.0, 20.0, 14.0));
                }
            }
        }
    }

    fn on_drag(&self, e: &NSEvent) {
        let iv = self.ivars();
        if iv.did_drag.get() {
            return;
        }
        let Some(down) = iv.mouse_down.borrow().clone() else {
            return;
        };
        let (a, b) = (down.locationInWindow(), e.locationInWindow());
        if (a.x - b.x).hypot(a.y - b.y) <= 4.0 {
            return;
        }
        let Some(card) = iv.card.upgrade() else {
            return;
        };
        let Some(path) = card.file_for_drag() else {
            return;
        };
        iv.did_drag.set(true);
        let url: Retained<NSURL> = file_url(&path);
        let item = NSDraggingItem::initWithPasteboardWriter(
            NSDraggingItem::alloc(),
            ProtocolObject::<dyn NSPasteboardWriting>::from_ref(&*url),
        );
        unsafe { item.setDraggingFrame_contents(self.bounds(), Some(&iv.image)) };
        let items = NSArray::from_retained_slice(&[item]);
        self.beginDraggingSessionWithItems_event_source(
            &items,
            &down,
            ProtocolObject::from_ref(self),
        );
    }
}

fn pill_button(mtm: MainThreadMarker, title: &str) -> Retained<NSButton> {
    let b = NSButton::initWithFrame(NSButton::alloc(mtm), rect(0.0, 0.0, 120.0, 30.0));
    b.setBordered(false);
    b.setWantsLayer(true);
    if let Some(layer) = b.layer() {
        layer.setBackgroundColor(Some(&white(0.92).CGColor()));
        layer.setCornerRadius(8.0);
    }
    let font = NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightSemibold });
    b.setAttributedTitle(&attributed(title, &font, &NSColor::blackColor()));
    b
}

fn icon_button(mtm: MainThreadMarker, name: &str, tip: &str) -> Retained<NSButton> {
    let b = NSButton::initWithFrame(NSButton::alloc(mtm), rect(0.0, 0.0, 26.0, 26.0));
    if let Some(img) = symbol_sized(name, 11.0, unsafe { NSFontWeightBold }) {
        b.setImage(Some(&img));
    }
    b.setTitle(&ns(""));
    b.setContentTintColor(Some(&NSColor::whiteColor()));
    b.setBordered(false);
    b.setToolTip(Some(&ns(tip)));
    b.setWantsLayer(true);
    if let Some(layer) = b.layer() {
        layer.setBackgroundColor(Some(&black(0.55).CGColor()));
        layer.setCornerRadius(13.0);
    }
    b
}
