//! スクロールキャプチャ: 選択範囲を連続撮影し、ユーザーのスクロールに合わせて縦につなぎ合わせる

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::NSAppearanceCustomization;
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameVibrantDark, NSAutoresizingMaskOptions, NSBezelStyle, NSButton,
    NSColor, NSFont, NSFontWeightMedium, NSFontWeightRegular, NSImageView, NSScreen, NSStackView,
    NSStackViewDistribution, NSStatusWindowLevel, NSTextField, NSUserInterfaceLayoutOrientation,
    NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSEdgeInsets};
use objc2_screen_capture_kit::{SCCaptureResolutionType, SCContentFilter, SCStreamConfiguration};

use crate::capture::{self, Result};
use crate::models::{Screenshot, image_from_rgba, rgba};
use crate::recorder::frame_window;
use crate::stitcher::{Status, Stitcher};
use crate::util::{
    NoKeyPanel, RectExt, SendBox, after, mtm, ns, on_main, rect, set_action, symbol,
};

struct Session {
    finished: Cell<bool>,
    cancelled: Cell<bool>,
    frame_window: Retained<NSWindow>,
    panel: Retained<NoKeyPanel>,
    label: Retained<NSTextField>,
    size_label: Retained<NSTextField>,
    stitcher: Arc<Mutex<Stitcher>>,
    scale: f64,
    on_done: RefCell<Option<Box<dyn FnOnce(Result<Option<Rc<Screenshot>>>)>>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Session>>> = const { RefCell::new(None) };
}

pub fn is_running() -> bool {
    CURRENT.with(|c| c.borrow().is_some())
}

pub fn finish_current() {
    CURRENT.with(|c| {
        if let Some(s) = c.borrow().as_ref() {
            s.finished.set(true);
        }
    });
}

fn cancel_current() {
    CURRENT.with(|c| {
        if let Some(s) = c.borrow().as_ref() {
            s.cancelled.set(true);
            s.finished.set(true);
        }
    });
}

pub fn run(
    screen: &NSScreen,
    r: CGRect,
    on_done: impl FnOnce(Result<Option<Rc<Screenshot>>>) + 'static,
) {
    let sf = screen.frame();
    let global = r.offset(sf.min_x(), sf.min_y());
    let fw = frame_window(global, &NSColor::systemBlueColor());
    fw.orderFrontRegardless();
    let (panel, label, size_label) = make_panel();
    place(&panel, global, screen);
    panel.orderFrontRegardless();

    let session = Rc::new(Session {
        finished: Cell::new(false),
        cancelled: Cell::new(false),
        frame_window: fw,
        panel,
        label,
        size_label,
        stitcher: Arc::new(Mutex::new(Stitcher::new())),
        scale: screen.backingScaleFactor(),
        on_done: RefCell::new(Some(Box::new(on_done))),
    });
    CURRENT.with(|c| *c.borrow_mut() = Some(session.clone()));

    // 自分のウィンドウ（枠・パネル）を表示してから取得すると確実に除外できる
    let screen = screen.retain();
    capture::shareable_content(move |res| {
        let setup = (|| -> Result<(Retained<SCContentFilter>, Retained<SCStreamConfiguration>)> {
            let content = res?;
            let filter = capture::display_filter(&content, &screen)?;
            let config = unsafe { SCStreamConfiguration::new() };
            let scale = screen.backingScaleFactor();
            let sf = screen.frame();
            unsafe {
                config.setSourceRect(rect(
                    r.min_x(),
                    sf.height() - r.max_y(),
                    r.width(),
                    r.height(),
                ));
                config.setWidth((r.width() * scale) as usize);
                config.setHeight((r.height() * scale) as usize);
                config.setShowsCursor(false);
                config.setCaptureResolution(SCCaptureResolutionType::Best);
            }
            Ok((filter, config))
        })();
        match setup {
            Ok((filter, config)) => {
                after(0.15, move || tick(session, filter, config));
            }
            Err(e) => end(&session, Err(e)),
        }
    });
}

fn tick(
    session: Rc<Session>,
    filter: Retained<SCContentFilter>,
    config: Retained<SCStreamConfiguration>,
) {
    if session.finished.get() {
        return complete(session);
    }
    let (f2, c2) = (filter.clone(), config.clone());
    capture::capture_image(&filter, &config, move |res| {
        let img = match res {
            Ok(i) => i,
            Err(e) => return end(&session, Err(e)),
        };
        // 重なり検出は重いのでバックグラウンドで
        let stitcher = session.stitcher.clone();
        let boxed = SendBox(img);
        let handle = SendBox((session, f2, c2));
        std::thread::spawn(move || {
            let boxed = boxed;
            let img: CFRetained<CGImage> = boxed.0;
            let w = CGImage::width(Some(&img));
            let h = CGImage::height(Some(&img));
            let status = match rgba(&img) {
                Some(px) => stitcher.lock().unwrap().add(px, w, h),
                None => stitcher.lock().unwrap().status(false),
            };
            on_main(move || {
                let handle = handle;
                let (session, f, c) = handle.0;
                update_panel(&session, status);
                if status.is_full {
                    session.finished.set(true);
                }
                if session.finished.get() {
                    complete(session);
                } else {
                    after(0.1, move || tick(session, f, c));
                }
            });
        });
    });
}

