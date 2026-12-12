//! Carbon の RegisterEventHotKey を使ったグローバルショートカット（アクセシビリティ権限不要）

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use objc2_app_kit::NSEventModifierFlags;
use serde::{Deserialize, Serialize};

use crate::coordinator;
use crate::settings;
use crate::util::{nslog, on_main};

// MARK: - Carbon FFI

type OSStatus = i32;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

type EventHandlerProc = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> OSStatus;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: EventHandlerProc,
        num_types: usize,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> OSStatus;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: *mut c_void,
        options: u32,
        out_ref: *mut *mut c_void,
    ) -> OSStatus;
    fn UnregisterEventHotKey(r: *mut c_void) -> OSStatus;

    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *mut c_void;
    fn TISGetInputSourceProperty(src: *mut c_void, key: *const c_void) -> *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn UCKeyTranslate(
        layout: *const c_void,
        key_code: u16,
        action: u16,
        modifier_state: u32,
        keyboard_type: u32,
        options: u32,
        dead_key_state: *mut u32,
        max_len: usize,
        actual_len: *mut usize,
        chars: *mut u16,
    ) -> OSStatus;
    fn LMGetKbdType() -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(cf: *const c_void);
}

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");

pub const CMD_KEY: u32 = 1 << 8;
pub const SHIFT_KEY: u32 = 1 << 9;
pub const OPTION_KEY: u32 = 1 << 11;
pub const CONTROL_KEY: u32 = 1 << 12;

pub mod vk {
    pub const ANSI_2: u32 = 0x13;
    pub const ANSI_3: u32 = 0x14;
    pub const ANSI_4: u32 = 0x15;
    pub const ANSI_5: u32 = 0x17;
    pub const ANSI_6: u32 = 0x16;
    pub const ANSI_7: u32 = 0x1A;
    pub const ANSI_R: u32 = 0x0F;
    pub const RETURN: u16 = 0x24;
    pub const KEYPAD_ENTER: u16 = 0x4C;
    pub const SPACE: u16 = 0x31;
    pub const DELETE: u16 = 0x33;
    pub const FORWARD_DELETE: u16 = 0x75;
    pub const ESCAPE: u16 = 0x35;
}

const FUNCTION_KEYS: [(u32, &str); 19] = [
    (0x7A, "F1"),
    (0x78, "F2"),
    (0x63, "F3"),
    (0x76, "F4"),
    (0x60, "F5"),
    (0x61, "F6"),
    (0x62, "F7"),
    (0x64, "F8"),
    (0x65, "F9"),
    (0x6D, "F10"),
    (0x67, "F11"),
    (0x6F, "F12"),
    (0x69, "F13"),
    (0x6B, "F14"),
    (0x71, "F15"),
    (0x6A, "F16"),
    (0x40, "F17"),
    (0x4F, "F18"),
    (0x50, "F19"),
];

const SPECIAL_KEYS: [(u32, &str); 14] = [
    (0x24, "↩"),
    (0x30, "⇥"),
    (0x31, "Space"),
    (0x33, "⌫"),
    (0x75, "⌦"),
    (0x35, "⎋"),
    (0x7B, "←"),
    (0x7C, "→"),
    (0x7E, "↑"),
    (0x7D, "↓"),
    (0x73, "↖"),
    (0x77, "↘"),
    (0x74, "⇞"),
    (0x79, "⇟"),
];

pub fn is_function_key(code: u16) -> bool {
    FUNCTION_KEYS.iter().any(|(c, _)| *c == code as u32)
}

pub fn key_name(code: u32) -> String {
    if let Some((_, n)) = SPECIAL_KEYS
        .iter()
        .chain(FUNCTION_KEYS.iter())
        .find(|(c, _)| *c == code)
    {
        return (*n).to_string();
    }
    unsafe {
        let src = TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
        if src.is_null() {
            return format!("#{code}");
        }
        let data = TISGetInputSourceProperty(src, kTISPropertyUnicodeKeyLayoutData);
        let result = if data.is_null() {
            None
        } else {
            let layout = CFDataGetBytePtr(data) as *const c_void;
            let mut dead = 0u32;
            let mut len = 0usize;
            let mut chars = [0u16; 4];
            let status = UCKeyTranslate(
                layout,
                code as u16,
                3, // kUCKeyActionDisplay
                0,
                LMGetKbdType() as u32,
                0, // kUCKeyTranslateNoDeadKeysBit
                &mut dead,
                4,
                &mut len,
                chars.as_mut_ptr(),
            );
            (status == 0 && len > 0).then(|| String::from_utf16_lossy(&chars[..len]).to_uppercase())
        };
        CFRelease(src);
        result.unwrap_or_else(|| format!("#{code}"))
    }
}

