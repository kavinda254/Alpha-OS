use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::{
    ffi::OsStrExt,
    fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
};
use std::path::{Path, PathBuf};

use gio::prelude::*;
use gtk::{gio, glib};

const NOFOLLOW: gio::FileQueryInfoFlags = gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS;
const COPY: gio::FileCopyFlags = gio::FileCopyFlags::NOFOLLOW_SYMLINKS;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    Skip,
    KeepBoth,
}

#[derive(Clone)]
pub struct Item {
    pub file: gio::File,
    pub identity: Option<String>,
}

impl Item {
    pub fn new(file: gio::File) -> Self {
        Self {
            file,
            identity: None,
        }
    }

    fn check(&self, cancel: &gio::Cancellable) -> Result<(), String> {
        check_cancel(cancel)?;
        if let Some(expected) = &self.identity {
            let info = self
                .file
                .query_info("id::file", NOFOLLOW, Some(cancel))
                .map_err(error)?;
            if info.attribute_string("id::file").as_deref() != Some(expected.as_str()) {
                return Err(
                    "The item changed since it was selected. Refresh and select it again.".into(),
                );
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Report {
    pub done: usize,
    pub failed: usize,
    pub details: Vec<String>,
    pub cancelled: bool,
}

impl Report {
    pub fn record(&mut self, label: impl AsRef<str>, result: Result<(), String>) {
        match result {
            Ok(()) => self.done += 1,
            Err(message) => {
                self.failed += 1;
                if self.details.len() < 8 {
                    self.details.push(format!("{} — {message}", label.as_ref()));
                }
            }
        }
    }
}

pub fn batch(
    items: &[Item],
    cancel: &gio::Cancellable,
    mut run: impl FnMut(&Item, &gio::Cancellable) -> Result<(), String>,
) -> Report {
    let mut report = Report::default();
    for item in items {
        if cancel.is_cancelled() {
            break;
        }
        let result = item.check(cancel).and_then(|()| run(item, cancel));
        if !cancel.is_cancelled() || result.is_ok() {
            report.record(item.file.parse_name(), result);
        }
    }
    report.cancelled = cancel.is_cancelled();
    report
}

pub fn transfer(
    items: &[Item],
    destination: &gio::File,
    kind: Transfer,
    conflict: Conflict,
    cancel: &gio::Cancellable,
) -> Report {
    let destination = folder(destination);
    batch(items, cancel, |item, cancel| {
        let parent = destination.as_ref().map_err(Clone::clone)?;
        let source = local_item(&item.file)?;
        let original = fs::symlink_metadata(&source).map_err(error)?;
        let kind_of_source = original.file_type();
        if kind_of_source.is_dir() && parent.starts_with(fs::canonicalize(&source).map_err(error)?)
        {
            return Err("A folder cannot be transferred into itself.".into());
        }
        let name = source.file_name().expect("non-root source");
        let target = parent.join(name);
        if kind == Transfer::Move && source == target {
            return Ok(());
        }
        if kind == Transfer::Move {
            check_cancel(cancel)?;
            match publish(&source, parent, name, kind_of_source.is_dir(), conflict) {
                Ok(()) => return Ok(()),
                Err(move_error) if move_error.raw_os_error() == Some(libc::EXDEV) => {}
                Err(move_error) => return Err(conflict_error(move_error)),
            }
        }

        if conflict == Conflict::Skip {
            check_vacant(&target)?;
        }
        let staged = Stage::new(parent)?;
        let payload = staged.path.join("data");
        let source_file = gio::File::for_path(&source);
        copy_tree(&source_file, &gio::File::for_path(&payload), cancel)?;
        item.check(cancel)?;
        let current = fs::symlink_metadata(&source).map_err(error)?;
        let snapshot = |info: &fs::Metadata| {
            (
                info.dev(),
                info.ino(),
                info.size(),
                info.mtime(),
                info.mtime_nsec(),
                info.ctime(),
                info.ctime_nsec(),
            )
        };
        if snapshot(&original) != snapshot(&current) {
            return Err("The source changed during the copy. Try again.".into());
        }
        publish(&payload, parent, name, kind_of_source.is_dir(), conflict)
            .map_err(conflict_error)?;
        if kind == Transfer::Move {
            source_file.trash(gio::Cancellable::NONE).map_err(|err| {
                format!("A copy was saved. The original could not be moved to Trash. {err}")
            })?;
        }
        Ok(())
    })
}

pub fn create(
    parent: &gio::File,
    name: &str,
    directory: bool,
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    let target = gio::File::for_path(folder(parent)?.join(filename(name)?));
    if directory {
        target.make_directory(Some(cancel)).map_err(error)
    } else {
        // A successful exclusive create is the commit point. Close even if cancellation follows.
        let output = target
            .create(gio::FileCreateFlags::NONE, Some(cancel))
            .map_err(error)?;
        output.close(gio::Cancellable::NONE).map_err(error)
    }
}

pub fn rename(item: &Item, name: &str, cancel: &gio::Cancellable) -> Result<(), String> {
    item.check(cancel)?;
    let source = local_item(&item.file)?;
    let target = source.with_file_name(filename(name)?);
    if source != target {
        rename_exclusive(&source, &target).map_err(conflict_error)?;
    }
    Ok(())
}

pub fn trash(item: &Item, cancel: &gio::Cancellable) -> Result<(), String> {
    let path = local_item(&item.file)?;
    gio::File::for_path(path).trash(Some(cancel)).map_err(error)
}

pub fn in_trash(file: &gio::File) -> bool {
    file.has_uri_scheme("trash") && file.parent().is_some()
}

pub fn restorable(file: &gio::File) -> bool {
    in_trash(file)
        && file
            .parent()
            .is_some_and(|parent| parent.uri() == "trash:///")
}

pub fn restore(item: &Item, cancel: &gio::Cancellable) -> Result<(), String> {
    if !restorable(&item.file) {
        return Err("Select an item at the top level of Trash.".into());
    }
    let info = item
        .file
        .query_info("trash::orig-path", NOFOLLOW, Some(cancel))
        .map_err(error)?;
    let original = info
        .attribute_byte_string("trash::orig-path")
        .ok_or("The original location is unavailable.")?;
    let original = Path::new(OsStr::from_bytes(original.as_bytes()));
    let (Some(parent), Some(name)) = (original.parent(), original.file_name()) else {
        return Err("The original location is invalid.".into());
    };
    if !original.is_absolute() {
        return Err("The original location is invalid.".into());
    }
    let parent = folder(&gio::File::for_path(parent))?;
    let target = parent.join(name);
    check_vacant(&target)?;
    let staged = Stage::new(&parent)?;
    let payload = staged.path.join("data");
    copy_tree(&item.file, &gio::File::for_path(&payload), cancel)?;
    item.check(cancel)?;
    rename_exclusive(&payload, &target).map_err(conflict_error)?;
    delete_trash_tree(&item.file, &gio::Cancellable::new()).map_err(|err| {
        format!("The original location was restored. A copy remains in Trash. {err}")
    })
}

pub fn delete(item: &Item, cancel: &gio::Cancellable) -> Result<(), String> {
    if in_trash(&item.file) {
        return delete_trash_tree(&item.file, cancel);
    }
    let path = local_item(&item.file)?;
    if fs::symlink_metadata(&path).map_err(error)?.is_dir() {
        // Rust's Linux removal walks directories using file descriptors and does not follow links.
        fs::remove_dir_all(path).map_err(error)
    } else {
        gio::File::for_path(path)
            .delete(Some(cancel))
            .map_err(error)
    }
}

fn delete_trash_tree(file: &gio::File, cancel: &gio::Cancellable) -> Result<(), String> {
    let mut folders = Vec::new();
    let mut next = Some(file.clone());
    while let Some(file) = next {
        check_cancel(cancel)?;
        let file_type = file
            .query_info("standard::type", NOFOLLOW, Some(cancel))
            .map_err(error)?
            .file_type();
        if file_type == gio::FileType::Directory {
            let children = file
                .enumerate_children("standard::name", NOFOLLOW, Some(cancel))
                .map_err(error)?;
            folders.push((file, children));
        } else {
            file.delete(Some(cancel)).map_err(error)?;
        }
        next = loop {
            let Some((_, children)) = folders.last() else {
                break None;
            };
            if let Some(info) = children.next_file(Some(cancel)).map_err(error)? {
                break Some(children.child(&info));
            }
            let (directory, children) = folders.pop().expect("open directory");
            children.close(gio::Cancellable::NONE).map_err(error)?;
            directory.delete(Some(cancel)).map_err(error)?;
        };
    }
    Ok(())
}

#[derive(Clone)]
pub struct Properties {
    pub text: String,
    pub mode: Option<u32>,
    identity: Option<(u64, u64)>,
}

pub fn properties(item: &Item, cancel: &gio::Cancellable) -> Result<Properties, String> {
    item.check(cancel)?;
    let info = item.file.query_info(
        "standard::type,standard::size,standard::content-type,time::modified,owner::user,owner::group",
        NOFOLLOW, Some(cancel),
    ).map_err(error)?;
    let description = match info.file_type() {
        gio::FileType::Directory => "Folder".into(),
        gio::FileType::SymbolicLink => "Symbolic link".into(),
        _ => info.content_type().map_or_else(
            || "File".into(),
            |content| gio::content_type_get_description(&content),
        ),
    };
    let mut lines = vec![item.file.parse_name().to_string(), description.to_string()];
    if info.file_type() == gio::FileType::Regular {
        lines.push(glib::format_size(info.size().max(0) as u64).to_string());
    }
    if let Some(modified) = info
        .modification_date_time()
        .and_then(|date| date.to_local().ok())
    {
        if let Ok(text) = modified.format("%x %X") {
            lines.push(format!("Modified {text}"));
        }
    }
    if let Some(owner) = info.attribute_string("owner::user") {
        let group = info
            .attribute_string("owner::group")
            .unwrap_or_else(|| "—".into());
        lines.push(format!("Owner {owner} · Group {group}"));
    }
    let stat = item
        .file
        .path()
        .and_then(|path| fs::symlink_metadata(path).ok())
        .filter(|info| info.is_file() || info.is_dir());
    let mode = stat.as_ref().map(|info| info.permissions().mode() & 0o7777);
    let identity = stat.map(|info| (info.dev(), info.ino()));
    Ok(Properties {
        text: lines.join("\n"),
        mode,
        identity,
    })
}

pub fn permissions(
    item: &Item,
    observed: &Properties,
    mode: u32,
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    item.check(cancel)?;
    let path = local_item(&item.file)?;
    // O_PATH opens an inode even when its current mode denies ordinary reads.
    // O_NOFOLLOW lets us reject symbolic links before applying chmod through the descriptor.
    let fd = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)
        .map_err(error)?;
    let stat = fd.metadata().map_err(error)?;
    if Some((stat.dev(), stat.ino())) != observed.identity || !(stat.is_file() || stat.is_dir()) {
        return Err("The item changed since Properties was opened.".into());
    }
    if mode > 0o777 {
        return Err("Enter three octal digits from 000 through 777.".into());
    }
    check_cancel(cancel)?;
    let permissions = fs::Permissions::from_mode((stat.mode() & 0o7000) | mode);
    fs::set_permissions(format!("/proc/self/fd/{}", fd.as_raw_fd()), permissions).map_err(error)
}

pub fn folder(file: &gio::File) -> Result<PathBuf, String> {
    let path = file.path().ok_or("Choose a local folder.")?;
    let path = fs::canonicalize(path).map_err(error)?;
    if !path.is_dir() {
        return Err("Choose a folder.".into());
    }
    Ok(path)
}

fn local_item(file: &gio::File) -> Result<PathBuf, String> {
    let path = file.path().ok_or("This operation requires a local item.")?;
    let name = path
        .file_name()
        .ok_or("A filesystem root cannot be modified.")?;
    let parent = path.parent().ok_or("The item has no parent folder.")?;
    Ok(fs::canonicalize(parent).map_err(error)?.join(name))
}

fn filename(name: &str) -> Result<&OsStr, String> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err("Enter a single file or folder name.".into());
    }
    Ok(OsStr::new(name))
}

fn error(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn check_cancel(cancel: &gio::Cancellable) -> Result<(), String> {
    cancel.set_error_if_cancelled().map_err(error)
}

fn check_vacant(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
        Ok(_) => Err("That name already exists. The existing item was kept.".into()),
    }
}

fn conflict_error(error: io::Error) -> String {
    if error.kind() == io::ErrorKind::AlreadyExists {
        "That name already exists. The existing item was kept.".into()
    } else {
        error.to_string()
    }
}

fn rename_exclusive(source: &Path, target: &Path) -> io::Result<()> {
    let source = CString::new(source.as_os_str().as_bytes())?;
    let target = CString::new(target.as_os_str().as_bytes())?;
    // The kernel checks for an existing destination and renames in one operation.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            target.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn publish(
    source: &Path,
    parent: &Path,
    name: &OsStr,
    directory: bool,
    conflict: Conflict,
) -> io::Result<()> {
    let first = rename_exclusive(source, &parent.join(name));
    if conflict == Conflict::Skip
        || !first
            .as_ref()
            .is_err_and(|err| err.kind() == io::ErrorKind::AlreadyExists)
    {
        return first;
    }
    let name = Path::new(name);
    for index in 2..=10_000 {
        let mut alternative = if directory {
            name.as_os_str()
        } else {
            name.file_stem().unwrap_or(name.as_os_str())
        }
        .to_os_string();
        alternative.push(format!(" ({index})"));
        if let Some(extension) = name.extension().filter(|_| !directory) {
            alternative.push(".");
            alternative.push(extension);
        }
        let result = rename_exclusive(source, &parent.join(alternative));
        if !result
            .as_ref()
            .is_err_and(|err| err.kind() == io::ErrorKind::AlreadyExists)
        {
            return result;
        }
    }
    first
}

struct Stage {
    path: PathBuf,
}

impl Stage {
    fn new(parent: &Path) -> Result<Self, String> {
        let mut name = OsString::from(".alpha-files-");
        name.push(glib::uuid_string_random().as_str());
        let path = parent.join(name);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(error)?;
        Ok(Self { path })
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn copy_tree(
    source: &gio::File,
    target: &gio::File,
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    let top = source
        .query_info("standard::type", NOFOLLOW, Some(cancel))
        .map_err(error)?;
    let mut folders = Vec::new();
    let mut next = Some((source.clone(), target.clone(), top.file_type()));
    while let Some((source, target, kind)) = next {
        check_cancel(cancel)?;
        match kind {
            gio::FileType::Directory => {
                let path = target
                    .path()
                    .ok_or("The copy staging folder must be local.")?;
                fs::DirBuilder::new()
                    .mode(0o700)
                    .create(path)
                    .map_err(error)?;
                let children = source
                    .enumerate_children("standard::name,standard::type", NOFOLLOW, Some(cancel))
                    .map_err(error)?;
                folders.push((children, target));
            }
            gio::FileType::Regular | gio::FileType::SymbolicLink => {
                source
                    .copy(&target, COPY, Some(cancel), None)
                    .map_err(error)?;
            }
            _ => return Err("Only folders, files and symbolic links can be copied.".into()),
        }
        next = loop {
            let Some((children, target)) = folders.last() else {
                break None;
            };
            if let Some(info) = children.next_file(Some(cancel)).map_err(error)? {
                break Some((
                    children.child(&info),
                    target.child(info.name()),
                    info.file_type(),
                ));
            }
            let (children, _) = folders.pop().expect("open directory");
            children.close(gio::Cancellable::NONE).map_err(error)?;
        };
    }
    Ok(())
}
