//! ScreenC4 — CleanShot 風のスクリーンショット / 画面収録ツール（メニューバー常駐）

#![allow(clippy::type_complexity)]

mod annotation;
mod capture;
mod coordinator;
mod editor;
mod gif;
mod hotkeys;
mod menubar;
mod models;
mod ocr;
mod pin;
mod quick_access;
mod recorder;
mod scroll;
mod selection;
mod settings;
mod settings_window;
mod stitcher;
mod toast;
mod util;

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEventModifierFlags,
    NSMenu, NSMenuItem,
};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSURL};

use crate::util::ns;

#[derive(Default)]
struct DelegateIvars {
    menu_bar: OnceCell<menubar::MenuBar>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4AppDelegate"]
    #[ivars = DelegateIvars]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            settings::register_defaults();
            setup_main_menu(self.mtm());
            let _ = self.ivars().menu_bar.set(menubar::MenuBar::new(self.mtm()));
            if editor::run_debug_snapshot_if_requested() {
                return;
            }
            hotkeys::register_all();
            if !CGPreflightScreenCaptureAccess() {
                CGRequestScreenCaptureAccess();
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            for url in urls.iter() {
                if let Some(p) = url.path() {
                    editor::open_path(std::path::Path::new(&p.to_string()));
                }
            }
        }
    }

    impl AppDelegate {
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            settings_window::show();
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars::default());
        unsafe { msg_send![super(this), init] }
    }
}

fn item(
    title: &str,
    action: Option<objc2::runtime::Sel>,
    key: &str,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &ns(title),
            action,
            &ns(key),
        )
    }
}

/// アクセサリアプリでもテキスト編集や ⌘Z / ⌘S が効くように最小限のメインメニューを用意する
fn setup_main_menu(mtm: MainThreadMarker) {
    let main = NSMenu::new(mtm);

    let app_item = NSMenuItem::new(mtm);
    let app_menu = NSMenu::new(mtm);
    app_menu.addItem(&item("設定…", Some(sel!(openSettings:)), ",", mtm));
    app_item.setSubmenu(Some(&app_menu));
    main.addItem(&app_item);

    let file_item = NSMenuItem::new(mtm);
    let file = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns("ファイル"));
    file.addItem(&item("保存", Some(sel!(quickSave:)), "s", mtm));
    let save_as = item("名前を付けて保存…", Some(sel!(saveAs:)), "s", mtm);
    save_as
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    file.addItem(&save_as);
    file.addItem(&item("閉じる", Some(sel!(performClose:)), "w", mtm));
    file_item.setSubmenu(Some(&file));
    main.addItem(&file_item);

    let edit_item = NSMenuItem::new(mtm);
    let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns("編集"));
    edit.addItem(&item("取り消す", Some(sel!(undo:)), "z", mtm));
    let redo = item("やり直す", Some(sel!(redo:)), "z", mtm);
    redo.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    edit.addItem(&redo);
    edit.addItem(&NSMenuItem::separatorItem(mtm));
    edit.addItem(&item("カット", Some(sel!(cut:)), "x", mtm));
    edit.addItem(&item("コピー", Some(sel!(copy:)), "c", mtm));
    edit.addItem(&item("ペースト", Some(sel!(paste:)), "v", mtm));
    edit.addItem(&item("すべてを選択", Some(sel!(selectAll:)), "a", mtm));
    edit_item.setSubmenu(Some(&edit));
    main.addItem(&edit_item);

    NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
}

fn main() {
    // 開発用: `screenc4 --ocr <image>` で画像のテキスト認識結果を出力する
    let args: Vec<String> = std::env::args().collect();
    if let (Some("--ocr"), Some(path)) = (args.get(1).map(String::as_str), args.get(2)) {
        let shot = models::load_image(std::path::Path::new(path)).expect("image");
        match ocr::recognize_sync(&shot.image) {
            Ok(text) => println!("{text}"),
            Err(e) => eprintln!("error: {e}"),
        }
        return;
    }
    // 開発用: `screenc4 --capture-test <out-dir>` で全画面とウィンドウのキャプチャを試す（権限がなければ何もしない）
    if let (Some("--capture-test"), Some(out)) = (args.get(1).map(String::as_str), args.get(2)) {
        if !CGPreflightScreenCaptureAccess() {
            eprintln!("no screen capture permission");
            return;
        }
        let out = std::path::PathBuf::from(out);
        let mtm = MainThreadMarker::new().expect("main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        capture::shareable_content(move |r| {
            let content = r.expect("content");
            let windows = capture::pickable_windows(&content);
            eprintln!("pickable windows: {}", windows.len());
            for w in windows.iter().take(5) {
                eprintln!("  {} {:?}", w.title(), w.global_frame);
            }
            let screen = util::screen_under_mouse(util::mtm());
            let s2 = screen.clone();
            let out2 = out.clone();
            capture::capture_display(&screen, &content, move |r| {
                let img = r.expect("display capture");
                let shot =
                    capture::crop(&img, &s2, util::rect(100.0, 100.0, 400.0, 300.0)).expect("crop");
                eprintln!(
                    "crop: {}x{} @{}x",
                    shot.pixel_width(),
                    shot.pixel_height(),
                    shot.scale
                );
                models::save_image(&img, 2.0, Some(&out2.join("display.png"))).expect("save");
                match windows.first() {
                    Some(w) => capture::capture_window(&w.window, move |r| {
                        let shot = r.expect("window capture");
                        models::save_image(&shot.image, shot.scale, Some(&out2.join("window.png")))
                            .expect("save");
                        std::process::exit(0);
                    }),
                    None => std::process::exit(0),
                }
            });
        });
        app.run();
        return;
    }
    // 開発用: `screenc4 --gif <video>` で GIF 書き出しを試す
    if let (Some("--gif"), Some(path)) = (args.get(1).map(String::as_str), args.get(2)) {
        match gif::export_sync(std::path::Path::new(path), 15, 480) {
            Ok(p) => println!("{}", p.display()),
            Err(e) => eprintln!("error: {e}"),
        }
        return;
    }
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.run();
    drop(delegate);
}