// MARK: - Shortcut

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    pub key_code: u32,
    pub carbon_modifiers: u32,
}

impl Shortcut {
    pub const fn new(key_code: u32, carbon_modifiers: u32) -> Self {
        Self {
            key_code,
            carbon_modifiers,
        }
    }

    pub fn from_cocoa(key_code: u16, flags: NSEventModifierFlags) -> Self {
        let mut m = 0;
        if flags.contains(NSEventModifierFlags::Command) {
            m |= CMD_KEY;
        }
        if flags.contains(NSEventModifierFlags::Option) {
            m |= OPTION_KEY;
        }
        if flags.contains(NSEventModifierFlags::Control) {
            m |= CONTROL_KEY;
        }
        if flags.contains(NSEventModifierFlags::Shift) {
            m |= SHIFT_KEY;
        }
        Self::new(key_code as u32, m)
    }

    pub fn cocoa_modifiers(&self) -> NSEventModifierFlags {
        let mut f = NSEventModifierFlags::empty();
        if self.carbon_modifiers & CMD_KEY != 0 {
            f |= NSEventModifierFlags::Command;
        }
        if self.carbon_modifiers & OPTION_KEY != 0 {
            f |= NSEventModifierFlags::Option;
        }
        if self.carbon_modifiers & CONTROL_KEY != 0 {
            f |= NSEventModifierFlags::Control;
        }
        if self.carbon_modifiers & SHIFT_KEY != 0 {
            f |= NSEventModifierFlags::Shift;
        }
        f
    }

    pub fn display_string(&self) -> String {
        let mut s = String::new();
        if self.carbon_modifiers & CONTROL_KEY != 0 {
            s.push('⌃');
        }
        if self.carbon_modifiers & OPTION_KEY != 0 {
            s.push('⌥');
        }
        if self.carbon_modifiers & SHIFT_KEY != 0 {
            s.push('⇧');
        }
        if self.carbon_modifiers & CMD_KEY != 0 {
            s.push('⌘');
        }
        s + &key_name(self.key_code)
    }

    /// メニュー項目に表示するキー（1 文字の ASCII キーのみ）
    pub fn menu_key_equivalent(&self) -> Option<String> {
        let n = key_name(self.key_code);
        let mut chars = n.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii() => Some(n.to_lowercase()),
            _ => None,
        }
    }
}

// MARK: - Actions

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotKeyAction {
    Area,
    Window,
    Fullscreen,
    Previous,
    Scrolling,
    Ocr,
    Record,
}

impl HotKeyAction {
    pub const ALL: [HotKeyAction; 7] = [
        Self::Area,
        Self::Window,
        Self::Fullscreen,
        Self::Previous,
        Self::Scrolling,
        Self::Ocr,
        Self::Record,
    ];

    pub fn raw(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::Window => "window",
            Self::Fullscreen => "fullscreen",
            Self::Previous => "previous",
            Self::Scrolling => "scrolling",
            Self::Ocr => "ocr",
            Self::Record => "record",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Area => "範囲をキャプチャ",
            Self::Window => "ウィンドウをキャプチャ",
            Self::Fullscreen => "全画面をキャプチャ",
            Self::Previous => "前回の範囲をキャプチャ",
            Self::Scrolling => "スクロールキャプチャ",
            Self::Ocr => "テキストを認識 (OCR)",
            Self::Record => "画面収録 開始/停止",
        }
    }

    pub fn default_shortcut(self) -> Shortcut {
        let m = OPTION_KEY | SHIFT_KEY;
        let k = match self {
            Self::Area => vk::ANSI_4,
            Self::Window => vk::ANSI_5,
            Self::Fullscreen => vk::ANSI_3,
            Self::Previous => vk::ANSI_6,
            Self::Scrolling => vk::ANSI_7,
            Self::Ocr => vk::ANSI_2,
            Self::Record => vk::ANSI_R,
        };
        Shortcut::new(k, m)
    }

    pub fn perform(self, from_menu: bool) {
        match self {
            Self::Area => coordinator::capture_area(from_menu),
            Self::Window => coordinator::capture_window(from_menu),
            Self::Fullscreen => coordinator::capture_fullscreen(from_menu),
            Self::Previous => coordinator::capture_previous_area(from_menu),
            Self::Scrolling => coordinator::capture_scrolling(from_menu),
            Self::Ocr => coordinator::capture_text(from_menu),
            Self::Record => coordinator::toggle_recording(from_menu),
        }
    }
}

