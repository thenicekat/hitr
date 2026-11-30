//! Nonactivating utility panels can join another app's fullscreen Space
//! without activating Hitr or switching back to its API workspace.

use tauri::Manager;
use tauri_nspanel::{tauri_panel, ManagerExt, WebviewWindowExt};

// Keep macro-generated AppKit imports scoped to this module.
tauri_panel! {
    panel!(UtilityPanel {
        config: {
            can_become_key_window: true,
            can_become_main_window: false,
            is_floating_panel: true,
            hides_on_deactivate: false
        }
    })
}

pub fn configure(window: &tauri::WebviewWindow) -> Result<(), String> {
    configure_window(window, false)
}

pub fn show_unlock(window: &tauri::WebviewWindow) -> Result<(), String> {
    configure_window(window, true)
}

fn configure_window(window: &tauri::WebviewWindow, focus: bool) -> Result<(), String> {
    let native = window.clone();
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    window
        .run_on_main_thread(move || {
            let _ = sender.send(configure_on_main_thread(&native, focus));
        })
        .map_err(|error| error.to_string())?;
    receiver.recv().map_err(|error| error.to_string())?
}

fn configure_on_main_thread(window: &tauri::WebviewWindow, focus: bool) -> Result<(), String> {
    use tauri_nspanel::objc2_app_kit::{NSWindowCollectionBehavior, NSWindowStyleMask};

    // Only convert a native window once, including when reopening notes.
    let panel = match window.app_handle().get_webview_panel(window.label()) {
        Ok(panel) => panel,
        Err(_) => {
            let panel = window
                .to_panel::<UtilityPanel>()
                .map_err(|error| error.to_string())?;
            let app = window.app_handle().clone();
            let label = window.label().to_string();
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                    // Restore Tauri's native class before it closes the window.
                    // Reopening the window can create a fresh panel.
                    if let Ok(panel) = app.get_webview_panel(&label) {
                        panel.to_window();
                        app.remove_webview_panel(&label);
                    }
                }
            });
            panel
        }
    };
    panel
        .add_style_mask(NSWindowStyleMask::NonactivatingPanel)
        .map_err(|error| error.to_string())?;
    panel.set_released_when_closed(false);

    let mut behavior = panel.as_panel().collectionBehavior();
    behavior.remove(
        NSWindowCollectionBehavior::Managed
            | NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::MoveToActiveSpace
            | NSWindowCollectionBehavior::FullScreenPrimary
            | NSWindowCollectionBehavior::FullScreenNone,
    );
    behavior.insert(
        NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    if tauri_nspanel::objc2::available!(macos = 13.0) {
        // These Stage Manager/fullscreen roles are mutually exclusive.
        behavior
            .remove(NSWindowCollectionBehavior::Primary | NSWindowCollectionBehavior::Auxiliary);
        behavior.insert(NSWindowCollectionBehavior::CanJoinAllApplications);
    }
    panel.set_collection_behavior(behavior);
    if focus {
        panel.set_level(tauri_nspanel::objc2_app_kit::NSModalPanelWindowLevel as i64);
    }
    // Order the configured panel into the active Space without activating Hitr.
    panel.order_front_regardless();
    if focus {
        // Tauri's set_focus activates the application and switches Spaces.
        // A nonactivating panel can take keyboard focus directly instead.
        panel.make_key_window();
    }
    Ok(())
}
