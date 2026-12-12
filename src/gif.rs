//! 収録した動画をアニメーション GIF に変換する

use std::path::{Path, PathBuf};

use objc2::runtime::AnyObject;
use objc2_av_foundation::{AVAssetImageGenerator, AVURLAsset};
use objc2_core_foundation::{CFDictionary, CFRetained, CFURL, CGSize};
use objc2_core_graphics::CGImage;
use objc2_core_media::CMTime;
use objc2_foundation::{NSDictionary, NSString, NSURL};
use objc2_image_io::{
    CGImageDestination, kCGImagePropertyGIFDelayTime, kCGImagePropertyGIFDictionary,
    kCGImagePropertyGIFLoopCount, kCGImagePropertyGIFUnclampedDelayTime,
};

use crate::models::{bridge, cfstr, dict, file_url, num};
use crate::util::{SendBox, cf_retain, ns, on_main};

pub fn export(
    video: PathBuf,
    fps: u32,
    max_width: u32,
    cb: impl FnOnce(Result<PathBuf, String>) + 'static,
) {
    let cb = SendBox(cb);
    std::thread::spawn(move || {
        let result = export_sync(&video, fps, max_width);
        on_main(move || {
            let cb = cb;
            (cb.0)(result)
        });
    });
}

fn unique_gif_path(video: &Path) -> PathBuf {
    let base = video.with_extension("gif");
    let stem = video
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut p = base.clone();
    let mut i = 2;
    while p.exists() {
        p = video.with_file_name(format!("{stem} ({i}).gif"));
        i += 1;
    }
    p
}

fn cmtime(seconds: f64) -> CMTime {
    unsafe { CMTime::with_seconds(seconds, 600) }
}

pub fn video_thumbnail(path: &Path, max: f64) -> Option<CFRetained<CGImage>> {
    let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&file_url(path), None) };
    let generator = unsafe { AVAssetImageGenerator::assetImageGeneratorWithAsset(&asset) };
    unsafe {
        generator.setAppliesPreferredTrackTransform(true);
        generator.setMaximumSize(CGSize::new(max, max));
        #[allow(deprecated)]
        generator
            .copyCGImageAtTime_actualTime_error(cmtime(0.0), std::ptr::null_mut())
            .ok()
            .map(|i| cf_retain(&*i))
    }
}

/// フレーム数が多すぎるときは fps を下げる
pub fn plan_frames(duration: f64, requested_fps: u32) -> (f64, usize) {
    let mut fps = requested_fps.max(1) as f64;
    let max_frames = 1200.0;
    if duration * fps > max_frames {
        fps = max_frames / duration;
    }
    (fps, ((duration * fps) as usize).max(1))
}

pub fn export_sync(video: &Path, requested_fps: u32, max_width: u32) -> Result<PathBuf, String> {
    let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&file_url(video), None) };
    #[allow(deprecated)]
    let d = unsafe { asset.duration() };
    let duration = if d.timescale > 0 {
        d.value as f64 / d.timescale as f64
    } else {
        0.0
    };
    if duration <= 0.0 {
        return Err("動画の長さを取得できませんでした".into());
    }
    let (fps, count) = plan_frames(duration, requested_fps);

    let generator = unsafe { AVAssetImageGenerator::assetImageGeneratorWithAsset(&asset) };
    unsafe {
        generator.setAppliesPreferredTrackTransform(true);
        let tol = cmtime(0.5 / fps);
        generator.setRequestedTimeToleranceBefore(tol);
        generator.setRequestedTimeToleranceAfter(tol);
        if max_width > 0 {
            generator.setMaximumSize(CGSize::new(max_width as f64, max_width as f64 * 4.0));
        }
    }

    let out = unique_gif_path(video);
    let url = file_url(&out);
    let ty = ns("com.compuserve.gif");
    let dest = unsafe {
        CGImageDestination::with_url(bridge::<NSURL, CFURL>(&url), cfstr(&ty), count, None)
    }
    .ok_or("GIF ファイルを作成できませんでした")?;
    let file_props = dict(&[(
        unsafe { kCGImagePropertyGIFDictionary },
        dict(&[(unsafe { kCGImagePropertyGIFLoopCount }, num(0.0))]).into(),
    )]);
    let delay = 1.0 / fps;
    let frame_props = dict(&[(
        unsafe { kCGImagePropertyGIFDictionary },
        dict(&[
            (unsafe { kCGImagePropertyGIFDelayTime }, num(delay)),
            (unsafe { kCGImagePropertyGIFUnclampedDelayTime }, num(delay)),
        ])
        .into(),
    )]);
    unsafe { dest.set_properties(Some(as_cf(&file_props))) };

    let mut previous: Option<CFRetained<CGImage>> = None;
    let mut added = 0;
    for i in 0..count {
        #[allow(deprecated)]
        let img = unsafe {
            generator
                .copyCGImageAtTime_actualTime_error(cmtime(i as f64 / fps), std::ptr::null_mut())
        }
        .ok()
        .map(|i| cf_retain(&*i));
        // 取得に失敗したコマは直前のコマで埋めて枚数を合わせる
        if let Some(img) = img.or_else(|| previous.clone()) {
            unsafe { dest.add_image(&img, Some(as_cf(&frame_props))) };
            previous = Some(img);
            added += 1;
        }
    }
    while added < count {
        let Some(p) = &previous else { break };
        unsafe { dest.add_image(p, Some(as_cf(&frame_props))) };
        added += 1;
    }
    if added != count || !unsafe { dest.finalize() } {
        let _ = std::fs::remove_file(&out);
        return Err("GIF の書き出しに失敗しました".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_frame_count() {
        assert_eq!(plan_frames(10.0, 15), (15.0, 150));
        let (fps, n) = plan_frames(200.0, 30);
        assert_eq!(n, 1200);
        assert!((fps - 6.0).abs() < 1e-9);
    }
}

fn as_cf(d: &NSDictionary<NSString, AnyObject>) -> &CFDictionary {
    bridge(d)
}
