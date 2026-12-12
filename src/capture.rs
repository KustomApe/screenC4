//! ScreenCaptureKit によるスクリーンショット

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CFRetained, CGFloat, CGRect};
use objc2_core_graphics::{CGImage, CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCDisplay, SCRunningApplication, SCScreenshotManager,
    SCShareableContent, SCStreamConfiguration, SCWindow,
};

use crate::models::{Screenshot, bridge, crop as crop_image};
use crate::util::{RectExt, display_id, mtm, ns, on_main, rect, screens};

#[derive(Debug, Clone)]
pub struct CaptureError {
    pub message: String,
    pub user_declined: bool,
}

impl CaptureError {
    pub fn msg(m: &str) -> Self {
        Self {
            message: m.to_string(),
            user_declined: false,
        }
    }

    pub fn from_ns(e: &NSError) -> Self {
        let domain = e.domain().to_string();
        let user_declined = domain.contains("SCStreamErrorDomain") && e.code() == -3801;
        Self {
            message: e.localizedDescription().to_string(),
            user_declined,
        }
    }

    pub fn display_not_found() -> Self {
        Self::msg("対象のディスプレイが見つかりませんでした")
    }
}

pub type Result<T> = std::result::Result<T, CaptureError>;

/// 1 回だけ呼ばれるコールバックを Fn ブロックに包むための箱
pub struct Once<F>(RefCell<Option<F>>);
impl<F> Once<F> {
    pub fn new(f: F) -> Self {
        Self(RefCell::new(Some(f)))
    }
    pub fn take(&self) -> Option<F> {
        self.0.borrow_mut().take()
    }
}

pub fn shareable_content(cb: impl FnOnce(Result<Retained<SCShareableContent>>) + 'static) {
    let once = Once::new(cb);
    let block = RcBlock::new(move |content: *mut SCShareableContent, err: *mut NSError| {
        let result = match (unsafe { Retained::retain(content) }, unsafe {
            Retained::retain(err)
        }) {
            (Some(c), _) => Ok(c),
            (None, Some(e)) => Err(CaptureError::from_ns(&e)),
            (None, None) => Err(CaptureError::msg("画面の情報を取得できませんでした")),
        };
        if let Some(f) = once.take() {
            on_main(move || f(result));
        }
    });
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            false, true, &block,
        );
    }
}

pub fn own_apps(content: &SCShareableContent) -> Retained<NSArray<SCRunningApplication>> {
    let pid = std::process::id() as i32;
    let apps: Vec<Retained<SCRunningApplication>> = unsafe { content.applications() }
        .iter()
        .filter(|a| unsafe { a.processID() } == pid)
        .collect();
    NSArray::from_retained_slice(&apps)
}

pub fn find_display(content: &SCShareableContent, id: u32) -> Option<Retained<SCDisplay>> {
    unsafe { content.displays() }
        .iter()
        .find(|d| unsafe { d.displayID() } == id)
}

/// 自アプリを除いたディスプレイ全体のフィルタ
pub fn display_filter(
    content: &SCShareableContent,
    screen: &NSScreen,
) -> Result<Retained<SCContentFilter>> {
    let display =
        find_display(content, display_id(screen)).ok_or_else(CaptureError::display_not_found)?;
    let empty: Retained<NSArray<SCWindow>> = NSArray::new();
    Ok(unsafe {
        SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
            SCContentFilter::alloc(),
            &display,
            &own_apps(content),
            &empty,
        )
    })
}

pub fn capture_image(
    filter: &SCContentFilter,
    config: &SCStreamConfiguration,
    cb: impl FnOnce(Result<CFRetained<CGImage>>) + 'static,
) {
    let once = Once::new(cb);
    let block = RcBlock::new(move |img: *mut CGImage, err: *mut NSError| {
        let result = match (NonNull::new(img), unsafe { Retained::retain(err) }) {
            (Some(i), _) => Ok(unsafe { CFRetained::retain(i) }),
            (None, Some(e)) => Err(CaptureError::from_ns(&e)),
            (None, None) => Err(CaptureError::msg("画面をキャプチャできませんでした")),
        };
        if let Some(f) = once.take() {
            on_main(move || f(result));
        }
    });
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            filter,
            config,
            Some(&block),
        );
    }
}

/// ディスプレイ全体を（自アプリのウィンドウを除いて）キャプチャ
pub fn capture_display(
    screen: &NSScreen,
    content: &SCShareableContent,
    cb: impl FnOnce(Result<CFRetained<CGImage>>) + 'static,
) {
    let filter = match display_filter(content, screen) {
        Ok(f) => f,
        Err(e) => return cb(Err(e)),
    };
    let config = unsafe { SCStreamConfiguration::new() };
    let scale = screen.backingScaleFactor();
    let f = screen.frame();
    unsafe {
        config.setWidth((f.width() * scale) as usize);
        config.setHeight((f.height() * scale) as usize);
        config.setShowsCursor(false);
        config.setCaptureResolution(SCCaptureResolutionType::Best);
    }
    capture_image(&filter, &config, cb);
}

