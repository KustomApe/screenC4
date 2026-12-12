//! ScreenCaptureKit + SCRecordingOutput による画面収録

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;

use block2::RcBlock;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSBezierPath, NSColor, NSResponder, NSScreen, NSStatusWindowLevel, NSView,
    NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_av_foundation::{AVFileTypeQuickTimeMovie, AVVideoCodecTypeH264};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_core_media::CMTime;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCRecordingOutput, SCRecordingOutputConfiguration, SCRecordingOutputDelegate, SCStream,
    SCStreamConfiguration,
};

use crate::capture::{self, CaptureError, Result};
use crate::models::file_url;
use crate::util::{RectExt, after, mtm, on_main, rect, set_line_dash};
use crate::{coordinator, menubar, models, settings};

#[derive(Default)]
struct State {
    recording: bool,
    stream: Option<Retained<SCStream>>,
    output: Option<Retained<SCRecordingOutput>>,
    delegate: Option<Retained<RecordingDelegate>>,
    path: Option<PathBuf>,
    frame_window: Option<Retained<NSWindow>>,
    started_at: Option<Instant>,
    finished: bool,
    on_finish: Option<Box<dyn Fn(PathBuf)>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn is_recording() -> bool {
    STATE.with(|s| s.borrow().recording)
}

pub fn elapsed_secs() -> u64 {
    STATE.with(|s| {
        s.borrow()
            .started_at
            .map(|t| t.elapsed().as_secs())
            .unwrap_or(0)
    })
}

fn cleanup_frame() {
    let w = STATE.with(|s| s.borrow_mut().frame_window.take());
    if let Some(w) = w {
        w.orderOut(None);
    }
}

pub fn start(
    screen: &NSScreen,
    r: Option<CGRect>,
    path: PathBuf,
    on_finish: impl Fn(PathBuf) + 'static,
    done: impl FnOnce(Result<()>) + 'static,
) {
    if is_recording() {
        return done(Ok(()));
    }
    if let Some(r) = r {
        let sf = screen.frame();
        let fw = frame_window(r.offset(sf.min_x(), sf.min_y()), &NSColor::systemRedColor());
        fw.orderFrontRegardless();
        STATE.with(|s| s.borrow_mut().frame_window = Some(fw));
    }
    let screen = screen.retain();
    capture::shareable_content(move |res| {
        let result = (|| -> Result<(Retained<SCStream>, Retained<SCRecordingOutput>, Retained<RecordingDelegate>)> {
            let content = res?;
            let filter = capture::display_filter(&content, &screen)?;
            let config = unsafe { SCStreamConfiguration::new() };
            let scale = screen.backingScaleFactor();
            let even = |v: f64| ((v as usize) / 2 * 2).max(2);
            let sf = screen.frame();
            unsafe {
                if let Some(r) = r {
                    config.setSourceRect(rect(r.min_x(), sf.height() - r.max_y(), r.width(), r.height()));
                    config.setWidth(even(r.width() * scale));
                    config.setHeight(even(r.height() * scale));
                } else {
                    config.setWidth(even(sf.width() * scale));
                    config.setHeight(even(sf.height() * scale));
                }
                config.setMinimumFrameInterval(CMTime::new(1, settings::record_fps()));
                config.setShowsCursor(settings::record_show_cursor());
                config.setQueueDepth(6);
            }
            let rc = unsafe { SCRecordingOutputConfiguration::new() };
            unsafe {
                rc.setOutputURL(&file_url(&path));
                if let Some(t) = AVFileTypeQuickTimeMovie {
                    rc.setOutputFileType(t);
                }
                if let Some(c) = AVVideoCodecTypeH264 {
                    rc.setVideoCodecType(c);
                }
            }
            let stream = unsafe {
                SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &config, None)
            };
            let delegate = RecordingDelegate::new();
            let output = unsafe {
                SCRecordingOutput::initWithConfiguration_delegate(
                    SCRecordingOutput::alloc(),
                    &rc,
                    ProtocolObject::from_ref(&*delegate),
                )
            };
            unsafe { stream.addRecordingOutput_error(&output) }.map_err(|e| CaptureError::from_ns(&e))?;
            Ok((stream, output, delegate))
        })();

        let (stream, output, delegate) = match result {
            Ok(v) => v,
            Err(e) => {
                cleanup_frame();
                return done(Err(e));
            }
        };
        let once = capture::Once::new((done, on_finish, path, stream.clone(), output, delegate));
        let block = RcBlock::new(move |err: *mut NSError| {
            let err = unsafe { Retained::retain(err) }.map(|e| CaptureError::from_ns(&e));
            let Some(v) = once.take() else { return };
            on_main(move || {
                let (done, on_finish, path, stream, output, delegate) = v;
                if let Some(e) = err {
                    cleanup_frame();
                    return done(Err(e));
                }
                STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    s.stream = Some(stream);
                    s.output = Some(output);
                    s.delegate = Some(delegate);
                    s.path = Some(path);
                    s.finished = false;
                    s.recording = true;
                    s.started_at = Some(Instant::now());
                    s.on_finish = Some(Box::new(on_finish));
                });
                menubar::refresh();
                done(Ok(()));
            });
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&block)) };
    });
}

