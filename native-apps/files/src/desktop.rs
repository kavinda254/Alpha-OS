use std::path::Path;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::{operations::Item, Files, APP_ID};

const DIRECTORY: &str = "inode/directory";
const FUSION: &str = "alpha-standard-fusion.desktop";

pub fn settings() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup("org.alpha.desktop", true)?;
    Some(gio::Settings::new_full(
        &schema,
        gio::SettingsBackend::NONE,
        None,
    ))
}

pub fn launch(id: &str, files: &[gio::File]) -> Result<(), String> {
    let app = gio::DesktopAppInfo::new(id).ok_or("This ALPHA desktop component is unavailable.")?;
    app.launch(files, gio::AppLaunchContext::NONE)
        .map_err(|error| error.to_string())
}

pub fn reviewable(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "exe" | "msi" | "apk" | "deb" | "appimage" | "flatpak" | "flatpakref"
            )
        })
}

pub fn review(file: &gio::File) -> Result<(), String> {
    if !file.path().is_some_and(|path| reviewable(&path)) {
        return Err("Copy the installer to a local folder and open it with ALPHA Fusion.".into());
    }
    launch(FUSION, std::slice::from_ref(file))
}

pub fn send_phone(item: &Item) -> Result<(), String> {
    let path = item.file.path().ok_or("Select a local regular file.")?;
    gio::Subprocess::newv(
        &[
            "/usr/bin/python3".as_ref(),
            "/usr/share/alpha-standard/experience.py".as_ref(),
            "Connect".as_ref(),
            path.as_os_str(),
        ],
        gio::SubprocessFlags::NONE,
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn is_files(app: &gio::AppInfo) -> bool {
    app.id()
        .is_some_and(|id| id.as_str() == format!("{APP_ID}.desktop"))
}

fn fallback(settings: Option<&gio::Settings>) -> Option<gio::AppInfo> {
    let current = gio::AppInfo::default_for_type(DIRECTORY, false).filter(|app| !is_files(app));
    let saved = settings
        .and_then(|settings| {
            gio::DesktopAppInfo::new(&settings.string("files-fallback")).map(|app| app.upcast())
        })
        .filter(|app| !is_files(app));
    current.or(saved).or_else(|| {
        ["nemo.desktop", "org.gnome.Nautilus.desktop"]
            .iter()
            .find_map(|id| gio::DesktopAppInfo::new(id).map(|app| app.upcast()))
    })
}

pub fn open_fallback(folder: gio::File) -> Result<(), String> {
    let settings = settings();
    fallback(settings.as_ref())
        .ok_or("No fallback file manager is available.")?
        .launch(&[folder], gio::AppLaunchContext::NONE)
        .map_err(|error| error.to_string())
}

pub fn default_dialog(files: &Files) {
    let Some(window) = files.file_ui.parent() else {
        return;
    };
    let result = (|| {
        let settings = settings()
            .filter(|settings| {
                settings
                    .settings_schema()
                    .is_some_and(|schema| schema.has_key("files-fallback"))
            })
            .ok_or("ALPHA desktop integration is unavailable.")?;
        let native = gio::DesktopAppInfo::new(&format!("{APP_ID}.desktop"))
            .ok_or("Install the ALPHA Files package to change the default.")?;
        let previous = fallback(Some(&settings)).ok_or("Install a fallback file manager first.")?;
        let current = gio::AppInfo::default_for_type(DIRECTORY, false);
        let restoring = current.as_ref().is_some_and(is_files);
        let chosen = if restoring {
            previous.display_name()
        } else {
            native.display_name()
        };
        let dialog = adw::MessageDialog::new(
            Some(&window),
            Some("Default File Manager"),
            Some(&format!("Open folders with {chosen} for this account?")),
        );
        dialog.set_widget_name("files-default-dialog");
        dialog.add_responses(&[("cancel", "Cancel"), ("apply", "Set Default")]);
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("cancel"));
        let window = window.downgrade();
        dialog.connect_response(Some("apply"), move |_, _| {
            let result = if restoring {
                previous
                    .set_as_default_for_type(DIRECTORY)
                    .map_err(|error| error.to_string())
            } else {
                previous
                    .id()
                    .ok_or("The fallback has no desktop launcher.".to_string())
                    .and_then(|id| {
                        settings
                            .set_string("files-fallback", &id)
                            .map_err(|error| error.to_string())
                    })
                    .and_then(|()| {
                        native
                            .set_as_default_for_type(DIRECTORY)
                            .map_err(|error| error.to_string())
                    })
            };
            if let (Err(error), Some(window)) = (result, window.upgrade()) {
                let error = adw::MessageDialog::new(
                    Some(&window),
                    Some("Could not change the default"),
                    Some(&error),
                );
                error.add_response("close", "Close");
                error.set_close_response("close");
                error.present();
            }
        });
        dialog.present();
        Ok::<(), &str>(())
    })();
    if let Err(error) = result {
        files.file_ui.message(error);
    }
}

pub fn sync_accent(window: &adw::ApplicationWindow) {
    let Some(settings) = settings().filter(|settings| {
        settings
            .settings_schema()
            .is_some_and(|schema| schema.has_key("files-accent"))
    }) else {
        return;
    };
    let update = |settings: &gio::Settings, window: &adw::ApplicationWindow| {
        let accent = match settings.string("files-accent").as_str() {
            "royal" => alpha_design::Accent::Royal,
            "cyan" => alpha_design::Accent::Cyan,
            _ => alpha_design::Accent::Electric,
        };
        alpha_design::set_accent(window, accent);
    };
    update(&settings, window);
    let weak = window.downgrade();
    let signal = settings.connect_changed(Some("files-accent"), move |settings, _| {
        if let Some(window) = weak.upgrade() {
            update(settings, &window);
        }
    });
    let signal = std::cell::Cell::new(Some(signal));
    window.connect_destroy(move |_| {
        if let Some(signal) = signal.take() {
            settings.disconnect(signal);
        }
    });
}

pub fn shield_path(file: &gio::File) -> bool {
    let root = glib::user_data_dir().join("alpha/shield");
    file.path().is_some_and(|path| {
        path.starts_with(&root)
            || path
                .canonicalize()
                .is_ok_and(|path| path.starts_with(&root))
    })
}
