//! キャプチャ結果と画像の入出力

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSImage, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF, NSSound};
use objc2_core_foundation::{
    CFData, CFDictionary, CFMutableData, CFRetained, CFString, CFURL, CGFloat, CGSize,
};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGContext, CGDataProvider, CGImage,
    CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSDictionary, NSMutableData, NSNumber, NSString, NSURL};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageDestinationLossyCompressionQuality,
    kCGImagePropertyDPIHeight, kCGImagePropertyDPIWidth,
};

use crate::settings;
use crate::util::{ns, rect};

/// キャプチャ結果（ピクセル画像 + 1pt あたりのピクセル数）
pub struct Screenshot {
    pub image: CFRetained<CGImage>,
    pub scale: CGFloat,
    pub saved_path: RefCell<Option<PathBuf>>,
}

impl Screenshot {
    pub fn new(image: CFRetained<CGImage>, scale: CGFloat) -> Rc<Self> {
        Rc::new(Self {
            image,
            scale: scale.max(1.0),
            saved_path: RefCell::new(None),
        })
    }

    pub fn pixel_width(&self) -> usize {
        CGImage::width(Some(&self.image))
    }

    pub fn pixel_height(&self) -> usize {
        CGImage::height(Some(&self.image))
    }

    pub fn point_size(&self) -> CGSize {
        CGSize::new(
            self.pixel_width() as CGFloat / self.scale,
            self.pixel_height() as CGFloat / self.scale,
        )
    }

    pub fn ns_image(&self) -> Retained<NSImage> {
        ns_image(&self.image, self.point_size())
    }
}

pub fn ns_image(image: &CGImage, size: CGSize) -> Retained<NSImage> {
    NSImage::initWithCGImage_size(NSImage::alloc(), image, size)
}

#[derive(Clone)]
pub enum CaptureItem {
    Image(Rc<Screenshot>),
    Video(PathBuf),
}

// MARK: - CF <-> NS bridging

/// toll-free bridge された型同士の参照変換
pub fn bridge<T: ?Sized, U>(r: &T) -> &U {
    unsafe { &*(r as *const T as *const U) }
}

pub fn cfstr(s: &NSString) -> &CFString {
    bridge(s)
}

pub fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&ns(&path.to_string_lossy()))
}

pub fn dict(
    pairs: &[(&CFString, Retained<AnyObject>)],
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<&NSString> = pairs
        .iter()
        .map(|(k, _)| bridge::<CFString, NSString>(k))
        .collect();
    let vals: Vec<&AnyObject> = pairs.iter().map(|(_, v)| &**v).collect();
    NSDictionary::from_slices(&keys, &vals)
}

pub fn num(v: f64) -> Retained<AnyObject> {
    NSNumber::new_f64(v).into()
}

// MARK: - Pixels

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: *const CGColorSpace,
        bitmap_info: u32,
    ) -> *mut CGContext;
}

pub fn srgb() -> CFRetained<CGColorSpace> {
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).expect("sRGB color space")
}