pub fn stop() {
    let stream = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !s.recording {
            return None;
        }
        s.recording = false;
        s.stream.clone()
    });
    let Some(stream) = stream else { return };
    let block = RcBlock::new(move |_err: *mut NSError| {
        on_main(|| {
            cleanup_frame();
            // デリゲートの完了通知が来ない場合のフォールバック
            after(0.8, finish_if_needed);
        });
    });
    unsafe { stream.stopCaptureWithCompletionHandler(Some(&block)) };
}

fn finish_if_needed() {
    let taken = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.finished || s.path.is_none() {
            return None;
        }
        s.finished = true;
        s.recording = false;
        s.stream = None;
        s.output = None;
        s.delegate = None;
        s.started_at = None;
        Some((s.path.take().unwrap(), s.on_finish.take()))
    });
    cleanup_frame();
    menubar::refresh();
    if let Some((path, on_finish)) = taken {
        if path.exists() {
            models::play_shutter();
            if let Some(f) = on_finish {
                f(path);
            }
        }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "SC4RecordingDelegate"]
    struct RecordingDelegate;

    unsafe impl NSObjectProtocol for RecordingDelegate {}

    unsafe impl SCRecordingOutputDelegate for RecordingDelegate {
        #[unsafe(method(recordingOutputDidFinishRecording:))]
        fn did_finish(&self, _o: &SCRecordingOutput) {
            on_main(finish_if_needed);
        }

        #[unsafe(method(recordingOutput:didFailWithError:))]
        fn did_fail(&self, _o: &SCRecordingOutput, error: &NSError) {
            let e = CaptureError::from_ns(error);
            on_main(move || {
                finish_if_needed();
                coordinator::show_error(&e);
            });
        }
    }
);

impl RecordingDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

// MARK: - Frame window

pub struct FrameIvars {
    color: Retained<NSColor>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4FrameView"]
    #[ivars = FrameIvars]
    struct FrameView;

    unsafe impl NSObjectProtocol for FrameView {}

    impl FrameView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: CGRect) {
            let path = NSBezierPath::bezierPathWithRect(self.bounds().inset(2.0, 2.0));
            path.setLineWidth(2.0);
            set_line_dash(&path, &[8.0, 5.0]);
            self.ivars().color.setStroke();
            path.stroke();
        }
    }
);

/// 収録範囲を示す枠（自アプリは収録から除外されるので映らない）
pub fn frame_window(around: CGRect, color: &NSColor) -> Retained<NSWindow> {
    let mtm: MainThreadMarker = mtm();
    let frame = around.inset(-4.0, -4.0);
    let w = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    w.setOpaque(false);
    w.setBackgroundColor(Some(&NSColor::clearColor()));
    w.setHasShadow(false);
    w.setIgnoresMouseEvents(true);
    w.setLevel(NSStatusWindowLevel);
    w.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary,
    );
    unsafe { w.setReleasedWhenClosed(false) };
    let v = FrameView::alloc(mtm).set_ivars(FrameIvars {
        color: color.retain(),
    });
    let v: Retained<FrameView> = unsafe {
        msg_send![super(v), initWithFrame: CGRect::new(CGPoint::new(0.0, 0.0), frame.size)]
    };
    w.setContentView(Some(&v));
    w
}
