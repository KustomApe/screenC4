//! UserDefaults に保存する設定（Swift 版と同じキー・同じバンドル ID なので設定は引き継がれる）

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSUserDefaults};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

use crate::util::{home_dir, ns, nslog};

pub mod key {
    pub const SHOW_QUICK_ACCESS: &str = "showQuickAccess";
    pub const COPY_TO_CLIPBOARD: &str = "copyToClipboard";
    pub const AUTO_SAVE: &str = "autoSave";
    pub const PLAY_SOUND: &str = "playSound";
    pub const IMAGE_FORMAT: &str = "imageFormat";
    pub const SAVE_DIRECTORY: &str = "saveDirectory";
    pub const WINDOW_SHADOW: &str = "windowShadow";
    pub const QUICK_ACCESS_TIMEOUT: &str = "quickAccessTimeout";
    pub const RECORD_SHOW_CURSOR: &str = "recordShowCursor";
    pub const RECORD_FPS: &str = "recordFPS";
    pub const RECORD_FORMAT: &str = "recordFormat";
    pub const GIF_FPS: &str = "gifFPS";
    pub const GIF_MAX_WIDTH: &str = "gifMaxWidth";
}

fn d() -> Retained<NSUserDefaults> {
    NSUserDefaults::standardUserDefaults()
}

pub fn register_defaults() {
    let entries: Vec<(&str, Retained<AnyObject>)> = vec![
        (key::SHOW_QUICK_ACCESS, NSNumber::new_bool(true).into()),
        (key::COPY_TO_CLIPBOARD, NSNumber::new_bool(true).into()),
        (key::AUTO_SAVE, NSNumber::new_bool(false).into()),
        (key::PLAY_SOUND, NSNumber::new_bool(true).into()),
        (key::IMAGE_FORMAT, ns("png").into()),
        (key::SAVE_DIRECTORY, ns("").into()),
        (key::WINDOW_SHADOW, NSNumber::new_bool(false).into()),
        (key::QUICK_ACCESS_TIMEOUT, NSNumber::new_f64(15.0).into()),
        (key::RECORD_SHOW_CURSOR, NSNumber::new_bool(true).into()),
        (key::RECORD_FPS, NSNumber::new_isize(60).into()),
        (key::RECORD_FORMAT, ns("mov").into()),
        (key::GIF_FPS, NSNumber::new_isize(15).into()),
        (key::GIF_MAX_WIDTH, NSNumber::new_isize(960).into()),
    ];
    let keys: Vec<Retained<NSString>> = entries.iter().map(|(k, _)| ns(k)).collect();
    let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let vals: Vec<&AnyObject> = entries.iter().map(|(_, v)| &**v).collect();
    let dict = NSDictionary::from_slices(&key_refs, &vals);
    unsafe { d().registerDefaults(&dict) };
}

pub fn get_bool(k: &str) -> bool {
    d().boolForKey(&ns(k))
}
pub fn set_bool(k: &str, v: bool) {
    d().setBool_forKey(v, &ns(k));
}
pub fn get_int(k: &str) -> isize {
    d().integerForKey(&ns(k))
}
pub fn set_int(k: &str, v: isize) {
    d().setInteger_forKey(v, &ns(k));
}
pub fn get_f64(k: &str) -> f64 {
    d().doubleForKey(&ns(k))
}
pub fn set_f64(k: &str, v: f64) {
    d().setDouble_forKey(v, &ns(k));
}
pub fn get_string(k: &str) -> Option<String> {
    d().stringForKey(&ns(k)).map(|s| s.to_string())
}
pub fn set_string(k: &str, v: &str) {
    unsafe { d().setObject_forKey(Some(&ns(v)), &ns(k)) };
}
pub fn get_data(k: &str) -> Option<Vec<u8>> {
    d().dataForKey(&ns(k)).map(|data| data.to_vec())
}
pub fn set_data(k: &str, v: &[u8]) {
    let data = objc2_foundation::NSData::with_bytes(v);
    unsafe { d().setObject_forKey(Some(&data), &ns(k)) };
}
pub fn remove(k: &str) {
    d().removeObjectForKey(&ns(k));
}

pub fn show_quick_access() -> bool {
    get_bool(key::SHOW_QUICK_ACCESS)
}
pub fn copy_to_clipboard() -> bool {
    get_bool(key::COPY_TO_CLIPBOARD)
}
pub fn auto_save() -> bool {
    get_bool(key::AUTO_SAVE)
}
pub fn play_sound() -> bool {
    get_bool(key::PLAY_SOUND)
}
pub fn image_format() -> String {
    get_string(key::IMAGE_FORMAT).unwrap_or_else(|| "png".into())
}
pub fn window_shadow() -> bool {
    get_bool(key::WINDOW_SHADOW)
}
pub fn quick_access_timeout() -> f64 {
    get_f64(key::QUICK_ACCESS_TIMEOUT)
}
pub fn record_show_cursor() -> bool {
    get_bool(key::RECORD_SHOW_CURSOR)
}
pub fn record_fps() -> i32 {
    get_int(key::RECORD_FPS).max(10) as i32
}
pub fn record_format() -> String {
    get_string(key::RECORD_FORMAT).unwrap_or_else(|| "mov".into())
}
pub fn gif_fps() -> u32 {
    get_int(key::GIF_FPS).max(1) as u32
}
pub fn gif_max_width() -> u32 {
    get_int(key::GIF_MAX_WIDTH).max(0) as u32
}

pub fn save_directory() -> String {
    match get_string(key::SAVE_DIRECTORY) {
        Some(p) if !p.is_empty() => p,
        _ => format!("{}/Desktop", home_dir()),
    }
}

pub fn set_save_directory(path: &str) {
    set_string(key::SAVE_DIRECTORY, path);
}

pub fn launch_at_login() -> bool {
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set_launch_at_login(on: bool) {
    let svc = unsafe { SMAppService::mainAppService() };
    let r = unsafe {
        if on {
            svc.registerAndReturnError()
        } else {
            svc.unregisterAndReturnError()
        }
    };
    if let Err(e) = r {
        nslog(&format!(
            "launch at login failed: {}",
            e.localizedDescription()
        ));
    }
}
