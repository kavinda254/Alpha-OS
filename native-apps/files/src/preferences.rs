use std::path::{Path, PathBuf};

use gio::prelude::*;
use gtk::{gio, glib};

use crate::locations::Location;

pub const COLORS: &[(&str, &str)] = &[
    ("Default", ""),
    ("Blue", "folder-blue"),
    ("Green", "folder-green"),
    ("Amber", "folder-amber"),
    ("Pink", "folder-pink"),
    ("Purple", "folder-purple"),
];

pub struct Preferences {
    root: PathBuf,
    places: glib::KeyFile,
    marks: glib::KeyFile,
}

#[derive(Clone)]
pub struct TabState {
    pub left: Location,
    pub right: Option<Location>,
    pub right_active: bool,
}

impl Preferences {
    pub fn new(root: PathBuf) -> Self {
        let places = read(&root.join("sidebar.ini"));
        let marks = read(&root.join("folders.ini"));
        Self {
            root,
            places,
            marks,
        }
    }

    pub fn place_visibility(&self, label: &str) -> bool {
        self.places.boolean("Visibility", label).unwrap_or(true)
    }

    pub fn set_place_visibility(&self, label: &str, value: bool) -> Result<(), String> {
        self.places.set_boolean("Visibility", label, value);
        write(&self.root.join("sidebar.ini"), &self.places)
    }

    pub fn bookmarks_visible(&self) -> bool {
        self.place_visibility("Bookmarks")
    }

    pub fn devices_visible(&self) -> bool {
        self.place_visibility("Devices")
    }

    pub fn order(&self, labels: impl Iterator<Item = &'static str>) -> Vec<&'static str> {
        let mut labels: Vec<_> = labels.collect();
        let saved = self.places.string("Sidebar", "order").unwrap_or_default();
        let mut ordered = Vec::new();
        for label in saved.split('|') {
            if let Some(index) = labels.iter().position(|candidate| *candidate == label) {
                ordered.push(labels.remove(index));
            }
        }
        ordered.extend(labels);
        ordered
    }

    pub fn set_order(&self, labels: &[&str]) -> Result<(), String> {
        self.places
            .set_string("Sidebar", "order", &labels.join("|"));
        write(&self.root.join("sidebar.ini"), &self.places)
    }

    pub fn decoration(&self, file: &gio::File) -> (String, usize) {
        let group = mark_key(file);
        let label = self
            .marks
            .string(&group, "label")
            .unwrap_or_default()
            .to_string();
        let color = self.marks.integer(&group, "color").unwrap_or(0);
        (
            label,
            usize::try_from(color)
                .ok()
                .filter(|&i| i < COLORS.len())
                .unwrap_or(0),
        )
    }

    pub fn decorate(&self, file: &gio::File, label: &str, color: usize) -> Result<(), String> {
        let group = mark_key(file);
        if label.is_empty() && color == 0 {
            let _ = self.marks.remove_group(&group);
        } else {
            self.marks.set_string(&group, "label", label);
            self.marks.set_integer(&group, "color", color as i32);
        }
        write(&self.root.join("folders.ini"), &self.marks)
    }

    pub fn session(&self) -> (Vec<TabState>, usize) {
        let data = read(&self.root.join("session.ini"));
        let length = data.integer("Session", "count").unwrap_or(0).clamp(0, 64);
        let current = data.integer("Session", "active").unwrap_or(0).max(0) as usize;
        let mut tabs = Vec::new();
        for i in 0..length {
            let key = format!("Tab {i}");
            tabs.push(TabState {
                left: data
                    .string(&key, "left")
                    .ok()
                    .and_then(|uri| decode(&uri))
                    .unwrap_or_else(Location::home),
                right: data.string(&key, "right").ok().and_then(|uri| decode(&uri)),
                right_active: data.boolean(&key, "right-active").unwrap_or(false),
            });
        }
        (tabs, current)
    }

    pub fn save_session(&self, tabs: &[TabState], selected: usize) -> Result<(), String> {
        if tabs.is_empty() {
            return Ok(());
        }
        let first = selected
            .saturating_sub(63)
            .min(tabs.len().saturating_sub(1));
        let tabs = &tabs[first..tabs.len().min(first + 64)];
        let data = glib::KeyFile::new();
        data.set_integer("Session", "count", tabs.len() as i32);
        data.set_integer("Session", "active", selected.saturating_sub(first) as i32);
        for (i, tab) in tabs.iter().enumerate() {
            let key = format!("Tab {i}");
            if let Some(location) = encode(&tab.left) {
                data.set_string(&key, "left", &location);
            }
            if let Some(location) = tab.right.as_ref().and_then(encode) {
                data.set_string(&key, "right", &location);
                data.set_boolean(&key, "right-active", tab.right_active);
            }
        }
        write(&self.root.join("session.ini"), &data)
    }
}

pub fn persistable(file: &gio::File) -> bool {
    !crate::desktop::shield_path(file)
        && glib::Uri::parse(&file.uri(), glib::UriFlags::HAS_PASSWORD).is_ok_and(|uri| {
            uri.password().is_none() && uri.query().is_none() && uri.fragment().is_none()
        })
}

fn encode(location: &Location) -> Option<String> {
    match location {
        Location::Favorites => Some("favorites:".into()),
        Location::Folder(file) if persistable(file) => Some(file.uri().to_string()),
        _ => None,
    }
}

fn decode(uri: &str) -> Option<Location> {
    if uri == "favorites:" {
        return Some(Location::Favorites);
    }
    glib::Uri::parse_scheme(uri)?;
    let file = gio::File::for_uri(uri);
    persistable(&file).then_some(Location::Folder(file))
}

fn mark_key(file: &gio::File) -> String {
    glib::uri_escape_string(&file.uri(), None::<&str>, false).to_string()
}

fn read(path: &Path) -> glib::KeyFile {
    let data = glib::KeyFile::new();
    let _ = data.load_from_file(path, glib::KeyFileFlags::NONE);
    data
}

fn write(path: &Path, data: &glib::KeyFile) -> Result<(), String> {
    let body = data.to_data();
    if std::fs::read(path).is_ok_and(|old| old == body.as_bytes()) {
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().expect("preference directory"))
        .map_err(|err| err.to_string())?;
    gio::File::for_path(path)
        .replace_contents(
            body.as_bytes(),
            None,
            false,
            gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
            gio::Cancellable::NONE,
        )
        .map(|_| ())
        .map_err(|err| err.to_string())
}