/// すべてのディスプレイを順にキャプチャする（画面フリーズ用）
pub fn capture_all_displays(
    content: Retained<SCShareableContent>,
    cb: impl FnOnce(Result<HashMap<u32, CFRetained<CGImage>>>) + 'static,
) {
    fn step(
        mut rest: Vec<Retained<NSScreen>>,
        content: Retained<SCShareableContent>,
        mut acc: HashMap<u32, CFRetained<CGImage>>,
        cb: Box<dyn FnOnce(Result<HashMap<u32, CFRetained<CGImage>>>)>,
    ) {
        let Some(screen) = rest.pop() else {
            return cb(Ok(acc));
        };
        let c2 = content.clone();
        let id = display_id(&screen);
        capture_display(&screen, &content, move |r| match r {
            Ok(img) => {
                acc.insert(id, img);
                step(rest, c2, acc, cb);
            }
            Err(e) => cb(Err(e)),
        });
    }
    step(screens(mtm()), content, HashMap::new(), Box::new(cb));
}

pub fn capture_window(window: &SCWindow, cb: impl FnOnce(Result<Rc<Screenshot>>) + 'static) {
    let filter = unsafe {
        SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), window)
    };
    let config = unsafe { SCStreamConfiguration::new() };
    let scale = unsafe { filter.pointPixelScale() } as CGFloat;
    let r = unsafe { filter.contentRect() };
    unsafe {
        config.setWidth((r.width() * scale) as usize);
        config.setHeight((r.height() * scale) as usize);
        config.setShowsCursor(false);
        config.setCaptureResolution(SCCaptureResolutionType::Best);
        config.setIgnoreShadowsSingleWindow(!crate::settings::window_shadow());
    }
    capture_image(&filter, &config, move |r| {
        cb(r.map(|img| Screenshot::new(img, scale)))
    });
}

#[derive(Clone)]
pub struct PickableWindow {
    pub window: Retained<SCWindow>,
    /// AppKit のグローバル座標（左下原点）
    pub global_frame: CGRect,
}

impl PickableWindow {
    pub fn id(&self) -> u32 {
        unsafe { self.window.windowID() }
    }

    pub fn title(&self) -> String {
        let app = unsafe { self.window.owningApplication() }
            .map(|a| unsafe { a.applicationName() }.to_string())
            .unwrap_or_default();
        let t = unsafe { self.window.title() }
            .map(|t| t.to_string())
            .unwrap_or_default();
        match (t.is_empty(), app.is_empty()) {
            (true, _) => app,
            (false, true) => t,
            (false, false) => format!("{app} — {t}"),
        }
    }
}

/// 選択可能なウィンドウを前面から順に並べて返す
pub fn pickable_windows(content: &SCShareableContent) -> Vec<PickableWindow> {
    let pid = std::process::id() as i32;
    let mut rank: HashMap<u32, usize> = HashMap::new();
    if let Some(info) = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    ) {
        let arr: &NSArray<NSDictionary<NSString, AnyObject>> = bridge(&*info);
        let key = ns("kCGWindowNumber");
        for (i, w) in arr.iter().enumerate() {
            if let Some(n) = w
                .objectForKey(&key)
                .and_then(|o| o.downcast::<NSNumber>().ok())
            {
                rank.insert(n.unsignedIntValue(), i);
            }
        }
    }
    let primary_height = screens(mtm())
        .first()
        .map(|s| s.frame().height())
        .unwrap_or(0.0);
    let mut list: Vec<PickableWindow> = unsafe { content.windows() }
        .iter()
        .filter(|w| unsafe {
            let f = w.frame();
            w.isOnScreen()
                && w.windowLayer() == 0
                && w.owningApplication().is_some_and(|a| a.processID() != pid)
                && f.width() > 40.0
                && f.height() > 40.0
        })
        .map(|w| {
            let f = unsafe { w.frame() }; // CoreGraphics 座標（左上原点）
            PickableWindow {
                global_frame: rect(f.min_x(), primary_height - f.max_y(), f.width(), f.height()),
                window: w,
            }
        })
        .collect();
    list.sort_by_key(|w| rank.get(&w.id()).copied().unwrap_or(usize::MAX));
    list
}

/// スクリーン内ローカル座標（左下原点, pt）で指定した範囲を切り出す
pub fn crop(full: &CGImage, screen: &NSScreen, r: CGRect) -> Option<Rc<Screenshot>> {
    let frame = screen.frame();
    let scale = CGImage::width(Some(full)) as CGFloat / frame.width();
    let px = rect(
        r.min_x() * scale,
        (frame.height() - r.max_y()) * scale,
        r.width() * scale,
        r.height() * scale,
    )
    .integral();
    crop_image(full, px).map(|img| Screenshot::new(img, scale))
}
