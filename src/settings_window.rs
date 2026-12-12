//! 設定ウィンドウ（AppKit で構築）

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSButton, NSColor, NSControlSize, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSEventMask, NSEventModifierFlags, NSFont, NSFontWeightSemibold, NSLayoutAttribute,
    NSLayoutConstraintOrientation, NSLineBreakMode, NSModalResponseOK, NSOpenPanel, NSPopUpButton,
    NSStackView, NSSwitch, NSTextField, NSUserInterfaceLayoutOrientation, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSEdgeInsets};

use crate::hotkeys::{self, HotKeyAction, Shortcut};
use crate::settings::{self, key};
use crate::util::{activate_app, home_dir, mtm, ns, rect, set_action, symbol};

const ROW_W: f64 = 460.0;

struct Recorder {
    action: HotKeyAction,
    button: Retained<NSButton>,
    clear: Retained<NSButton>,
}

#[derive(Default)]
struct State {
    window: Option<Retained<NSWindow>>,
    recorders: Vec<Recorder>,
    recording: Option<HotKeyAction>,
    monitor: Option<Retained<AnyObject>>,
    folder_label: Option<Retained<NSTextField>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn show() {
    stop_recording();
    let visible = STATE.with(|s| s.borrow().window.as_ref().is_some_and(|w| w.isVisible()));
    if !visible {
        build();
    }
    activate_app();
    if let Some(w) = STATE.with(|s| s.borrow().window.clone()) {
        w.makeKeyAndOrderFront(None);
    }
}

fn label(text: &str) -> Retained<NSTextField> {
    NSTextField::labelWithString(&ns(text), mtm())
}

fn caption(text: &str) -> Retained<NSView> {
    let l = NSTextField::wrappingLabelWithString(&ns(text), mtm());
    l.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    l.setTextColor(Some(&NSColor::secondaryLabelColor()));
    l.setPreferredMaxLayoutWidth(ROW_W);
    l.into_super().into_super()
}

fn header(text: &str) -> Retained<NSView> {
    let l = label(text);
    l.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
        NSFontWeightSemibold
    })));
    l.into_super().into_super()
}

fn row(title: &str, controls: Vec<Retained<NSView>>) -> Retained<NSView> {
    let mtm = mtm();
    let spacer = NSView::new(mtm);
    spacer.setContentHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Horizontal);
    let mut views: Vec<Retained<NSView>> = vec![label(title).into_super().into_super(), spacer];
    views.extend(controls);
    let stack = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&views), mtm);
    stack.setSpacing(8.0);
    stack.setTranslatesAutoresizingMaskIntoConstraints(false);
    stack
        .widthAnchor()
        .constraintEqualToConstant(ROW_W)
        .setActive(true);
    stack.into_super()
}

fn toggle(title: &str, k: &'static str) -> Retained<NSView> {
    let sw = NSSwitch::new(mtm());
    sw.setControlSize(NSControlSize::Small);
    sw.setState(if settings::get_bool(k) {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    let s2 = sw.clone();
    set_action(&sw, move |_| {
        settings::set_bool(k, s2.state() == NSControlStateValueOn)
    });
    row(title, vec![sw.into_super().into_super()])
}

/// 選択肢から選ぶポップアップ。`current` に一致する項目を選択状態にする
fn picker<T: PartialEq + Copy + 'static>(
    title: &str,
    options: &[(&str, T)],
    current: T,
    on_change: impl Fn(T) + 'static,
) -> Retained<NSView> {
    let mtm = mtm();
    let p = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        rect(0.0, 0.0, 160.0, 26.0),
        false,
    );
    for (t, _) in options {
        p.addItemWithTitle(&ns(t));
    }
    if let Some(i) = options.iter().position(|(_, v)| *v == current) {
        p.selectItemAtIndex(i as isize);
    }
    let values: Vec<T> = options.iter().map(|(_, v)| *v).collect();
    let p2 = p.clone();
    set_action(&p, move |_| {
        if let Some(v) = values.get(p2.indexOfSelectedItem().max(0) as usize) {
            on_change(*v);
        }
    });
    row(title, vec![p.into_super().into_super().into_super()])
}

fn display_dir() -> String {
    let d = settings::save_directory();
    let home = home_dir();
    match d.strip_prefix(&home) {
        Some(rest) => format!("~{rest}"),
        None => d,
    }
}

fn folder_row() -> Retained<NSView> {
    let mtm = mtm();
    let path = label(&display_dir());
    path.setTextColor(Some(&NSColor::secondaryLabelColor()));
    path.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
    path.setContentCompressionResistancePriority_forOrientation(
        250.0,
        NSLayoutConstraintOrientation::Horizontal,
    );
    let change =
        unsafe { NSButton::buttonWithTitle_target_action(&ns("変更…"), None, None, mtm) };
    set_action(&change, |_| choose_folder());
    STATE.with(|s| s.borrow_mut().folder_label = Some(path.clone()));
    row(
        "保存先",
        vec![
            path.into_super().into_super(),
            change.into_super().into_super(),
        ],
    )
}

