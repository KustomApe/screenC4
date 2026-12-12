//! AppKit / Foundation の小さなヘルパー群

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSAttributedStringNSStringDrawing,
    NSBezierPath, NSColor, NSEvent, NSFont, NSFontAttributeName, NSFontWeightMedium,
    NSForegroundColorAttributeName, NSImage, NSImageSymbolConfiguration, NSScreen,
};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSAttributedString, NSAttributedStringKey, NSDictionary, NSNumber, NSObject, NSObjectProtocol,
    NSString, NSTimer,
};

pub fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

pub fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("must be on the main thread")
}

// MARK: - Geometry

pub fn rect(x: CGFloat, y: CGFloat, w: CGFloat, h: CGFloat) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(w, h))
}

pub trait RectExt {
    fn min_x(&self) -> CGFloat;
    fn min_y(&self) -> CGFloat;
    fn max_x(&self) -> CGFloat;
    fn max_y(&self) -> CGFloat;
    fn mid_x(&self) -> CGFloat;
    fn mid_y(&self) -> CGFloat;
    fn width(&self) -> CGFloat;
    fn height(&self) -> CGFloat;
    fn inset(&self, dx: CGFloat, dy: CGFloat) -> CGRect;
    fn offset(&self, dx: CGFloat, dy: CGFloat) -> CGRect;
    fn contains_point(&self, p: CGPoint) -> bool;
    fn intersects(&self, other: CGRect) -> bool;
    fn intersection(&self, other: CGRect) -> CGRect;
    fn integral(&self) -> CGRect;
    fn standardized(&self) -> CGRect;
}

impl RectExt for CGRect {
    fn min_x(&self) -> CGFloat {
        self.standardized().origin.x
    }
    fn min_y(&self) -> CGFloat {
        self.standardized().origin.y
    }
    fn max_x(&self) -> CGFloat {
        let r = self.standardized();
        r.origin.x + r.size.width
    }
    fn max_y(&self) -> CGFloat {
        let r = self.standardized();
        r.origin.y + r.size.height
    }
    fn mid_x(&self) -> CGFloat {
        (self.min_x() + self.max_x()) / 2.0
    }
    fn mid_y(&self) -> CGFloat {
        (self.min_y() + self.max_y()) / 2.0
    }
    fn width(&self) -> CGFloat {
        self.size.width.abs()
    }
    fn height(&self) -> CGFloat {
        self.size.height.abs()
    }
    fn inset(&self, dx: CGFloat, dy: CGFloat) -> CGRect {
        let r = self.standardized();
        rect(
            r.origin.x + dx,
            r.origin.y + dy,
            r.size.width - 2.0 * dx,
            r.size.height - 2.0 * dy,
        )
    }
    fn offset(&self, dx: CGFloat, dy: CGFloat) -> CGRect {
        rect(
            self.origin.x + dx,
            self.origin.y + dy,
            self.size.width,
            self.size.height,
        )
    }
    fn contains_point(&self, p: CGPoint) -> bool {
        p.x >= self.min_x() && p.x < self.max_x() && p.y >= self.min_y() && p.y < self.max_y()
    }
    fn intersects(&self, o: CGRect) -> bool {
        let i = self.intersection(o);
        i.size.width > 0.0 && i.size.height > 0.0
    }
    fn intersection(&self, o: CGRect) -> CGRect {
        let x0 = self.min_x().max(o.min_x());
        let y0 = self.min_y().max(o.min_y());
        let x1 = self.max_x().min(o.max_x());
        let y1 = self.max_y().min(o.max_y());
        if x1 <= x0 || y1 <= y0 {
            return rect(0.0, 0.0, 0.0, 0.0);
        }
        rect(x0, y0, x1 - x0, y1 - y0)
    }
    fn integral(&self) -> CGRect {
        let x0 = self.min_x().floor();
        let y0 = self.min_y().floor();
        let x1 = self.max_x().ceil();
        let y1 = self.max_y().ceil();
        rect(x0, y0, x1 - x0, y1 - y0)
    }
    fn standardized(&self) -> CGRect {
        let mut r = *self;
        if r.size.width < 0.0 {
            r.origin.x += r.size.width;
            r.size.width = -r.size.width;
        }
        if r.size.height < 0.0 {
            r.origin.y += r.size.height;
            r.size.height = -r.size.height;
        }
        r
    }
}

pub fn rect_from_points(a: CGPoint, b: CGPoint) -> CGRect {
    rect(
        a.x.min(b.x),
        a.y.min(b.y),
        (a.x - b.x).abs(),
        (a.y - b.y).abs(),
    )
}

// MARK: - Screens

pub fn screens(mtm: MainThreadMarker) -> Vec<Retained<NSScreen>> {
    NSScreen::screens(mtm).iter().collect()
}

