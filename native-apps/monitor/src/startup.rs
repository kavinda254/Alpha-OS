use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use gio::prelude::*;
use gtk::{gio, glib};

const GROUP: &str = "Desktop Entry";
const MANAGED: &str = "X-ALPHA-Monitor-Managed";

#[derive(Clone)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub eligible: bool,
    pub managed: bool,
    source: PathBuf,
    lower: Option<PathBuf>,
}

#[derive(Clone)]
pub struct Startup {
    user: PathBuf,
    system: Vec<PathBuf>,
    desktops: Vec<String>,
}

impl Startup {
    pub fn desktop() -> Self {
        Self {
            user: glib::user_config_dir().join("autostart"),
            system: glib::system_config_dirs()
                .into_iter()
                .map(|dir| dir.join("autostart"))
                .collect(),
            desktops: std::env::var("XDG_CURRENT_DESKTOP")
                .unwrap_or_default()
                .split(':')
                .filter(|desktop| !desktop.is_empty())
                .map(str::to_owned)
                .collect(),
        }
    }

    pub fn list(&self) -> Result<Vec<Entry>, String> {
        let mut locations: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for directory in std::iter::once(&self.user).chain(&self.system) {
            let files = match fs::read_dir(directory) {
                Ok(files) => files,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            for entry in files.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if valid_id(&name) {
                    locations.entry(name).or_default().push(entry.path());
                }
            }
        }
        let mut entries = locations
            .into_iter()
            .filter_map(|(id, paths)| {
                let source = paths.first()?.clone();
                let file = read(&source).ok()?.0;
                let lower = paths.get(1).cloned();
                let inherited = lower
                    .as_deref()
                    .and_then(|path| read(path).ok().map(|(key, _)| key));
                let launch = if launchable(&file) {
                    &file
                } else {
                    inherited.as_ref().unwrap_or(&file)
                };
                let hidden = flag(&file, "Hidden");
                if !hidden && !launchable(launch) {
                    return None;
                }
                let name = file
                    .locale_string(GROUP, "Name", None)
                    .ok()
                    .or_else(|| launch.locale_string(GROUP, "Name", None).ok())
                    .map_or_else(|| id.clone(), |name| name.to_string());
                Some(Entry {
                    managed: source.starts_with(&self.user)
                        && flag(&file, MANAGED)
                        && id.starts_with("alpha-monitor-startup-"),
                    eligible: launchable(launch) && self.eligible(launch),
                    enabled: !hidden
                        && file
                            .boolean(GROUP, "X-GNOME-Autostart-enabled")
                            .unwrap_or(true),
                    id,
                    name,
                    source,
                    lower,
                })
            })
            .collect::<Vec<_>>();
        entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.clone()));
        Ok(entries)
    }

    fn eligible(&self, file: &glib::KeyFile) -> bool {
        let applies = |key| {
            file.string_list(GROUP, key).ok().map(|names| {
                names
                    .iter()
                    .any(|name| self.desktops.iter().any(|desktop| desktop == name.as_str()))
            })
        };
        applies("OnlyShowIn").unwrap_or(true)
            && !applies("NotShowIn").unwrap_or(false)
            && file
                .string(GROUP, "TryExec")
                .ok()
                .is_none_or(|command| glib::find_program_in_path(command.as_str()).is_some())
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        let entry = self
            .list()?
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or("The startup entry changed or was removed")?;
        if enabled && !entry.eligible {
            return Err("This startup entry is unavailable for the current desktop".into());
        }
        let target = self.user.join(&entry.id);
        let (mut file, etag) = read(&entry.source)?;
        if enabled && !launchable(&file) {
            let source = entry
                .lower
                .as_deref()
                .ok_or("No startup command is available")?;
            file = read(source)?.0;
        }
        file.set_boolean(GROUP, "Hidden", !enabled);
        if file
            .has_key(GROUP, "X-GNOME-Autostart-enabled")
            .unwrap_or(false)
        {
            file.set_boolean(GROUP, "X-GNOME-Autostart-enabled", enabled);
        }
        fs::create_dir_all(&self.user).map_err(|error| error.to_string())?;
        if entry.source == target {
            gio::File::for_path(target)
                .replace_contents(
                    file.to_data().as_bytes(),
                    etag.as_deref(),
                    false,
                    gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
                    gio::Cancellable::NONE,
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
        } else {
            create(&target, file.to_data().as_bytes()).map_err(|error| error.to_string())
        }
    }

    pub fn add(&self, id: &str, application: &Path) -> Result<(), String> {
        if !valid_id(id) {
            return Err("Invalid desktop application ID".into());
        }
        let managed = format!("alpha-monitor-startup-{id}");
        let entries = self.list()?;
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.id == id || entry.id == managed)
        {
            return self.set_enabled(&entry.id, true);
        }
        let (file, _) = read(application)?;
        if !launchable(&file) || !self.eligible(&file) || flag(&file, "Hidden") {
            return Err(
                "This application does not provide a startup command for the current desktop"
                    .into(),
            );
        }
        file.set_boolean(GROUP, MANAGED, true);
        // The autostart file has a new desktop ID, so launch the original Exec
        // command instead of requesting D-Bus activation under the new ID.
        if flag(&file, "DBusActivatable") {
            file.set_boolean(GROUP, "DBusActivatable", false);
        }
        file.set_boolean(GROUP, "X-GNOME-Autostart-enabled", true);
        fs::create_dir_all(&self.user).map_err(|error| error.to_string())?;
        create(&self.user.join(managed), file.to_data().as_bytes())
            .map_err(|error| error.to_string())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let entry = self
            .list()?
            .into_iter()
            .find(|entry| entry.id == id && entry.managed)
            .ok_or("Only startup entries added through ALPHA Monitor can be removed here")?;
        fs::remove_file(entry.source).map_err(|error| error.to_string())
    }
}