fn choose_folder() {
    let mtm = mtm();
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setCanCreateDirectories(true);
    panel.setDirectoryURL(Some(&crate::models::file_url(std::path::Path::new(
        &settings::save_directory(),
    ))));
    if panel.runModal() == NSModalResponseOK {
        if let Some(p) = panel.URL().and_then(|u| u.path()) {
            settings::set_save_directory(&p.to_string());
            if let Some(l) = STATE.with(|s| s.borrow().folder_label.clone()) {
                l.setStringValue(&ns(&display_dir()));
            }
        }
    }
}

fn shortcut_row(action: HotKeyAction) -> Retained<NSView> {
    let mtm = mtm();
    let button = unsafe { NSButton::buttonWithTitle_target_action(&ns(""), None, None, mtm) };
    button.setTranslatesAutoresizingMaskIntoConstraints(false);
    button
        .widthAnchor()
        .constraintGreaterThanOrEqualToConstant(120.0)
        .setActive(true);
    set_action(&button, move |_| {
        if STATE.with(|s| s.borrow().recording) == Some(action) {
            stop_recording();
        } else {
            start_recording(action);
        }
    });
    let clear = NSButton::new(mtm);
    if let Some(img) = symbol("xmark.circle.fill") {
        clear.setImage(Some(&img));
    }
    clear.setTitle(&ns(""));
    clear.setBordered(false);
    clear.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    clear.setToolTip(Some(&ns("ショートカットを解除")));
    set_action(&clear, move |_| apply(action, None));
    STATE.with(|s| {
        s.borrow_mut().recorders.push(Recorder {
            action,
            button: button.clone(),
            clear: clear.clone(),
        })
    });
    row(
        action.title(),
        vec![
            button.into_super().into_super(),
            clear.into_super().into_super(),
        ],
    )
}

fn refresh_recorders() {
    let (recording, recs): (
        Option<HotKeyAction>,
        Vec<(HotKeyAction, Retained<NSButton>, Retained<NSButton>)>,
    ) = STATE.with(|s| {
        let s = s.borrow();
        (
            s.recording,
            s.recorders
                .iter()
                .map(|r| (r.action, r.button.clone(), r.clear.clone()))
                .collect(),
        )
    });
    for (action, button, clear) in recs {
        let shortcut = hotkeys::shortcut_for(action);
        let is_rec = recording == Some(action);
        let title = if is_rec {
            "キーを入力…".to_string()
        } else {
            shortcut
                .map(|s| s.display_string())
                .unwrap_or_else(|| "なし".into())
        };
        button.setTitle(&ns(&title));
        button.setContentTintColor(
            if is_rec {
                Some(NSColor::controlAccentColor())
            } else {
                None
            }
            .as_deref(),
        );
        let show_clear = shortcut.is_some() && !is_rec;
        clear.setHidden(!show_clear);
    }
}

fn start_recording(action: HotKeyAction) {
    stop_recording();
    // 登録済みのホットキーは入力を横取りするので、入力中は一旦解除する
    hotkeys::unregister_all();
    let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        handle_key(action, unsafe { event.as_ref() });
        std::ptr::null_mut()
    });
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
    };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.recording = Some(action);
        s.monitor = monitor;
    });
    refresh_recorders();
}

fn handle_key(action: HotKeyAction, event: &NSEvent) {
    let code = event.keyCode();
    match code {
        hotkeys::vk::ESCAPE => return stop_recording(),
        hotkeys::vk::DELETE | hotkeys::vk::FORWARD_DELETE => return apply(action, None),
        _ => {}
    }
    let mods = event.modifierFlags()
        & (NSEventModifierFlags::Command
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Shift);
    let has_main = !(mods
        & (NSEventModifierFlags::Command
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Control))
        .is_empty();
    if !has_main && !hotkeys::is_function_key(code) {
        // ⌘ ⌥ ⌃ のいずれかが必要（F キーは単独可）
        objc2_app_kit::NSBeep();
        return;
    }
    apply(action, Some(Shortcut::from_cocoa(code, mods)));
}

fn apply(action: HotKeyAction, s: Option<Shortcut>) {
    hotkeys::set_shortcut(s, action);
    stop_recording();
}

fn stop_recording() {
    let monitor = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let was = s.recording.take().is_some();
        (s.monitor.take(), was)
    });
    if let Some(m) = monitor.0 {
        unsafe { NSEvent::removeMonitor(&m) };
    }
    if monitor.1 {
        hotkeys::register_all();
    }
    refresh_recorders();
}

