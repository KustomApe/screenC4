//! 画面上部に一瞬表示される通知

use std::cell::RefCell;

use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::{NSAnimatablePropertyContainer, NSAppearanceCustomization};
use objc2_app_kit::{
    NSAnimationContext, NSAppearance, NSAppearanceNameVibrantDark, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSColor, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSImageView,
    NSLineBreakMode, NSPanel, NSStackView, NSStatusWindowLevel, NSTextField, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSEdgeInsets};

use crate::util::{RectExt, after, mtm, ns, rect, screen_under_mouse, symbol_sized};

thread_local! {
    static CURRENT: RefCell<Option<Retained<NSPanel>>> = const { RefCell::new(None) };
}

pub fn show(message: &str) {
    show_with(message, "checkmark.circle.fill");
}

pub fn show_with(message: &str, symbol: &str) {
    let mtm = mtm();
    CURRENT.with(|c| {
        if let Some(p) = c.borrow_mut().take() {
            p.orderOut(None);
        }
    });

    let icon = NSImageView::new(mtm);
    if let Some(img) = symbol_sized(symbol, 15.0, unsafe { NSFontWeightSemibold }) {
        icon.setImage(Some(&img));
    }
    icon.setContentTintColor(Some(&NSColor::whiteColor()));
    let label = NSTextField::labelWithString(&ns(message), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
        NSFontWeightMedium
    })));
    label.setTextColor(Some(&NSColor::whiteColor()));
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
    label.setPreferredMaxLayoutWidth(420.0);

    let views: [&NSView; 2] = [&icon, &label];
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(&views), mtm);
    stack.setSpacing(8.0);
    stack.setEdgeInsets(NSEdgeInsets {
        top: 10.0,
        left: 16.0,
        bottom: 10.0,
        right: 18.0,
    });
    let size = stack.fittingSize();
    let w = size.width.min(520.0);

    let effect = NSVisualEffectView::new(mtm);
    effect.setMaterial(NSVisualEffectMaterial::HUDWindow);
    effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    effect.setState(NSVisualEffectState::Active);
    effect.setWantsLayer(true);
    if let Some(layer) = effect.layer() {
        layer.setCornerRadius(12.0);
        layer.setMasksToBounds(true);
    }
    effect.setFrame(rect(0.0, 0.0, w, size.height));
    stack.setFrame(rect(0.0, 0.0, w, size.height));
    stack.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    effect.addSubview(&stack);

    let vf = screen_under_mouse(mtm).visibleFrame();
    let frame = rect(
        vf.mid_x() - w / 2.0,
        vf.max_y() - size.height - 20.0,
        w,
        size.height,
    );
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setAppearance(
        NSAppearance::appearanceNamed(unsafe { NSAppearanceNameVibrantDark }).as_deref(),
    );
    panel.setContentView(Some(&effect));
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setLevel(NSStatusWindowLevel);
    panel.setIgnoresMouseEvents(true);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    panel.setAlphaValue(0.0);
    panel.orderFrontRegardless();
    CURRENT.with(|c| *c.borrow_mut() = Some(panel.clone()));

    fade(&panel, 1.0, 0.15, || {});
    let p = panel.clone();
    after(1.8, move || {
        let p2 = p.clone();
        fade(&p, 0.0, 0.3, move || {
            p2.orderOut(None);
            CURRENT.with(|c| {
                let mut c = c.borrow_mut();
                if c.as_ref().is_some_and(|cur| crate::util::same(cur, &p2)) {
                    *c = None;
                }
            });
        });
    });
}

/// ウィンドウの不透明度をアニメーションさせる
pub fn fade(
    window: &objc2_app_kit::NSWindow,
    to: f64,
    duration: f64,
    done: impl FnOnce() + 'static,
) {
    let w = window.retain();
    let group = RcBlock::new(move |ctx: std::ptr::NonNull<NSAnimationContext>| {
        unsafe { ctx.as_ref() }.setDuration(duration);
        w.animator().setAlphaValue(to);
    });
    let once = RefCell::new(Some(done));
    let completion = RcBlock::new(move || {
        if let Some(f) = once.borrow_mut().take() {
            f();
        }
    });
    NSAnimationContext::runAnimationGroup_completionHandler(&group, Some(&completion));
}
