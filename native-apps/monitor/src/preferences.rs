use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gio::prelude::*;
use gtk::{gio, glib};

pub const PERIODS: [u64; 3] = [1, 2, 5];
const MEDIA: &str = "org.gnome.settings-daemon.plugins.media-keys";
const CUSTOM: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const ID: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/alpha-monitor/";
pub const ACCEL: &str = "<Control><Shift>Escape";

pub fn path() -> PathBuf {
    glib::user_config_dir().join("alpha-monitor/refresh-seconds")
}

pub fn refresh_rate() -> Duration {
    let rate = fs::read_to_string(path())
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|value| PERIODS.contains(value))
        .unwrap_or(PERIODS[0]);
    Duration::from_secs(rate)
}

pub fn save_rate(seconds: u64) -> Result<(), String> {
    if !PERIODS.contains(&seconds) {
        return Err("Unsupported refresh interval".into());
    }
    let path = path();
    fs::create_dir_all(path.parent().expect("configuration directory"))
        .map_err(|error| error.to_string())?;
    gio::File::for_path(path)
        .replace_contents(
            seconds.to_string().as_bytes(),
            None,
            false,
            gio::FileCreateFlags::PRIVATE,
            gio::Cancellable::NONE,
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub fn settings(schema: &str) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    Some(gio::Settings::new_full(
        &schema,
        gio::SettingsBackend::NONE,
        None,
    ))
}

fn same_accelerator(a: &str) -> bool {
    gtk::accelerator_parse(a).is_some_and(|a| Some(a) == gtk::accelerator_parse(ACCEL))
}

pub fn install_shortcut(executable: &Path) -> Result<(), String> {
    let source = gio::SettingsSchemaSource::default().ok_or("GNOME settings are unavailable")?;
    let schema = source
        .lookup(CUSTOM, true)
        .ok_or("GNOME custom shortcuts are unavailable")?;
    let media = settings(MEDIA).ok_or("GNOME desktop shortcuts are unavailable")?;
    let paths = media.strv("custom-keybindings");
    let custom =
        |path: &str| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, Some(path));
    let owned = custom(ID);
    let command = glib::shell_quote(executable).to_string_lossy().into_owned();
    if paths.iter().any(|path| path == ID) {
        if owned.string("command") == command && same_accelerator(&owned.string("binding")) {
            return Ok(());
        }
        return Err("An existing shortcut already uses ALPHA Monitor’s settings path".into());
    }
    if !owned.string("command").is_empty() || !owned.string("binding").is_empty() {
        return Err("An existing shortcut already uses ALPHA Monitor’s settings path".into());
    }
    for path in &paths {
        if same_accelerator(&custom(path).string("binding")) {
            return Err("Ctrl+Shift+Esc is already assigned to another shortcut".into());
        }
    }
    for id in [
        MEDIA,
        "org.gnome.desktop.wm.keybindings",
        "org.gnome.mutter.keybindings",
        "org.gnome.mutter.wayland.keybindings",
        "org.gnome.shell.keybindings",
        "org.alpha.desktop",
    ] {
        let Some(schema) = source.lookup(id, true) else {
            continue;
        };
        let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
        for key in schema.list_keys() {
            let value = settings.value(&key);
            let in_use = value
                .get::<Vec<String>>()
                .is_some_and(|bindings| bindings.iter().any(|binding| same_accelerator(binding)))
                || value
                    .get::<String>()
                    .is_some_and(|binding| same_accelerator(&binding));
            if in_use {
                return Err("Ctrl+Shift+Esc is already assigned to a desktop action".into());
            }
        }
    }
    if !media.is_writable("custom-keybindings")
        || ["name", "command", "binding"]
            .iter()
            .any(|key| !owned.is_writable(key))
    {
        return Err("Desktop shortcut settings are locked".into());
    }
    owned.delay();
    let update = owned
        .set_string("name", "ALPHA Monitor")
        .and_then(|()| owned.set_string("command", &command))
        .and_then(|()| owned.set_string("binding", ACCEL));
    if let Err(error) = update {
        owned.revert();
        return Err(error.to_string());
    }
    let mut new_paths: Vec<String> = media
        .strv("custom-keybindings")
        .iter()
        .map(|path| path.to_string())
        .collect();
    if new_paths.iter().any(|path| path == ID) {
        owned.revert();
        return Err("Desktop shortcuts changed during setup".into());
    }
    owned.apply();
    new_paths.push(ID.into());
    if let Err(error) = media.set_strv("custom-keybindings", new_paths) {
        for key in ["name", "command", "binding"] {
            owned.reset(key);
        }
        owned.apply();
        return Err(error.to_string());
    }
    Ok(())
}