fn complete(session: Rc<Session>) {
    if session.cancelled.get() {
        return end(&session, Ok(None));
    }
    let stitcher = std::mem::take(&mut *session.stitcher.lock().unwrap());
    let shot = stitcher
        .into_result()
        .and_then(|(px, w, h)| image_from_rgba(px, w, h))
        .map(|img| Screenshot::new(img, session.scale));
    end(&session, Ok(shot));
}

fn end(session: &Rc<Session>, result: Result<Option<Rc<Screenshot>>>) {
    CURRENT.with(|c| *c.borrow_mut() = None);
    session.frame_window.orderOut(None);
    session.panel.orderOut(None);
    if let Some(cb) = session.on_done.borrow_mut().take() {
        cb(result);
    }
}

fn update_panel(s: &Session, status: Status) {
    let h = (status.height as f64 / s.scale) as i64;
    s.size_label
        .setStringValue(&ns(&format!("高さ {h} pt・{} コマ", status.frames)));
    s.label.setStringValue(&ns(if status.is_full {
        "最大の長さに達しました"
    } else if status.lost_track {
        "⚠️ 追従できません。少し戻してゆっくりスクロールしてください"
    } else {
        "範囲内をゆっくり下へスクロールしてください"
    }));
}

/// 進行状況と「完了」「キャンセル」ボタンを出す小さなパネル
fn make_panel() -> (
    Retained<NoKeyPanel>,
    Retained<NSTextField>,
    Retained<NSTextField>,
) {
    let mtm = mtm();
    let (w, h) = (460.0, 48.0);
    let panel = NoKeyPanel::new(
        rect(0.0, 0.0, w, h),
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
    );
    panel.setLevel(NSStatusWindowLevel);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setHidesOnDeactivate(false);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    panel.setAppearance(
        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameVibrantDark }).as_deref(),
    );

    let label =
        NSTextField::labelWithString(&ns("範囲内をゆっくり下へスクロールしてください"), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
        NSFontWeightMedium
    })));
    label.setTextColor(Some(&NSColor::whiteColor()));
    let size_label = NSTextField::labelWithString(&ns(""), mtm);
    size_label.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
        11.0,
        unsafe { NSFontWeightRegular },
    )));
    size_label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let texts_views: [&NSView; 2] = [&label, &size_label];
    let texts = NSStackView::stackViewWithViews(&NSArray::from_slice(&texts_views), mtm);
    texts.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    texts.setAlignment(objc2_app_kit::NSLayoutAttribute::Leading);
    texts.setSpacing(1.0);

    let cancel =
        unsafe { NSButton::buttonWithTitle_target_action(&ns("キャンセル"), None, None, mtm) };
    cancel.setBezelStyle(NSBezelStyle::Push);
    set_action(&cancel, |_| cancel_current());
    let done = unsafe { NSButton::buttonWithTitle_target_action(&ns("完了"), None, None, mtm) };
    done.setBezelStyle(NSBezelStyle::Push);
    done.setBezelColor(Some(&NSColor::controlAccentColor()));
    set_action(&done, |_| finish_current());
    let spacer = NSView::new(mtm);
    spacer.setContentHuggingPriority_forOrientation(
        1.0,
        objc2_app_kit::NSLayoutConstraintOrientation::Horizontal,
    );

    let icon = NSImageView::new(mtm);
    if let Some(img) = symbol("arrow.down.doc") {
        icon.setImage(Some(&img));
    }
    icon.setContentTintColor(Some(&NSColor::whiteColor()));
    let views: [&NSView; 5] = [&icon, &texts, &spacer, &cancel, &done];
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(&views), mtm);
    stack.setSpacing(10.0);
    stack.setDistribution(NSStackViewDistribution::Fill);
    stack.setEdgeInsets(NSEdgeInsets {
        top: 8.0,
        left: 14.0,
        bottom: 8.0,
        right: 10.0,
    });
    stack.setFrame(rect(0.0, 0.0, w, h));
    stack.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );

    let effect = NSVisualEffectView::new(mtm);
    effect.setMaterial(NSVisualEffectMaterial::HUDWindow);
    effect.setState(NSVisualEffectState::Active);
    effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    effect.setWantsLayer(true);
    if let Some(layer) = effect.layer() {
        layer.setCornerRadius(12.0);
        layer.setMasksToBounds(true);
    }
    effect.setFrame(rect(0.0, 0.0, w, h));
    effect.addSubview(&stack);
    panel.setContentView(Some(&effect));
    (panel, label, size_label)
}

/// 撮影範囲に重ならない位置（下 → 上 → 範囲内下端）に置く
fn place(panel: &NoKeyPanel, r: CGRect, screen: &NSScreen) {
    let vf = screen.visibleFrame();
    let size = panel.frame().size;
    let x = (r.mid_x() - size.width / 2.0).clamp(
        vf.min_x() + 8.0,
        (vf.max_x() - size.width - 8.0).max(vf.min_x() + 8.0),
    );
    let mut y = r.min_y() - size.height - 14.0;
    if y < vf.min_y() + 8.0 {
        y = r.max_y() + 14.0;
    }
    if y + size.height > vf.max_y() - 8.0 {
        y = r.min_y() + 14.0;
    }
    panel.setFrameOrigin(CGPoint::new(x, y));
}