// MARK: - Storage

#[derive(Serialize, Deserialize, Default)]
struct Stored {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shortcut: Option<Shortcut>,
}

fn storage_key(a: HotKeyAction) -> String {
    format!("hotkey.{}", a.raw())
}

/// 割り当て（None = なし）。未設定ならデフォルト
pub fn shortcut_for(action: HotKeyAction) -> Option<Shortcut> {
    match settings::get_data(&storage_key(action))
        .and_then(|d| serde_json::from_slice::<Stored>(&d).ok())
    {
        Some(stored) => stored.shortcut,
        None => Some(action.default_shortcut()),
    }
}

fn store(shortcut: Option<Shortcut>, action: HotKeyAction) {
    if let Ok(data) = serde_json::to_vec(&Stored { shortcut }) {
        settings::set_data(&storage_key(action), &data);
    }
}

/// 割り当てを保存。他の操作と重複していればそちらを解除する
pub fn set_shortcut(shortcut: Option<Shortcut>, action: HotKeyAction) {
    if let Some(s) = shortcut {
        for other in HotKeyAction::ALL {
            if other != action && shortcut_for(other) == Some(s) {
                store(None, other);
            }
        }
    }
    store(shortcut, action);
}

pub fn reset_to_defaults() {
    for a in HotKeyAction::ALL {
        settings::remove(&storage_key(a));
    }
}

// MARK: - Registration

#[derive(Default)]
struct Manager {
    installed: bool,
    next_id: u32,
    actions: HashMap<u32, HotKeyAction>,
    refs: Vec<*mut c_void>,
}

thread_local! {
    static MANAGER: RefCell<Manager> = RefCell::new(Manager { next_id: 1, ..Default::default() });
}

extern "C" fn hotkey_handler(
    _next: *mut c_void,
    event: *mut c_void,
    _user: *mut c_void,
) -> OSStatus {
    let mut hk = EventHotKeyID::default();
    unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            &mut hk as *mut _ as *mut c_void,
        );
    }
    let id = hk.id;
    on_main(move || {
        let action = MANAGER.with(|m| m.borrow().actions.get(&id).copied());
        if let Some(a) = action {
            a.perform(false);
        }
    });
    0
}

fn ensure_installed(m: &mut Manager) {
    if m.installed {
        return;
    }
    let spec = EventTypeSpec {
        event_class: K_EVENT_CLASS_KEYBOARD,
        event_kind: K_EVENT_HOT_KEY_PRESSED,
    };
    unsafe {
        InstallEventHandler(
            GetApplicationEventTarget(),
            hotkey_handler,
            1,
            &spec,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    m.installed = true;
}

pub fn unregister_all() {
    MANAGER.with(|m| {
        let mut m = m.borrow_mut();
        for r in m.refs.drain(..) {
            unsafe { UnregisterEventHotKey(r) };
        }
        m.actions.clear();
    });
}

pub fn register_all() {
    unregister_all();
    MANAGER.with(|m| {
        let mut m = m.borrow_mut();
        ensure_installed(&mut m);
        for a in HotKeyAction::ALL {
            let Some(s) = shortcut_for(a) else { continue };
            let id = m.next_id;
            m.next_id += 1;
            let mut r: *mut c_void = std::ptr::null_mut();
            let hk = EventHotKeyID {
                signature: u32::from_be_bytes(*b"SC4C"),
                id,
            };
            let status = unsafe {
                RegisterEventHotKey(
                    s.key_code,
                    s.carbon_modifiers,
                    hk,
                    GetApplicationEventTarget(),
                    0,
                    &mut r,
                )
            };
            if status != 0 || r.is_null() {
                nslog(&format!(
                    "hotkey registration failed ({}) status={status}",
                    s.display_string()
                ));
                continue;
            }
            m.actions.insert(id, a);
            m.refs.push(r);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_json_is_compatible_with_swift_codable() {
        let s = Stored {
            shortcut: Some(Shortcut::new(21, 2560)),
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(
            json,
            r#"{"shortcut":{"keyCode":21,"carbonModifiers":2560}}"#
        );
        let none: Stored = serde_json::from_str("{}").unwrap();
        assert!(none.shortcut.is_none());
    }

    #[test]
    fn display_string_orders_modifiers_like_macos() {
        let s = Shortcut::new(0x7A, CMD_KEY | SHIFT_KEY | OPTION_KEY | CONTROL_KEY);
        assert_eq!(s.display_string(), "⌃⌥⇧⌘F1");
    }
}