pub fn screen_under_mouse(mtm: MainThreadMarker) -> Retained<NSScreen> {
    let p = NSEvent::mouseLocation();
    let all = screens(mtm);
    all.iter()
        .find(|s| s.frame().contains_point(p))
        .cloned()
        .or_else(|| NSScreen::mainScreen(mtm))
        .unwrap_or_else(|| all[0].clone())
}

pub fn display_id(screen: &NSScreen) -> u32 {
    let desc = screen.deviceDescription();
    let key = ns("NSScreenNumber");
    desc.objectForKey(&key)
        .and_then(|o| o.downcast::<NSNumber>().ok())
        .map(|n| n.unsignedIntValue())
        .unwrap_or_else(|| objc2_core_graphics::CGMainDisplayID())
}

pub fn screen_with_id(mtm: MainThreadMarker, id: u32) -> Option<Retained<NSScreen>> {
    screens(mtm).into_iter().find(|s| display_id(s) == id)
}

// MARK: - Colors / images / text

pub fn white(alpha: CGFloat) -> Retained<NSColor> {
    NSColor::colorWithWhite_alpha(1.0, alpha)
}

pub fn black(alpha: CGFloat) -> Retained<NSColor> {
    NSColor::colorWithWhite_alpha(0.0, alpha)
}

pub fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None)
}

pub fn symbol_sized(name: &str, point_size: CGFloat, weight: CGFloat) -> Option<Retained<NSImage>> {
    let img = symbol(name)?;
    let conf = NSImageSymbolConfiguration::configurationWithPointSize_weight(point_size, weight);
    img.imageWithSymbolConfiguration(&conf)
}

pub fn attributed(text: &str, font: &NSFont, color: &NSColor) -> Retained<NSAttributedString> {
    let keys: [&NSAttributedStringKey; 2] =
        unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let values: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
    let dict = NSDictionary::from_slices(&keys, &values);
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &ns(text),
            Some(&dict),
        )
    }
}

/// 角丸の黒い背景つきラベルを描く（中心指定）
pub fn draw_pill(text: &str, center: CGPoint, font_size: CGFloat) {
    let font =
        NSFont::monospacedDigitSystemFontOfSize_weight(font_size, unsafe { NSFontWeightMedium });
    let s = attributed(text, &font, &NSColor::whiteColor());
    let size = s.size();
    let r = rect(
        center.x - size.width / 2.0 - 8.0,
        center.y - size.height / 2.0 - 3.0,
        size.width + 16.0,
        size.height + 6.0,
    );
    black(0.75).setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, r.height() / 2.0, r.height() / 2.0)
        .fill();
    s.drawAtPoint(CGPoint::new(r.min_x() + 8.0, r.min_y() + 3.0));
}

pub fn set_line_dash(path: &NSBezierPath, pattern: &[CGFloat]) {
    let mut p = pattern.to_vec();
    unsafe { path.setLineDash_count_phase(p.as_mut_ptr(), p.len() as isize, 0.0) };
}

// MARK: - Target / action

pub struct ActionIvars {
    f: Box<dyn Fn(Option<&AnyObject>)>,
}

define_class!(
    /// クロージャを target/action に変換するオブジェクト
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4ActionTarget"]
    #[ivars = ActionIvars]
    pub struct ActionTarget;

    unsafe impl NSObjectProtocol for ActionTarget {}

    impl ActionTarget {
        #[unsafe(method(perform:))]
        fn perform(&self, sender: Option<&AnyObject>) {
            (self.ivars().f)(sender);
        }
    }
);

impl ActionTarget {
    pub fn new(mtm: MainThreadMarker, f: impl Fn(Option<&AnyObject>) + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ActionIvars { f: Box::new(f) });
        unsafe { msg_send![super(this), init] }
    }
}

/// `owner` が生きている間 `value` を保持する（target は weak 参照なので）
pub fn retain_with(owner: &AnyObject, value: &AnyObject) {
    // 任意のユニークなキー: value 自身のアドレス
    let key = value as *const AnyObject as *const c_void;
    unsafe {
        objc2::ffi::objc_setAssociatedObject(
            owner as *const AnyObject as *mut AnyObject,
            key,
            value as *const AnyObject as *mut AnyObject,
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
}

/// target/action を設定し、target を control に保持させる
pub fn set_action(control: &AnyObject, f: impl Fn(Option<&AnyObject>) + 'static) {
    let t = ActionTarget::new(mtm(), f);
    unsafe {
        let _: () = msg_send![control, setTarget: &*t];
        let _: () = msg_send![control, setAction: sel!(perform:)];
    }
    retain_with(control, &t);
}

// MARK: - Main thread scheduling

/// スレッド間で受け渡すための箱（中身は受け取った側のスレッドでのみ使うこと）
pub struct SendBox<T>(pub T);
unsafe impl<T> Send for SendBox<T> {}

/// メインスレッドで実行する（どのスレッドからでも呼べる）
pub fn on_main(f: impl FnOnce() + 'static) {
    let b = SendBox(f);
    dispatch2::DispatchQueue::main().exec_async(move || {
        let b = b;
        (b.0)();
    });
}

/// 一定時間後にメインスレッドで実行する（メインスレッドから呼ぶ）
pub fn after(secs: f64, f: impl FnOnce() + 'static) -> Retained<NSTimer> {
    let cell = RefCell::new(Some(f));
    let block = RcBlock::new(move |_t: NonNull<NSTimer>| {
        if let Some(f) = cell.borrow_mut().take() {
            f();
        }
    });
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(secs, false, &block) }
}

pub fn every(secs: f64, f: impl Fn() + 'static) -> Retained<NSTimer> {
    let block = RcBlock::new(move |_t: NonNull<NSTimer>| f());
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(secs, true, &block) }
}

