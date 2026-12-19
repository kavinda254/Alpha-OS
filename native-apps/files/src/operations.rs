use std::collections::HashSet;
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

pub mod archives;
pub mod streaming;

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
    Ask,
}

#[derive(Clone)]
pub struct Item {
    pub file: gio::File,
    pub identity: Option<String>,
    pub directory: bool,
}

impl Item {
    pub fn new(file: gio::File) -> Self {
        Self {
            file,
            identity: None,
            directory: false,
        }
    }

    pub(crate) fn check(&self, cancel: &gio::Cancellable) -> Result<(), String> {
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
    pub skipped: usize,
    pub details: Vec<String>,
    pub cancelled: bool,
    pub transferred: Vec<gio::File>,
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

#[cfg(test)]
pub fn transfer(
    items: &[Item],
    destination: &gio::File,
    kind: Transfer,
    conflict: Conflict,
    cancel: &gio::Cancellable,
) -> Report {
    let control = streaming::Control::with_cancel(cancel.clone());
    streaming::run(items, destination, kind, conflict, &control)
}

pub fn patterned_names(items: &[Item], pattern: &str) -> Result<Vec<OsString>, String> {
    enum Part<'a> {
        Literal(&'a str),
        Stem,
        Extension,
        Number,
    }

    let mut parts = Vec::new();
    let mut rest = pattern;
    while let Some(index) = rest.find(['{', '}']) {
        let (literal, token) = rest.split_at(index);
        parts.push(Part::Literal(literal));
        if token.starts_with("{{") || token.starts_with("}}") {
            parts.push(Part::Literal(&token[..1]));
            rest = &token[2..];
            continue;
        }
        if token.starts_with('}') {
            return Err("Use matching braces around pattern fields.".into());
        }
        let (field, tail) = token[1..]
            .split_once('}')
            .ok_or("Close each pattern field with a brace.")?;
        parts.push(match field {
            "name" => Part::Stem,
            "ext" => Part::Extension,
            "number" => Part::Number,
            _ => return Err(format!("Unknown pattern field: {{{field}}}")),
        });
        rest = tail;
    }
    parts.push(Part::Literal(rest));

    let digits = items.len().to_string().len().max(3);
    let mut targets = HashSet::new();
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let source = item
                .file
                .path()
                .ok_or("Smart Rename requires local files.")?;
            let basename = source.file_name().ok_or("An item has no filename.")?;
            let number = format!("{:0digits$}", index + 1);
            let mut target = OsString::new();
            for part in &parts {
                match part {
                    Part::Literal(text) => target.push(text),
                    Part::Stem => target.push(if item.directory {
                        basename
                    } else {
                        source.file_stem().unwrap_or(basename)
                    }),
                    Part::Extension => {
                        if let Some(extension) = source.extension().filter(|_| !item.directory) {
                            target.push(".");
                            target.push(extension);
                        }
                    }
                    Part::Number => target.push(&number),
                }
            }
            checked_filename(&target)?;
            if !targets.insert(source.with_file_name(&target)) {
                return Err("Two items would have the same name.".into());
            }
            Ok(target)
        })
        .collect()
}

pub fn batch_rename(
    items: &[Item],
    names: &[OsString],
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    if items.len() != names.len() {
        return Err("Every selected item needs a new name.".into());
    }
    let mut targets = HashSet::new();
    let mut plan = Vec::new();
    for (item, name) in items.iter().zip(names) {
        item.check(cancel)?;
        let source = local_item(&item.file)?;
        let target = source.with_file_name(checked_filename(name)?);
        if !targets.insert(target.clone()) {
            return Err("Two items would have the same name.".into());
        }
        if source != target {
            check_vacant(&target)?;
            plan.push((item, source, target));
        }
    }
    let mut done = Vec::new();
    for (item, source, target) in &plan {
        let result = item
            .check(cancel)
            .and_then(|()| rename_exclusive(source, target).map_err(conflict_error));
        if let Err(mut failure) = result {
            for (original, renamed) in done.into_iter().rev() {
                if let Err(err) = rename_exclusive(renamed, original) {
                    failure.push_str(&format!(
                        "\n{} remains at its new name. {err}",
                        renamed.display()
                    ));
                }
            }
            return Err(failure);
        }
        done.push((source.as_path(), target.as_path()));
    }
    Ok(())
}

pub fn checksum(item: &Item, cancel: &gio::Cancellable) -> Result<String, String> {
    item.check(cancel)?;
    let path = local_item(&item.file)?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(error)?;
    checksum_file(&mut file, &mut vec![0; 256 * 1024], cancel)
}

pub(crate) fn checksum_file(
    file: &mut fs::File,
    buffer: &mut [u8],
    cancel: &gio::Cancellable,
) -> Result<String, String> {
    use std::io::Read;
    let original = file.metadata().map_err(error)?;
    if !original.is_file() {
        return Err("Choose a regular file.".into());
    }
    let mut digest =
        glib::Checksum::new(glib::ChecksumType::Sha256).ok_or("SHA-256 is unavailable.")?;
    loop {
        check_cancel(cancel)?;
        let count = file.read(buffer).map_err(error)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let final_info = file.metadata().map_err(error)?;
    if original.len() != final_info.len()
        || original.modified().ok() != final_info.modified().ok()
        || (original.ctime(), original.ctime_nsec())
            != (final_info.ctime(), final_info.ctime_nsec())
    {
        return Err("The file changed while its checksum was calculated.".into());
    }
    digest
        .string()
        .map(|text| text.to_string())
        .ok_or("Could not calculate SHA-256.".into())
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
    checked_filename(OsStr::new(name))
}

fn checked_filename(name: &OsStr) -> Result<&OsStr, String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.as_bytes().iter().any(|byte| matches!(byte, b'/' | 0))
    {
        return Err("Enter a single file or folder name.".into());
    }
    Ok(name)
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
    if conflict != Conflict::KeepBoth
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