fn valid_id(id: &str) -> bool {
    id.ends_with(".desktop") && !id.starts_with('.') && !id.contains(['/', '\0'])
}

fn flag(file: &glib::KeyFile, key: &str) -> bool {
    file.boolean(GROUP, key).unwrap_or(false)
}

fn launchable(file: &glib::KeyFile) -> bool {
    file.string(GROUP, "Type")
        .is_ok_and(|kind| kind == "Application")
        && file
            .string(GROUP, "Exec")
            .is_ok_and(|exec| !exec.trim().is_empty())
}

fn read(path: &Path) -> Result<(glib::KeyFile, Option<glib::GString>), String> {
    let (bytes, etag) = gio::File::for_path(path)
        .load_contents(gio::Cancellable::NONE)
        .map_err(|error| error.to_string())?;
    let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
    let file = glib::KeyFile::new();
    file.load_from_data(
        text,
        glib::KeyFileFlags::KEEP_COMMENTS | glib::KeyFileFlags::KEEP_TRANSLATIONS,
    )
    .map_err(|error| error.to_string())?;
    Ok((file, etag))
}

fn create(target: &Path, contents: &[u8]) -> io::Result<()> {
    // Publish complete desktop files without replacing entries created by another tool.
    use std::os::unix::fs::OpenOptionsExt;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let suffix = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = target.with_file_name(format!(
        ".alpha-monitor-{}-{suffix}.tmp",
        std::process::id()
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let result = file
        .write_all(contents)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::hard_link(&temp, target));
    let _ = fs::remove_file(temp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_xdg_entries_and_owns_only_its_managed_files() {
        let root = glib::mkdtemp(std::env::temp_dir().join("alpha-autostart-XXXXXX")).unwrap();
        let user = root.join("user");
        let system = root.join("system");
        fs::create_dir(&system).unwrap();
        let startup = Startup {
            user: user.clone(),
            system: vec![system.clone()],
            desktops: vec!["GNOME".into()],
        };
        let data = "# Keep this comment\n[Desktop Entry]\nType=Application\nName=Test\nExec=/bin/true\nOnlyShowIn=GNOME;\n";
        let original = system.join("test.desktop");
        fs::write(&original, data).unwrap();
        startup.set_enabled("test.desktop", false).unwrap();
        assert!(!startup.list().unwrap()[0].enabled);
        assert_eq!(fs::read_to_string(&original).unwrap(), data);
        assert!(fs::read_to_string(user.join("test.desktop"))
            .unwrap()
            .contains("# Keep this comment"));
        startup.set_enabled("test.desktop", true).unwrap();
        assert!(startup.list().unwrap()[0].enabled);
        assert!(startup.remove("test.desktop").is_err());
        let new = root.join("new.desktop");
        fs::write(&new, format!("{data}DBusActivatable=true\n")).unwrap();
        startup.add("new.desktop", &new).unwrap();
        assert!(!flag(
            &read(&user.join("alpha-monitor-startup-new.desktop"))
                .unwrap()
                .0,
            "DBusActivatable"
        ));
        startup.remove("alpha-monitor-startup-new.desktop").unwrap();
        assert!(!user.join("alpha-monitor-startup-new.desktop").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