// MARK: - Alerts

pub fn activate_app() {
    let app = NSApplication::sharedApplication(mtm());
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// ボタンを並べたアラートを表示し、押されたボタンの番号（0 始まり）を返す
pub fn alert(message: &str, info: &str, buttons: &[&str]) -> usize {
    let mtm = mtm();
    let a = NSAlert::new(mtm);
    a.setMessageText(&ns(message));
    a.setInformativeText(&ns(info));
    for b in buttons {
        a.addButtonWithTitle(&ns(b));
    }
    activate_app();
    let r = a.runModal();
    (r - NSAlertFirstButtonReturn).max(0) as usize
}

pub fn nslog(msg: &str) {
    eprintln!("ScreenC4: {msg}");
}

pub fn home_dir() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".into())
}

pub fn now_stamp() -> String {
    // "yyyy-MM-dd at HH.mm.ss"（ローカル時刻）
    unsafe extern "C" {
        fn time(t: *mut i64) -> i64;
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    #[repr(C)]
    #[derive(Default)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
        gmtoff: i64,
        zone: usize,
    }
    let mut tm = Tm::default();
    unsafe {
        let t = time(std::ptr::null_mut());
        localtime_r(&t, &mut tm);
    }
    format!(
        "{:04}-{:02}-{:02} at {:02}.{:02}.{:02}",
        tm.year + 1900,
        tm.mon + 1,
        tm.mday,
        tm.hour,
        tm.min,
        tm.sec
    )
}

// MARK: - Panels

define_class!(
    /// キーウィンドウにならないパネル（クリックしても他アプリのフォーカスを奪わない）
    #[unsafe(super(objc2_app_kit::NSPanel, objc2_app_kit::NSWindow, objc2_app_kit::NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4NoKeyPanel"]
    pub struct NoKeyPanel;

    unsafe impl NSObjectProtocol for NoKeyPanel {}

    impl NoKeyPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            false
        }
    }
);

define_class!(
    /// ボーダーレスでもキーウィンドウになれるパネル
    #[unsafe(super(objc2_app_kit::NSPanel, objc2_app_kit::NSWindow, objc2_app_kit::NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4KeyPanel"]
    pub struct KeyPanel;

    unsafe impl NSObjectProtocol for KeyPanel {}

    impl KeyPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

fn init_panel<T: objc2::Message>(
    this: objc2::rc::Allocated<T>,
    frame: CGRect,
    style: objc2_app_kit::NSWindowStyleMask,
) -> Retained<T> {
    unsafe {
        msg_send![this, initWithContentRect: frame, styleMask: style, backing: objc2_app_kit::NSBackingStoreType::Buffered, defer: false]
    }
}

impl NoKeyPanel {
    pub fn new(frame: CGRect, style: objc2_app_kit::NSWindowStyleMask) -> Retained<Self> {
        let p: Retained<Self> = init_panel(Self::alloc(mtm()), frame, style);
        unsafe { p.setReleasedWhenClosed(false) };
        p
    }
}

impl KeyPanel {
    pub fn new(frame: CGRect, style: objc2_app_kit::NSWindowStyleMask) -> Retained<Self> {
        let p: Retained<Self> = init_panel(Self::alloc(mtm()), frame, style);
        unsafe { p.setReleasedWhenClosed(false) };
        p
    }
}

/// CF 型の参照から所有参照を作る
pub fn cf_retain<T: objc2_core_foundation::Type>(r: &T) -> objc2_core_foundation::CFRetained<T> {
    unsafe { objc2_core_foundation::CFRetained::retain(NonNull::from(r)) }
}

pub fn same<T: ?Sized + objc2::Message>(a: &Retained<T>, b: &Retained<T>) -> bool {
    std::ptr::eq(Retained::as_ptr(a), Retained::as_ptr(b))
}
