use std::path::PathBuf;

use gio::prelude::*;
use gtk::{gio, glib};

use crate::locations::folder_label;

pub const ATTRIBUTES: &str =
    "standard::name,standard::display-name,standard::type,standard::content-type,standard::icon,standard::is-hidden,standard::is-symlink,standard::size,standard::target-uri,id::file,time::modified,time::modified-usec";

pub struct Entry {
    pub file: gio::File,
    pub label: String,
    pub search: glib::GString,
    pub sort: glib::FilenameCollationKey,
    pub directory: bool,
    pub kind: gio::FileType,
    pub content_type: Option<glib::GString>,
    pub modified: Option<i64>,
    pub hidden: bool,
    pub icon: gio::Icon,
    pub size: Option<u64>,
    pub identity: Option<String>,
    pub thumbnail: Option<crate::thumbnails::Key>,
}

impl Entry {
    pub fn from_info(
        enumerator: &gio::FileEnumerator,
        info: &gio::FileInfo,
        use_target: bool,
    ) -> Self {
        let kind = if info.has_attribute("standard::type") {
            info.file_type()
        } else {
            gio::FileType::Unknown
        };
        let shortcut = matches!(kind, gio::FileType::Shortcut | gio::FileType::Mountable);
        let file = if use_target || shortcut {
            info.attribute_string("standard::target-uri")
                .map(|uri| gio::File::for_uri(&uri))
                .unwrap_or_else(|| enumerator.child(info))
        } else {
            enumerator.child(info)
        };
        let label = info
            .attribute_string("standard::display-name")
            .map_or_else(|| folder_label(&file), |name| name.to_string());
        let directory = kind == gio::FileType::Directory || shortcut;
        let symlink = kind == gio::FileType::SymbolicLink
            || (info.has_attribute("standard::is-symlink") && info.is_symlink());
        let hidden = if info.has_attribute("standard::is-hidden") {
            info.is_hidden()
        } else {
            file.basename()
                .is_some_and(|name| name.as_os_str().as_encoded_bytes().starts_with(b"."))
        };
        let size = (kind == gio::FileType::Regular && info.has_attribute("standard::size"))
            .then(|| info.size().try_into().ok())
            .flatten();
        let thumbnail = (!symlink)
            .then(|| {
                crate::thumbnails::Key::from_file(
                    &file,
                    size,
                    (
                        info.attribute_uint64("time::modified"),
                        info.attribute_uint32("time::modified-usec"),
                    ),
                )
            })
            .flatten();
        Self {
            file,
            search: glib::casefold(&label),
            sort: glib::FilenameCollationKey::from(&label),
            label,
            directory,
            kind: if symlink {
                gio::FileType::SymbolicLink
            } else {
                kind
            },
            content_type: info.content_type(),
            modified: info
                .has_attribute("time::modified")
                .then(|| info.attribute_uint64("time::modified") as i64),
            hidden,
            icon: info
                .has_attribute("standard::icon")
                .then(|| info.icon())
                .flatten()
                .unwrap_or_else(|| icon(directory)),
            size,
            identity: (!use_target && !shortcut && !symlink)
                .then(|| info.attribute_string("id::file"))
                .flatten()
                .map(|id| id.to_string()),
            thumbnail,
        }
    }

    fn favorite(file: gio::File) -> Self {
        let label = folder_label(&file);
        Self {
            file,
            search: glib::casefold(&label),
            sort: glib::FilenameCollationKey::from(&label),
            label,
            directory: true,
            kind: gio::FileType::Directory,
            content_type: None,
            modified: None,
            hidden: false,
            icon: icon(true),
            size: None,
            identity: None,
            thumbnail: None,
        }
    }
}

fn icon(directory: bool) -> gio::Icon {
    gio::ThemedIcon::new(if directory {
        "folder"
    } else {
        "text-x-generic"
    })
    .upcast()
}

pub struct Favorites {
    pub entries: gio::ListStore,
    path: PathBuf,
    error: Option<String>,
}

impl Favorites {
    pub fn open(path: PathBuf) -> Self {
        let entries = gio::ListStore::new::<glib::BoxedAnyObject>();
        let error = match std::fs::read_to_string(&path) {
            Ok(text) => {
                for uri in text
                    .lines()
                    .filter(|line| glib::Uri::parse_scheme(line).is_some())
                {
                    let file = gio::File::for_uri(uri);
                    entries.append(&glib::BoxedAnyObject::new(Entry::favorite(file)));
                }
                None
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => Some(error.to_string()),
        };
        Self {
            entries,
            path,
            error,
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn contains(&self, file: &gio::File) -> bool {
        self.files().any(|(_, favorite)| favorite.equal(file))
    }

    pub fn files(&self) -> impl Iterator<Item = (u32, gio::File)> + '_ {
        self.entries
            .iter::<glib::BoxedAnyObject>()
            .enumerate()
            .filter_map(|(index, item)| {
                Some((index as u32, item.ok()?.borrow::<Entry>().file.clone()))
            })
    }

    pub fn toggle(&self, file: &gio::File) -> Result<(), String> {
        if let Some(error) = self.error() {
            return Err(error.into());
        }
        let mut removed = None;
        let mut data = String::new();
        for (index, favorite) in self.files() {
            if favorite.equal(file) {
                removed = Some(index);
            } else {
                data.push_str(&favorite.uri());
                data.push('\n');
            }
        }
        if removed.is_none() {
            if !crate::preferences::persistable(file) {
                return Err(
                    "This location contains details that cannot be saved as a bookmark.".into(),
                );
            }
            data.push_str(&file.uri());
            data.push('\n');
        }
        std::fs::create_dir_all(self.path.parent().expect("favorites directory"))
            .map_err(|error| error.to_string())?;
        gio::File::for_path(&self.path)
            .replace_contents(
                data.as_bytes(),
                None,
                false,
                gio::FileCreateFlags::PRIVATE,
                gio::Cancellable::NONE,
            )
            .map_err(|error| error.to_string())?;
        if let Some(index) = removed {
            self.entries.remove(index);
        } else {
            self.entries
                .append(&glib::BoxedAnyObject::new(Entry::favorite(file.clone())));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_round_trip_an_escaped_uri_and_remove_it() {
        let directory = glib::mkdtemp(std::env::temp_dir().join("alpha-favorites-XXXXXX")).unwrap();
        let path = directory.join("favorites");
        let folder = gio::File::for_path(directory.join("a folder #1"));
        Favorites::open(path.clone()).toggle(&folder).unwrap();
        let reopened = Favorites::open(path.clone());
        assert!(reopened.contains(&folder));
        reopened.toggle(&folder).unwrap();
        assert_eq!(Favorites::open(path).entries.n_items(), 0);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
