//! The Tauri sidebar material samples behind the window, including on pre-26
//! systems. On Tahoe the web view itself is the content of one glass surface.
//! Opaque editor pixels hide the material, keeping it out of code and secrets.
use objc2_app_kit::{NSGlassEffectView, NSGlassEffectViewStyle, NSView};
use tauri_nspanel::objc2::{available, MainThreadMarker};

pub fn install(window: &tauri::WebviewWindow) {
    if !available!(macos = 26.0) {
        return;
    }
    // Called once per new main window. Preserve Wry's parent view: it owns
    // the traffic lights, fullscreen handling and the vibrancy underlay.
    let _ = window.with_webview(|platform| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: Tauri supplies a live WKWebView (an NSView subclass) for
        // this main-thread callback. Wry retains it throughout reparenting.
        let web = unsafe { &*platform.inner().cast::<NSView>() };
        // SAFETY: the window and its content view are alive for this callback.
        let Some(parent) = (unsafe { web.superview() }) else {
            return;
        };
        let glass = NSGlassEffectView::new(mtm);
        glass.setFrame(web.frame());
        glass.setAutoresizingMask(web.autoresizingMask());
        glass.setStyle(NSGlassEffectViewStyle::Clear);
        glass.setCornerRadius(16.);
        parent.replaceSubview_with(web, &glass);
        glass.setContentView(Some(web));
        if let Some(window) = web.window() {
            window.makeFirstResponder(Some(web));
        }
    });
}
