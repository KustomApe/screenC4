//! メニューバーのアイコンとメニュー

use std::cell::RefCell;
use std::path::PathBuf;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSCellImagePosition, NSColor, NSEventModifierFlags, NSImage, NSMenu,
    NSMenuDelegate, NSMenuItem, NSOpenPanel, NSPasteboard, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength, NSWorkspace,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSTimer};

use crate::hotkeys::{self, HotKeyAction};
use crate::models::{Screenshot, file_url};
use crate::util::{activate_app, mtm, ns, set_action, symbol};
use crate::{editor, recorder, scroll, settings, settings_window, toast};

pub struct MenuBar {
    #[allow(dead_code)]
    item: Retained<NSStatusItem>,
    #[allow(dead_code)]
    delegate: Retained<MenuDelegate>,
}

thread_local! {
    static ITEM: RefCell<Option<Retained<NSStatusItem>>> = const { RefCell::new(None) };
    static TIMER: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
}

impl MenuBar {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let menu = NSMenu::new(mtm);
        let delegate = MenuDelegate::new(mtm);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        item.setMenu(Some(&menu));
        ITEM.with(|i| *i.borrow_mut() = Some(item.clone()));
        refresh();
        Self { item, delegate }
    }
}

/// 収録状態に合わせてアイコンを更新する
pub fn refresh() {
    let Some(item) = ITEM.with(|i| i.borrow().clone()) else {
        return;
    };
    let Some(button) = item.button(mtm()) else {
        return;
    };
    TIMER.with(|t| {
        if let Some(t) = t.borrow_mut().take() {
            t.invalidate();
        }
    });
    if recorder::is_recording() {
        let img = symbol("record.circle.fill");
        button.setImage(img.as_deref());
        button.setContentTintColor(Some(&NSColor::systemRedColor()));
        button.setImagePosition(NSCellImagePosition::ImageLeading);
        refresh_elapsed();
        let timer = crate::util::every(1.0, refresh_elapsed);
        TIMER.with(|t| *t.borrow_mut() = Some(timer));
    } else {
        let img = symbol("camera.viewfinder");
        if let Some(i) = &img {
            i.setTemplate(true);
        }
        button.setImage(img.as_deref());
        button.setContentTintColor(None);
        button.setTitle(&ns(""));
    }
}

fn refresh_elapsed() {
    let Some(item) = ITEM.with(|i| i.borrow().clone()) else {
        return;
    };
    if let Some(button) = item.button(mtm()) {
        let s = recorder::elapsed_secs();
        button.setTitle(&ns(&format!(" {}:{:02}", s / 60, s % 60)));
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SC4MenuDelegate"]
    pub struct MenuDelegate;

    unsafe impl NSObjectProtocol for MenuDelegate {}

    unsafe impl NSMenuDelegate for MenuDelegate {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            build_menu(menu);
        }
    }
);

impl MenuDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

fn add_item(
    menu: &NSMenu,
    title: &str,
    symbol_name: &str,
    f: impl Fn() + 'static,
) -> Retained<NSMenuItem> {
    let mtm = mtm();
    let it = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &ns(title),
            None,
            &ns(""),
        )
    };
    set_action(&it, move |_| f());
    if let Some(img) = symbol(symbol_name) {
        it.setImage(Some(&img));
    }
    menu.addItem(&it);
    it
}

fn add_action(menu: &NSMenu, action: HotKeyAction, title: Option<&str>, symbol_name: &str) {
    let mut title = title.unwrap_or(action.title()).to_string();
    let shortcut = hotkeys::shortcut_for(action);
    let key = shortcut.and_then(|s| s.menu_key_equivalent());
    if let (Some(s), None) = (shortcut, &key) {
        title += &format!("　({})", s.display_string());
    }
    let it = add_item(menu, &title, symbol_name, move || action.perform(true));
    if let (Some(s), Some(k)) = (shortcut, key) {
        it.setKeyEquivalent(&ns(&k));
        it.setKeyEquivalentModifierMask(s.cocoa_modifiers());
    }
}

