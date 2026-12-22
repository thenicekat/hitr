use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

#[derive(Default)]
struct Installer(Mutex<()>);

fn is_installable_bundle() -> bool {
    // Source and debug runs use a standalone executable under target/.
    !cfg!(debug_assertions)
        && std::env::current_exe()
            .ok()
            .and_then(|path| path.ancestors().nth(3).map(std::path::Path::to_path_buf))
            .is_some_and(|bundle| bundle.extension().is_some_and(|ext| ext == "app"))
}

async fn find_update(app: &AppHandle) -> Result<Option<tauri_plugin_updater::Update>, String> {
    use tauri_plugin_updater::UpdaterExt;
    app.updater_builder()
        .timeout(std::time::Duration::from_secs(30))
        // Divide the connect budget across resolved addresses instead of letting
        // one unreachable address consume the entire request deadline.
        // The plugin also carries this client configuration into downloads.
        .configure_client(|client| client.connect_timeout(std::time::Duration::from_secs(10)))
        .build()
        .map_err(update_error)?
        .check()
        .await
        .map_err(update_error)
}

fn update_error(error: tauri_plugin_updater::Error) -> String {
    match &error {
        tauri_plugin_updater::Error::Reqwest(error) if error.is_timeout() => {
            "GitHub took too long to respond. Try again, or download the latest Hitr release manually."
                .into()
        }
        tauri_plugin_updater::Error::Reqwest(error) if error.is_connect() => {
            "Could not connect to GitHub. Check your connection and try again.".into()
        }
        _ => error.to_string(),
    }
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(Installer::default());
    app.handle()
        .plugin(tauri_plugin_updater::Builder::new().build())?;
    let menu = tauri::menu::Menu::default(app.handle())?;
    let items = menu.items()?;
    let app_menu = items
        .first()
        .and_then(|item| item.as_submenu())
        .ok_or("macOS application menu not found")?;
    let check = tauri::menu::MenuItem::with_id(
        app,
        "check-for-updates",
        "Check for Updates…",
        true,
        None::<&str>,
    )?;
    app_menu.insert(&check, 1)?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        if event.id().as_ref() == "check-for-updates" {
            check_in_background(app.clone(), true);
        }
    });
    let app = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        loop {
            check_in_background(app.clone(), false);
            tokio::time::sleep(std::time::Duration::from_secs(24 * 60 * 60)).await;
        }
    });
    Ok(())
}

fn check_in_background(app: AppHandle, manual: bool) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

    tauri::async_runtime::spawn(async move {
        if !is_installable_bundle() {
            if manual {
                app.dialog()
                    .message("Update checks are available in an installed Hitr app.")
                    .title("Check for Updates")
                    .show(|_| {});
            }
            return;
        }
        match find_update(&app).await {
            Ok(Some(update)) => {
                let version = update.version;
                let callback_app = app.clone();
                app.dialog()
                    .message(format!(
                        "Hitr {version} is available. Update and restart now?"
                    ))
                    .title("Update Available")
                    .buttons(MessageDialogButtons::OkCancelCustom(
                        "Update and Restart".into(),
                        "Later".into(),
                    ))
                    .show(move |install| {
                        if install {
                            tauri::async_runtime::spawn(async move {
                                if let Err(error) = install_update(&callback_app, &version).await {
                                    callback_app
                                        .dialog()
                                        .message(format!("Update failed: {error}"))
                                        .title("Update Failed")
                                        .show(|_| {});
                                }
                            });
                        }
                    });
            }
            Ok(None) if manual => app
                .dialog()
                .message("Hitr is up to date.")
                .title("Check for Updates")
                .show(|_| {}),
            Err(error) if manual => app
                .dialog()
                .message(format!("Could not check for updates: {error}"))
                .title("Update Check Failed")
                .show(|_| {}),
            _ => {}
        }
    });
}

async fn install_update(app: &AppHandle, version: &str) -> Result<(), String> {
    let installer = app.state::<Installer>();
    let _guard = installer
        .0
        .try_lock()
        .map_err(|_| "An update is already running.")?;

    if is_installable_bundle() {
        let update = find_update(app)
            .await?
            .filter(|update| update.version == version)
            .ok_or("This update is no longer available. Restart Hitr to check again.")?;
        update
            .download_and_install(|_, _| {}, || {})
            .await
            .map_err(update_error)?;
        app.restart();
    }

    Err("Updates are available for installed macOS app bundles.".into())
}
