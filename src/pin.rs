//! スクリーンショットを最前面に浮かべて表示する（ピン留め）

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSFloatingWindowLevel, NSImage, NSMenu, NSMenuItem, NSResponder, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObjectProtocol;

use crate::models::{self, Screenshot};
use crate::util::{KeyPanel, RectExt, mtm, ns, rect, same, screen_under_mouse, set_action, white};
use crate::{editor, toast};

pub struct Pin {
    panel: Retained<KeyPanel>,
    shot: Rc<Screenshot>,
}

thread_local! {
    static PINS: RefCell<Vec<Rc<Pin>>> = const { RefCell::new(Vec::new()) };
}

pub fn open(shot: Rc<Screenshot>) {
    let mtm = mtm();
    let natural = shot.point_size();
    let vf = screen_under_mouse(mtm).visibleFrame();
    let limit = (vf.width() * 0.6 / natural.width)
        .min(vf.height() * 0.6 / natural.height)
        .min(1.0);
    let size = CGSize::new(
        (natural.width * limit).max(40.0),
        (natural.height * limit).max(40.0),
    );
    let m = NSEvent::mouseLocation();
    let x = (m.x - size.width / 2.0).clamp(vf.min_x(), (vf.max_x() - size.width).max(vf.min_x()));
    let y = (m.y - size.height / 2.0).clamp(vf.min_y(), (vf.max_y() - size.height).max(vf.min_y()));

    let panel = KeyPanel::new(
        rect(x, y, size.width, size.height),
        NSWindowStyleMask::Borderless
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::NonactivatingPanel,
    );
    panel.setLevel(NSFloatingWindowLevel);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setMovableByWindowBackground(true);
    panel.setContentAspectRatio(natural);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    let pin = Rc::new(Pin {
        panel: panel.clone(),
        shot: shot.clone(),
    });
    let view = PinView::new(mtm, size, shot.ns_image(), Rc::downgrade(&pin));
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    panel.setContentView(Some(&view));
    PINS.with(|p| p.borrow_mut().push(pin));
    panel.makeKeyAndOrderFront(None);
}

impl Pin {
    fn close(&self) {
        self.panel.orderOut(None);
        let removed: Vec<Rc<Pin>> = PINS.with(|p| {
            let mut p = p.borrow_mut();
            let (gone, keep) = p.drain(..).partition(|x| same(&x.panel, &self.panel));
            *p = keep;
            gone
        });
        // イベント処理中のビュー自身を解放しないよう、解放は次のランループで
        crate::util::on_main(move || drop(removed));
    }

    fn copy(&self) {
        models::copy_image(&self.shot.image, self.shot.scale);
        toast::show_with("コピーしました", "doc.on.doc.fill");
    }

    fn save(&self) {
        if let Ok(p) = models::save_shot(&self.shot) {
            toast::show_with(
                &format!(
                    "保存しました：{}",
                    p.file_name().unwrap_or_default().to_string_lossy()
                ),
                "square.and.arrow.down.fill",
            );
        }
    }

    fn reset_size(&self) {
        let f = self.panel.frame();
        let s = self.shot.point_size();
        self.panel.setFrame_display(
            rect(f.min_x(), f.max_y() - s.height, s.width, s.height),
            true,
        );
    }
}

pub struct PinIvars {
    image: Retained<NSImage>,
    pin: std::rc::Weak<Pin>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4PinView"]
    #[ivars = PinIvars]
    struct PinView;

    unsafe impl NSObjectProtocol for PinView {}

    impl PinView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: CGRect) {
            let b = self.bounds();
            self.ivars().image.drawInRect_fromRect_operation_fraction(
                b,
                CGRect::ZERO,
                objc2_app_kit::NSCompositingOperation::Copy,
                1.0,
            );
            white(0.35).setStroke();
            let p = objc2_app_kit::NSBezierPath::bezierPathWithRect(b.inset(0.5, 0.5));
            p.setLineWidth(1.0);
            p.stroke();
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            if e.clickCount() == 2 {
                if let Some(p) = self.ivars().pin.upgrade() {
                    p.close();
                }
                return;
            }
            if let Some(w) = self.window() {
                w.performWindowDragWithEvent(e);
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            if e.keyCode() == crate::hotkeys::vk::ESCAPE {
                if let Some(p) = self.ivars().pin.upgrade() {
                    p.close();
                }
            } else {
                unsafe {
                    let _: () = msg_send![super(self), keyDown: e];
                }
            }
        }

        #[unsafe(method(copy:))]
        fn copy_action(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.ivars().pin.upgrade() {
                p.copy();
            }
        }

        /// スクロールで拡大縮小
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            let Some(w) = self.window() else { return };
            let k = if e.hasPreciseScrollingDeltas() { 0.005 } else { 0.05 };
            let factor = 1.0 + e.scrollingDeltaY() * k;
            let f = w.frame();
            let nw = (f.width() * factor).max(60.0);
            let nh = nw * f.height() / f.width();
            w.setFrame_display(rect(f.mid_x() - nw / 2.0, f.mid_y() - nh / 2.0, nw, nh), true);
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, _e: &NSEvent) -> Option<Retained<NSMenu>> {
            self.context_menu()
        }
    }
);

impl PinView {
    fn new(
        mtm: MainThreadMarker,
        size: CGSize,
        image: Retained<NSImage>,
        pin: std::rc::Weak<Pin>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PinIvars { image, pin });
        unsafe { msg_send![super(this), initWithFrame: CGRect::new(CGPoint::new(0.0, 0.0), size)] }
    }

    fn context_menu(&self) -> Option<Retained<NSMenu>> {
        let mtm = self.mtm();
        let weak = self.ivars().pin.clone();
        let m = NSMenu::new(mtm);
        let add = |menu: &NSMenu, title: &str, f: Box<dyn Fn(&Pin)>| -> Retained<NSMenuItem> {
            let it = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &ns(title),
                    None,
                    &ns(""),
                )
            };
            let w = weak.clone();
            set_action(&it, move |_| {
                if let Some(p) = w.upgrade() {
                    f(&p);
                }
            });
            menu.addItem(&it);
            it
        };
        add(&m, "コピー", Box::new(|p| p.copy()));
        add(&m, "保存", Box::new(|p| p.save()));
        add(
            &m,
            "注釈を付ける",
            Box::new(|p| {
                editor::open(p.shot.clone());
                p.close();
            }),
        );
        add(&m, "元のサイズ", Box::new(|p| p.reset_size()));
        let opacity = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &ns("不透明度"),
                None,
                &ns(""),
            )
        };
        let sub = NSMenu::new(mtm);
        let current = self
            .window()
            .map(|w| (w.alphaValue() * 100.0).round() as i64)
            .unwrap_or(100);
        for v in [100i64, 80, 60, 40, 20] {
            let it = add(
                &sub,
                &format!("{v}%"),
                Box::new(move |p| p.panel.setAlphaValue(v as f64 / 100.0)),
            );
            it.setState(if current == v {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
        opacity.setSubmenu(Some(&sub));
        m.addItem(&opacity);
        m.addItem(&NSMenuItem::separatorItem(mtm));
        add(&m, "閉じる", Box::new(|p| p.close()));
        Some(m)
    }
}