fn build_menu(menu: &NSMenu) {
    let mtm = mtm();
    menu.removeAllItems();
    let recording = recorder::is_recording();

    if recording {
        add_action(
            menu,
            HotKeyAction::Record,
            Some("収録を停止"),
            "stop.circle.fill",
        );
        menu.addItem(&NSMenuItem::separatorItem(mtm));
    }
    add_action(menu, HotKeyAction::Area, None, "rectangle.dashed");
    add_action(menu, HotKeyAction::Window, None, "macwindow");
    add_action(menu, HotKeyAction::Fullscreen, None, "display");
    add_action(menu, HotKeyAction::Previous, None, "arrow.counterclockwise");
    if scroll::is_running() {
        add_item(
            menu,
            "スクロールキャプチャを完了",
            "checkmark.circle",
            scroll::finish_current,
        );
    } else {
        add_action(menu, HotKeyAction::Scrolling, None, "arrow.down.doc");
    }
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_action(menu, HotKeyAction::Ocr, None, "text.viewfinder");
    if !recording {
        add_action(
            menu,
            HotKeyAction::Record,
            Some("画面収録を開始"),
            "record.circle",
        );
    }
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_item(menu, "画像を開いて注釈…", "photo", open_image);
    add_item(
        menu,
        "クリップボードの画像に注釈",
        "doc.on.clipboard",
        annotate_clipboard,
    );
    add_item(menu, "保存先フォルダを開く", "folder", open_save_folder);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let s = add_item(menu, "設定…", "gearshape", settings_window::show);
    s.setKeyEquivalent(&ns(","));
    s.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    let q = add_item(menu, "ScreenC4 を終了", "power", || {
        NSApplication::sharedApplication(crate::util::mtm()).terminate(None);
    });
    q.setKeyEquivalent(&ns("q"));
    q.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
}

fn open_image() {
    let mtm = mtm();
    let panel = NSOpenPanel::openPanel(mtm);
    let image_type = unsafe { objc2_uniform_type_identifiers::UTTypeImage };
    panel.setAllowedContentTypes(&NSArray::from_slice(&[image_type]));
    panel.setAllowsMultipleSelection(true);
    activate_app();
    if panel.runModal() == objc2_app_kit::NSModalResponseOK {
        for url in panel.URLs().iter() {
            if let Some(p) = url.path() {
                editor::open_path(&PathBuf::from(p.to_string()));
            }
        }
    }
}

fn annotate_clipboard() {
    let pb = NSPasteboard::generalPasteboard();
    let img = NSImage::initWithPasteboard(NSImage::alloc(), &pb);
    let cg = img.as_ref().and_then(|i| unsafe {
        i.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)
    });
    let (Some(img), Some(cg)) = (img, cg) else {
        toast::show_with(
            "クリップボードに画像がありません",
            "exclamationmark.triangle.fill",
        );
        return;
    };
    let w = img.size().width;
    let scale = if w > 0.0 {
        objc2_core_graphics::CGImage::width(Some(&cg)) as f64 / w
    } else {
        1.0
    };
    editor::open(Screenshot::new(crate::util::cf_retain(&*cg), scale));
}

fn open_save_folder() {
    let dir = PathBuf::from(settings::save_directory());
    let _ = std::fs::create_dir_all(&dir);
    NSWorkspace::sharedWorkspace().openURL(&file_url(&dir));
}

/// 開発用: メニュー項目のタイトルとキーを列挙する
pub fn debug_menu_titles() -> Vec<String> {
    let menu = NSMenu::new(mtm());
    build_menu(&menu);
    menu.itemArray()
        .iter()
        .map(|i| {
            if i.isSeparatorItem() {
                "---".to_string()
            } else {
                format!(
                    "{} [{:?} {}]",
                    i.title(),
                    i.keyEquivalentModifierMask(),
                    i.keyEquivalent()
                )
            }
        })
        .collect()
}
