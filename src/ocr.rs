//! Vision によるテキスト認識（日本語 / 英語）

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{
    VNImageOption, VNImageRequestHandler, VNRecognizeTextRequest, VNRequest,
    VNRequestTextRecognitionLevel,
};

use crate::util::{SendBox, ns, on_main};

pub fn recognize(image: &CGImage, cb: impl FnOnce(Result<String, String>) + 'static) {
    let img = SendBox(crate::util::cf_retain(image));
    let cb = SendBox(cb);
    std::thread::spawn(move || {
        let img = img;
        let result = recognize_sync(&img.0);
        on_main(move || {
            let cb = cb;
            (cb.0)(result)
        });
    });
}

pub fn recognize_sync(image: &CGImage) -> Result<String, String> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    request.setUsesLanguageCorrection(true);
    let langs: Vec<Retained<NSString>> = vec![ns("ja-JP"), ns("en-US")];
    request.setRecognitionLanguages(&NSArray::from_retained_slice(&langs));
    let options: Retained<NSDictionary<VNImageOption, AnyObject>> = NSDictionary::new();
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &options,
        )
    };
    let req: &VNRequest = &request;
    handler
        .performRequests_error(&NSArray::from_slice(&[req]))
        .map_err(|e| e.localizedDescription().to_string())?;
    let lines: Vec<String> = request
        .results()
        .map(|obs| {
            obs.iter()
                .filter_map(|o| {
                    o.topCandidates(1)
                        .firstObject()
                        .map(|c| c.string().to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(lines.join("\n"))
}
