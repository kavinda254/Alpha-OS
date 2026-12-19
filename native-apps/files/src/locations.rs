use std::path::Path;

use gio::prelude::*;
use gtk::{gio, glib};

#[derive(Clone)]
pub enum Location {
    Folder(gio::File),
    Favorites,
}

impl PartialEq for Location {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Folder(left), Self::Folder(right)) => left.equal(right),
            (Self::Favorites, Self::Favorites) => true,
            _ => false,
        }
    }
}

impl Location {
    pub fn home() -> Self {
        Self::Folder(gio::File::for_path(glib::home_dir()))
    }

    pub fn label(&self) -> String {
        match self {
            Self::Folder(file) => folder_label(file),
            Self::Favorites => "Favorites".into(),
        }
    }

    pub fn from_address(text: &str, current: &Self) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }
        let home = glib::home_dir();
        let folder = match text {
            "~" => gio::File::for_path(home),
            text if text.starts_with("~/") => gio::File::for_path(home.join(&text[2..])),
            text if glib::Uri::parse_scheme(text).is_some() => gio::File::for_uri(text),
            text if Path::new(text).is_absolute() => gio::File::for_path(text),
            text => match current {
                Self::Folder(folder) => folder.resolve_relative_path(text),
                Self::Favorites => gio::File::for_path(home.join(text)),
            },
        };
        Some(Self::Folder(folder))
    }
}

pub fn folder_label(file: &gio::File) -> String {
    match file.uri().as_str() {
        "recent:///" => "Recent".into(),
        "trash:///" => "Trash".into(),
        "network:///" => "Network".into(),
        _ if file.path().is_some_and(|path| path == glib::home_dir()) => "Home".into(),
        _ => file
            .basename()
            .filter(|name| name != Path::new("/"))
            .map_or_else(
                || file.parse_name().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
    }
}

pub fn network_scheme(scheme: &str) -> bool {
    matches!(
        scheme,
        "smb" | "sftp" | "dav" | "davs" | "ftp" | "ftps" | "afp" | "nfs"
    )
}

pub struct Place {
    pub label: &'static str,
    pub icon: &'static str,
    pub location: Location,
}

pub fn sidebar() -> Vec<Place> {
    let place = |label, icon, location| Place {
        label,
        icon,
        location,
    };
    let xdg = |label, icon, directory| {
        let path =
            glib::user_special_dir(directory).unwrap_or_else(|| glib::home_dir().join(label));
        place(label, icon, Location::Folder(gio::File::for_path(path)))
    };
    use glib::UserDirectory::*;
    vec![
        place("Home", "user-home-symbolic", Location::home()),
        place(
            "Recent",
            "document-open-recent-symbolic",
            Location::Folder(gio::File::for_uri("recent:///")),
        ),
        place("Favorites", "starred-symbolic", Location::Favorites),
        xdg("Desktop", "user-desktop-symbolic", Desktop),
        xdg("Documents", "folder-documents-symbolic", Documents),
        xdg("Downloads", "folder-download-symbolic", Downloads),
        xdg("Pictures", "folder-pictures-symbolic", Pictures),
        xdg("Music", "folder-music-symbolic", Music),
        xdg("Videos", "folder-videos-symbolic", Videos),
        place(
            "Trash",
            "user-trash-symbolic",
            Location::Folder(gio::File::for_uri("trash:///")),
        ),
        place(
            "Network",
            "network-workgroup-symbolic",
            Location::Folder(gio::File::for_uri("network:///")),
        ),
    ]
}

pub struct History {
    locations: Vec<Location>,
    index: usize,
}

impl History {
    pub fn new(initial: Location) -> Self {
        Self {
            locations: vec![initial],
            index: 0,
        }
    }

    pub fn current(&self) -> &Location {
        &self.locations[self.index]
    }

    pub fn visit(&mut self, location: Location) {
        if self.current() != &location {
            self.locations.truncate(self.index + 1);
            self.locations.push(location);
            self.index += 1;
        }
    }

    pub fn can_step(&self, offset: isize) -> bool {
        self.index
            .checked_add_signed(offset)
            .is_some_and(|index| index < self.locations.len())
    }

    pub fn step(&mut self, offset: isize) -> bool {
        if self.can_step(offset) {
            self.index = self.index.saturating_add_signed(offset);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_virtual_locations_and_discards_the_forward_branch() {
        let home = Location::home();
        let mut history = History::new(home.clone());
        history.visit(Location::Favorites);
        history.visit(Location::Favorites);
        assert!(history.step(-1));
        assert!(history.current() == &home);
        let trash = Location::Folder(gio::File::for_uri("trash:///"));
        history.visit(trash);
        assert!(!history.step(1));
        assert!(history.step(-1));
        assert!(!history.step(-1));
    }

    #[test]
    fn address_resolves_spaces_relative_paths_and_file_uris() {
        let folder = Location::Folder(gio::File::for_path("/tmp/alpha"));
        let expected = Some(Location::Folder(gio::File::for_path("/tmp/another folder")));
        assert!(Location::from_address("../another folder", &folder) == expected);
        assert!(Location::from_address("file:///tmp/another%20folder", &folder) == expected);
        assert!(Location::from_address("  ", &folder).is_none());
    }
}