fn build() {
    let mtm = mtm();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.recorders.clear();
    });

    let mut views: Vec<Retained<NSView>> = vec![];
    let mut headers: Vec<usize> = vec![];
    let mut section = |views: &mut Vec<Retained<NSView>>, title: &str| {
        headers.push(views.len());
        views.push(header(title));
    };
    section(&mut views, "キャプチャ後の動作");
    views.push(toggle(
        "クイックアクセスオーバーレイを表示",
        key::SHOW_QUICK_ACCESS,
    ));
    views.push(toggle("クリップボードにコピー", key::COPY_TO_CLIPBOARD));
    views.push(toggle("自動的に保存", key::AUTO_SAVE));
    views.push(toggle("シャッター音を鳴らす", key::PLAY_SOUND));
    views.push(picker(
        "オーバーレイを自動で閉じる",
        &[
            ("5 秒後", 5),
            ("15 秒後", 15),
            ("30 秒後", 30),
            ("閉じない", 0),
        ],
        settings::quick_access_timeout().round() as i64,
        |v| settings::set_f64(key::QUICK_ACCESS_TIMEOUT, v as f64),
    ));

    section(&mut views, "保存");
    views.push(folder_row());
    views.push(picker(
        "画像形式",
        &[("PNG", "png"), ("JPEG", "jpg")],
        if settings::image_format() == "jpg" {
            "jpg"
        } else {
            "png"
        },
        |v| settings::set_string(key::IMAGE_FORMAT, v),
    ));
    views.push(toggle(
        "ウィンドウキャプチャに影を含める",
        key::WINDOW_SHADOW,
    ));

    section(&mut views, "画面収録");
    views.push(toggle("カーソルを表示", key::RECORD_SHOW_CURSOR));
    views.push(picker(
        "フレームレート",
        &[("30 fps", 30), ("60 fps", 60)],
        settings::get_int(key::RECORD_FPS),
        |v| settings::set_int(key::RECORD_FPS, v),
    ));
    views.push(picker(
        "保存形式",
        &[("動画 (MOV)", "mov"), ("GIF アニメーション", "gif")],
        if settings::record_format() == "gif" {
            "gif"
        } else {
            "mov"
        },
        |v| settings::set_string(key::RECORD_FORMAT, v),
    ));
    views.push(picker(
        "GIF のフレームレート",
        &[
            ("10 fps", 10),
            ("15 fps", 15),
            ("20 fps", 20),
            ("30 fps", 30),
        ],
        settings::get_int(key::GIF_FPS),
        |v| settings::set_int(key::GIF_FPS, v),
    ));
    views.push(picker(
        "GIF の最大幅",
        &[
            ("480 px", 480),
            ("720 px", 720),
            ("960 px", 960),
            ("1280 px", 1280),
            ("元のサイズ", 0),
        ],
        settings::get_int(key::GIF_MAX_WIDTH),
        |v| settings::set_int(key::GIF_MAX_WIDTH, v),
    ));
    views.push(caption(
        "MOV で保存した収録も、クイックアクセスの「GIF」ボタンからいつでも変換できます。",
    ));

    section(&mut views, "ショートカット");
    for a in HotKeyAction::ALL {
        views.push(shortcut_row(a));
    }
    let reset = unsafe {
        NSButton::buttonWithTitle_target_action(&ns("デフォルトに戻す"), None, None, mtm)
    };
    set_action(&reset, |_| {
        stop_recording();
        hotkeys::reset_to_defaults();
        hotkeys::register_all();
        refresh_recorders();
    });
    let hint = caption("クリックしてキーを入力（Esc で取消、Delete で解除）");
    {
        let spacer = NSView::new(mtm);
        spacer.setContentHuggingPriority_forOrientation(
            1.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        let v: Vec<Retained<NSView>> = vec![hint, spacer, reset.into_super().into_super()];
        let st = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&v), mtm);
        st.setTranslatesAutoresizingMaskIntoConstraints(false);
        st.widthAnchor()
            .constraintEqualToConstant(ROW_W)
            .setActive(true);
        views.push(st.into_super());
    }
    views.push(caption("範囲選択中: スペースでウィンドウ選択 / Shift で正方形 / Return で全画面 / Esc でキャンセル"));

    section(&mut views, "一般");
    {
        let sw = NSSwitch::new(mtm);
        sw.setControlSize(NSControlSize::Small);
        sw.setState(if settings::launch_at_login() {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        let s2 = sw.clone();
        set_action(&sw, move |_| {
            settings::set_launch_at_login(s2.state() == NSControlStateValueOn)
        });
        views.push(row("ログイン時に起動", vec![sw.into_super().into_super()]));
    }

    let stack = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&views), mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    stack.setAlignment(NSLayoutAttribute::Leading);
    stack.setSpacing(10.0);
    stack.setEdgeInsets(NSEdgeInsets {
        top: 20.0,
        left: 20.0,
        bottom: 20.0,
        right: 20.0,
    });
    // セクション見出しの前に余白
    for i in headers {
        if i > 0 {
            stack.setCustomSpacing_afterView(18.0, &views[i - 1]);
        }
    }
    let size = stack.fittingSize();

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect(0.0, 0.0, size.width, size.height),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            objc2_app_kit::NSBackingStoreType::Buffered,
            false,
        )
    };
    window.setTitle(&ns("ScreenC4 設定"));
    unsafe { window.setReleasedWhenClosed(false) };
    window.setContentView(Some(&stack));
    window.center();
    STATE.with(|s| s.borrow_mut().window = Some(window));
    refresh_recorders();
}