/// RGBA（プリマルチプライド）の 8bit ビットマップコンテキストを作る。data が null なら内部確保
pub fn bitmap_context(data: *mut u8, w: usize, h: usize) -> Option<CFRetained<CGContext>> {
    let cs = srgb();
    let ctx = unsafe {
        CGBitmapContextCreate(
            data as *mut c_void,
            w,
            h,
            8,
            w * 4,
            &*cs,
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    };
    std::ptr::NonNull::new(ctx).map(|p| unsafe { CFRetained::from_raw(p) })
}

/// 画像を上から下への行順の RGBA バイト列に展開する
pub fn rgba(image: &CGImage) -> Option<Vec<u8>> {
    let w = CGImage::width(Some(image));
    let h = CGImage::height(Some(image));
    if w == 0 || h == 0 {
        return None;
    }
    let mut buf = vec![0u8; w * h * 4];
    let ctx = bitmap_context(buf.as_mut_ptr(), w, h)?;
    CGContext::draw_image(Some(&ctx), rect(0.0, 0.0, w as f64, h as f64), Some(image));
    drop(ctx);
    Some(buf)
}

pub fn image_from_rgba(buf: Vec<u8>, w: usize, h: usize) -> Option<CFRetained<CGImage>> {
    let data = CFData::from_bytes(&buf);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    unsafe {
        CGImage::new(
            w,
            h,
            8,
            32,
            w * 4,
            Some(&srgb()),
            CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0),
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

pub fn crop(image: &CGImage, r: objc2_core_foundation::CGRect) -> Option<CFRetained<CGImage>> {
    CGImage::with_image_in_rect(Some(image), r)
}

/// モザイク画像（ブロック平均）を作る
pub fn pixelate(image: &CGImage, block: usize) -> Option<CFRetained<CGImage>> {
    let w = CGImage::width(Some(image));
    let h = CGImage::height(Some(image));
    let mut px = rgba(image)?;
    pixelate_buffer(&mut px, w, h, block.max(1));
    image_from_rgba(px, w, h)
}

pub fn pixelate_buffer(px: &mut [u8], w: usize, h: usize, block: usize) {
    let mut by = 0;
    while by < h {
        let bh = block.min(h - by);
        let mut bx = 0;
        while bx < w {
            let bw = block.min(w - bx);
            let mut sum = [0u64; 4];
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let i = (y * w + x) * 4;
                    for c in 0..4 {
                        sum[c] += px[i + c] as u64;
                    }
                }
            }
            let n = (bw * bh) as u64;
            let avg = sum.map(|s| (s / n) as u8);
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let i = (y * w + x) * 4;
                    px[i..i + 4].copy_from_slice(&avg);
                }
            }
            bx += block;
        }
        by += block;
    }
}

// MARK: - Export

pub fn file_extension() -> &'static str {
    if settings::image_format() == "jpg" {
        "jpg"
    } else {
        "png"
    }
}

pub fn unique_path(prefix: &str, ext: &str, dir: &Path) -> PathBuf {
    let base = format!("{prefix} {}", crate::util::now_stamp());
    let mut p = dir.join(format!("{base}.{ext}"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({i}).{ext}"));
        i += 1;
    }
    p
}

fn uti_for_ext(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "public.jpeg",
        "gif" => "com.compuserve.gif",
        "tif" | "tiff" => "public.tiff",
        _ => "public.png",
    }
}

pub fn encode(image: &CGImage, scale: CGFloat, uti: &str) -> Option<Vec<u8>> {
    let data = NSMutableData::new();
    let ty = ns(uti);
    let dest = unsafe {
        CGImageDestination::with_data(
            bridge::<NSMutableData, CFMutableData>(&data),
            cfstr(&ty),
            1,
            None,
        )
    }?;
    let mut props = vec![
        (unsafe { kCGImagePropertyDPIWidth }, num(72.0 * scale)),
        (unsafe { kCGImagePropertyDPIHeight }, num(72.0 * scale)),
    ];
    if uti == "public.jpeg" {
        props.push((
            unsafe { kCGImageDestinationLossyCompressionQuality },
            num(0.9),
        ));
    }
    let d = dict(&props);
    unsafe {
        dest.add_image(
            image,
            Some(bridge::<NSDictionary<NSString, AnyObject>, CFDictionary>(
                &d,
            )),
        );
        if !dest.finalize() {
            return None;
        }
    }
    Some(data.to_vec())
}

pub fn save_image(image: &CGImage, scale: CGFloat, to: Option<&Path>) -> Result<PathBuf, String> {
    let dir = PathBuf::from(settings::save_directory());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = match to {
        Some(p) => p.to_path_buf(),
        None => unique_path("ScreenC4", file_extension(), &dir),
    };
    let ext = dest
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_string();
    let data = encode(image, scale, uti_for_ext(&ext)).ok_or("画像のエンコードに失敗しました")?;
    std::fs::write(&dest, data).map_err(|e| e.to_string())?;
    Ok(dest)
}

