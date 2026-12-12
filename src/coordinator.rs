//! すべてのキャプチャ操作の起点

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use objc2_app_kit::{NSScreen, NSWorkspace};
use objc2_core_foundation::{CFRetained, CGFloat, CGRect};
use objc2_core_graphics::{CGImage, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::NSURL;

use crate::capture::{self, CaptureError};
use crate::models::{self, CaptureItem, Screenshot};
use crate::selection::{self, SelectionMode, SelectionResult};
use crate::util::{RectExt, after, alert, display_id, mtm, ns, screen_under_mouse, screen_with_id};
use crate::{editor, gif, ocr, quick_access, recorder, scroll, settings, toast};

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static LAST_AREA: RefCell<Option<(u32, CGRect)>> = const { RefCell::new(None) };
}

/// 操作中フラグ。最後の参照が落ちると解除される
struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.with(|b| b.set(false));
    }
}

fn run(from_menu: bool, op: impl FnOnce(Rc<BusyGuard>) + 'static) {
    if BUSY.with(|b| b.get()) || !ensure_permission() {
        return;
    }
    BUSY.with(|b| b.set(true));
    let guard = Rc::new(BusyGuard);
    if from_menu {
        // メニューが消えるのを待つ
        after(0.25, move || op(guard));
    } else {
        op(guard);
    }
}

// MARK: - Public actions

pub fn capture_area(from_menu: bool) {
    run(from_menu, |g| select(SelectionMode::Screenshot, false, g));
}

pub fn capture_window(from_menu: bool) {
    run(from_menu, |g| select(SelectionMode::Screenshot, true, g));
}

pub fn capture_text(from_menu: bool) {
    run(from_menu, |g| select(SelectionMode::Ocr, false, g));
}

pub fn capture_fullscreen(from_menu: bool) {
    run(from_menu, |g| {
        let screen = screen_under_mouse(mtm());
        capture::shareable_content(move |r| {
            let _g = g;
            let content = match r {
                Ok(c) => c,
                Err(e) => return show_error(&e),
            };
            let s2 = screen.clone();
            capture::capture_display(&screen, &content, move |r| {
                let _g = _g;
                match r {
                    Ok(img) => {
                        let scale = CGImage::width(Some(&img)) as CGFloat / s2.frame().width();
                        deliver(Screenshot::new(img, scale));
                    }
                    Err(e) => show_error(&e),
                }
            });
        });
    });
}

pub fn capture_previous_area(from_menu: bool) {
    let last = LAST_AREA.with(|l| *l.borrow());
    let Some((id, r)) = last else {
        toast::show_with("前回の範囲がありません", "exclamationmark.triangle.fill");
        return;
    };
    let Some(screen) = screen_with_id(mtm(), id) else {
        toast::show_with("前回の範囲がありません", "exclamationmark.triangle.fill");
        return;
    };
    run(from_menu, move |g| {
        capture::shareable_content(move |res| {
            let content = match res {
                Ok(c) => c,
                Err(e) => return show_error(&e),
            };
            let s2 = screen.clone();
            capture::capture_display(&screen, &content, move |res| {
                let _g = g;
                match res {
                    Ok(img) => {
                        if let Some(shot) = capture::crop(&img, &s2, r) {
                            deliver(shot);
                        }
                    }
                    Err(e) => show_error(&e),
                }
            });
        });
    });
}

/// スクロールキャプチャ。実行中にもう一度呼ぶと完了する
pub fn capture_scrolling(from_menu: bool) {
    if scroll::is_running() {
        scroll::finish_current();
        return;
    }
    run(from_menu, |g| select(SelectionMode::Scrolling, false, g));
}

pub fn toggle_recording(from_menu: bool) {
    if recorder::is_recording() {
        recorder::stop();
    } else {
        run(from_menu, |g| select(SelectionMode::Recording, false, g));
    }
}

// MARK: - Flow

fn select(mode: SelectionMode, window_mode: bool, guard: Rc<BusyGuard>) {
    capture::shareable_content(move |res| {
        let content = match res {
            Ok(c) => c,
            Err(e) => return show_error(&e),
        };
        let pickable = if mode == SelectionMode::Screenshot {
            capture::pickable_windows(&content)
        } else {
            vec![]
        };
        let present = move |frozen: HashMap<u32, CFRetained<CGImage>>| {
            let frozen = Rc::new(frozen);
            let f2 = frozen.clone();
            selection::run(mode, frozen, pickable, window_mode, move |result| {
                if let Some(result) = result {
                    handle_selection(mode, result, &f2, guard);
                }
            });
        };
        if mode == SelectionMode::Recording {
            present(HashMap::new());
        } else {
            // 画面をフリーズして選択させる（CleanShot と同じ方式）
            capture::capture_all_displays(content, move |r| match r {
                Ok(frozen) => present(frozen),
                Err(e) => show_error(&e),
            });
        }
    });
}