pub fn save_shot(shot: &Screenshot) -> Result<PathBuf, String> {
    let p = save_image(&shot.image, shot.scale, None)?;
    *shot.saved_path.borrow_mut() = Some(p.clone());
    Ok(p)
}

pub fn copy_image(image: &CGImage, scale: CGFloat) {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let size = CGSize::new(
        CGImage::width(Some(image)) as CGFloat / scale,
        CGImage::height(Some(image)) as CGFloat / scale,
    );
    let img = ns_image(image, size);
    if let Some(png) = encode(image, scale, "public.png") {
        unsafe {
            let types = NSArray::from_slice(&[NSPasteboardTypePNG, NSPasteboardTypeTIFF]);
            pb.declareTypes_owner(&types, None);
            pb.setData_forType(
                Some(&objc2_foundation::NSData::with_bytes(&png)),
                NSPasteboardTypePNG,
            );
            if let Some(tiff) = img.TIFFRepresentation() {
                pb.setData_forType(Some(&tiff), NSPasteboardTypeTIFF);
            }
        }
    } else {
        let objs =
            NSArray::from_retained_slice(&[objc2::runtime::ProtocolObject::from_retained(img)]);
        pb.writeObjects(&objs);
    }
}

pub fn copy_text(text: &str) {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    pb.setString_forType(&ns(text), unsafe { objc2_app_kit::NSPasteboardTypeString });
}

/// ドラッグ＆ドロップ用の一時ファイル（保存済みならそのファイル）
pub fn file_for_drag(shot: &Screenshot) -> Option<PathBuf> {
    if let Some(p) = shot.saved_path.borrow().as_ref() {
        if p.exists() {
            return Some(p.clone());
        }
    }
    let dir = std::env::temp_dir().join("ScreenC4");
    std::fs::create_dir_all(&dir).ok()?;
    let p = unique_path("ScreenC4", "png", &dir);
    let data = encode(&shot.image, shot.scale, "public.png")?;
    std::fs::write(&p, data).ok()?;
    Some(p)
}

pub fn new_recording_path() -> PathBuf {
    let dir = PathBuf::from(settings::save_directory());
    let _ = std::fs::create_dir_all(&dir);
    unique_path("ScreenC4 Recording", "mov", &dir)
}

pub fn load_image(path: &Path) -> Option<Rc<Screenshot>> {
    let url = file_url(path);
    unsafe {
        let src = CGImageSource::with_url(bridge::<NSURL, CFURL>(&url), None)?;
        let img = src.image_at_index(0, None)?;
        let mut scale = 1.0;
        if let Some(props) = src.properties_at_index(0, None) {
            let d: &NSDictionary<NSString, AnyObject> = bridge(&*props);
            if let Some(dpi) = d
                .objectForKey(bridge::<CFString, NSString>(kCGImagePropertyDPIWidth))
                .and_then(|o| o.downcast::<NSNumber>().ok())
            {
                let dpi = dpi.doubleValue();
                if dpi > 72.0 {
                    scale = (dpi / 72.0).round();
                }
            }
        }
        Some(Screenshot::new(img, scale))
    }
}

// MARK: - Sound

thread_local! {
    static SHUTTER: Option<Retained<NSSound>> = {
        let path = "/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/Screen Capture.aif";
        NSSound::initWithContentsOfFile_byReference(NSSound::alloc(), &ns(path), true)
            .or_else(|| NSSound::soundNamed(&ns("Tink")))
    };
}

pub fn play_shutter() {
    if !settings::play_sound() {
        return;
    }
    SHUTTER.with(|s| {
        if let Some(s) = s {
            s.stop();
            s.play();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixelate_averages_blocks() {
        // 2x1 の画像を 2px ブロックでモザイク → 平均色になる
        let mut px = vec![0, 0, 0, 255, 200, 100, 50, 255];
        pixelate_buffer(&mut px, 2, 1, 2);
        assert_eq!(px, vec![100, 50, 25, 255, 100, 50, 25, 255]);
    }
}