fn handle_selection(
    mode: SelectionMode,
    result: SelectionResult,
    frozen: &HashMap<u32, CFRetained<CGImage>>,
    guard: Rc<BusyGuard>,
) {
    use SelectionMode::{Ocr, Recording, Scrolling};
    match (mode, result) {
        (Recording, SelectionResult::Area { screen, rect }) => {
            start_recording(&screen, Some(rect), guard)
        }
        (Recording, SelectionResult::Fullscreen { screen }) => {
            start_recording(&screen, None, guard)
        }
        (Recording | Scrolling, SelectionResult::Window(_))
        | (Scrolling, SelectionResult::Fullscreen { .. }) => {}
        (Scrolling, SelectionResult::Area { screen, rect }) => {
            scroll::run(&screen, rect, move |r| {
                let _g = guard;
                match r {
                    Ok(Some(shot)) => deliver(shot),
                    Ok(None) => {}
                    Err(e) => show_error(&e),
                }
            });
        }
        (_, SelectionResult::Area { screen, rect }) => {
            let Some(full) = frozen.get(&display_id(&screen)) else {
                return;
            };
            let Some(shot) = capture::crop(full, &screen, rect) else {
                return;
            };
            LAST_AREA.with(|l| *l.borrow_mut() = Some((display_id(&screen), rect)));
            if mode == Ocr {
                recognize(shot, guard);
            } else {
                deliver(shot);
            }
        }
        (_, SelectionResult::Fullscreen { screen }) => {
            let Some(full) = frozen.get(&display_id(&screen)) else {
                return;
            };
            let scale = CGImage::width(Some(full)) as CGFloat / screen.frame().width();
            let shot = Screenshot::new(full.clone(), scale);
            if mode == Ocr {
                recognize(shot, guard);
            } else {
                deliver(shot);
            }
        }
        (_, SelectionResult::Window(w)) => {
            capture::capture_window(&w.window, move |r| {
                let _g = guard;
                match r {
                    Ok(shot) => deliver(shot),
                    Err(e) => show_error(&e),
                }
            });
        }
    }
}

fn recognize(shot: Rc<Screenshot>, guard: Rc<BusyGuard>) {
    ocr::recognize(&shot.image, move |r| {
        let _g = guard;
        match r {
            Ok(text) if text.trim().is_empty() => {
                toast::show_with("テキストが見つかりませんでした", "text.magnifyingglass")
            }
            Ok(text) => {
                models::copy_text(&text);
                models::play_shutter();
                let preview = text.replace('\n', " ");
                let short: String = if preview.chars().count() > 30 {
                    preview.chars().take(30).collect::<String>() + "…"
                } else {
                    preview
                };
                toast::show_with(
                    &format!("テキストをコピーしました：{short}"),
                    "doc.on.clipboard.fill",
                );
            }
            Err(e) => show_error(&CaptureError::msg(&e)),
        }
    });
}

fn start_recording(screen: &NSScreen, r: Option<CGRect>, guard: Rc<BusyGuard>) {
    let on_finish = |path: PathBuf| {
        if settings::record_format() == "gif" {
            convert_to_gif(path, true);
        } else {
            quick_access::show(CaptureItem::Video(path));
        }
    };
    recorder::start(
        screen,
        r,
        models::new_recording_path(),
        on_finish,
        move |res| {
            let _g = guard;
            if let Err(e) = res {
                show_error(&e);
            }
        },
    );
}

/// 動画を GIF に変換してクイックアクセスに表示する
pub fn convert_to_gif(path: PathBuf, delete_original: bool) {
    toast::show_with("GIF を書き出し中…", "hourglass");
    let fps = settings::gif_fps();
    let max_width = settings::gif_max_width();
    gif::export(path.clone(), fps, max_width, move |r| match r {
        Ok(gif) => {
            if delete_original {
                let _ = std::fs::remove_file(&path);
            }
            let name = gif
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            toast::show_with(&format!("GIF を書き出しました：{name}"), "photo.stack.fill");
            quick_access::show(CaptureItem::Video(gif));
        }
        Err(e) => {
            if delete_original {
                quick_access::show(CaptureItem::Video(path));
            }
            show_error(&CaptureError::msg(&e));
        }
    });
}

pub fn deliver(shot: Rc<Screenshot>) {
    models::play_shutter();
    if settings::copy_to_clipboard() {
        models::copy_image(&shot.image, shot.scale);
    }
    if settings::auto_save() {
        if let Err(e) = models::save_shot(&shot) {
            show_error(&CaptureError::msg(&e));
        }
    }
    if settings::show_quick_access() {
        quick_access::show(CaptureItem::Image(shot));
    } else if !settings::copy_to_clipboard() && !settings::auto_save() {
        editor::open(shot);
    } else {
        toast::show(if settings::auto_save() {
            "スクリーンショットを保存しました"
        } else {
            "スクリーンショットをコピーしました"
        });
    }
}

// MARK: - Permission / errors

fn ensure_permission() -> bool {
    if CGPreflightScreenCaptureAccess() {
        return true;
    }
    CGRequestScreenCaptureAccess();
    let r = alert(
        "画面収録の権限が必要です",
        "システム設定 › プライバシーとセキュリティ › 画面収録とシステムオーディオ録音 で ScreenC4 を許可し、アプリを再起動してください。",
        &["システム設定を開く", "キャンセル"],
    );
    if r == 0 {
        if let Some(url) = NSURL::URLWithString(&ns(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        )) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }
    false
}

pub fn show_error(e: &CaptureError) {
    if e.user_declined {
        ensure_permission();
        return;
    }
    alert("キャプチャに失敗しました", &e.message, &["OK"]);
}
