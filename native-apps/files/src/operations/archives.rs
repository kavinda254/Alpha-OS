//! libarchive decodes entry data. All filesystem writes are performed by Files.

use std::collections::HashSet;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::io::{Read, Write};
use std::path::Component;
use std::ptr::{self, NonNull};

use super::{streaming::Destination, *};

#[repr(C)]
struct ArchiveRaw {
    _opaque: [u8; 0],
}
#[repr(C)]
struct EntryRaw {
    _opaque: [u8; 0],
}

#[link(name = "libarchive.so.13", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    fn archive_error_string(a: *mut ArchiveRaw) -> *const c_char;
    fn archive_read_new() -> *mut ArchiveRaw;
    fn archive_read_support_format_tar(a: *mut ArchiveRaw) -> c_int;
    fn archive_read_support_format_zip(a: *mut ArchiveRaw) -> c_int;
    fn archive_read_support_filter_gzip(a: *mut ArchiveRaw) -> c_int;
    fn archive_read_support_filter_bzip2(a: *mut ArchiveRaw) -> c_int;
    fn archive_read_support_filter_xz(a: *mut ArchiveRaw) -> c_int;
    fn archive_read_support_filter_zstd(a: *mut ArchiveRaw) -> c_int;
    fn archive_read_open_fd(a: *mut ArchiveRaw, fd: c_int, block: usize) -> c_int;
    fn archive_read_next_header(a: *mut ArchiveRaw, item: *mut *mut EntryRaw) -> c_int;
    fn archive_read_data(a: *mut ArchiveRaw, buf: *mut c_void, size: usize) -> isize;
    fn archive_read_close(a: *mut ArchiveRaw) -> c_int;
    fn archive_read_free(a: *mut ArchiveRaw) -> c_int;
    fn archive_write_new() -> *mut ArchiveRaw;
    fn archive_write_set_format_zip(a: *mut ArchiveRaw) -> c_int;
    fn archive_write_set_format_pax_restricted(a: *mut ArchiveRaw) -> c_int;
    fn archive_write_add_filter_gzip(a: *mut ArchiveRaw) -> c_int;
    fn archive_write_open_fd(a: *mut ArchiveRaw, fd: c_int) -> c_int;
    fn archive_write_header(a: *mut ArchiveRaw, item: *mut EntryRaw) -> c_int;
    fn archive_write_data(a: *mut ArchiveRaw, buf: *const c_void, size: usize) -> isize;
    fn archive_write_finish_entry(a: *mut ArchiveRaw) -> c_int;
    fn archive_write_close(a: *mut ArchiveRaw) -> c_int;
    fn archive_write_free(a: *mut ArchiveRaw) -> c_int;
    fn archive_entry_new() -> *mut EntryRaw;
    fn archive_entry_free(item: *mut EntryRaw);
    fn archive_entry_pathname(item: *mut EntryRaw) -> *const c_char;
    fn archive_entry_pathname_utf8(item: *mut EntryRaw) -> *const c_char;
    fn archive_entry_filetype(item: *mut EntryRaw) -> libc::mode_t;
    fn archive_entry_size(item: *mut EntryRaw) -> i64;
    fn archive_entry_size_is_set(item: *mut EntryRaw) -> c_int;
    fn archive_entry_hardlink(item: *mut EntryRaw) -> *const c_char;
    fn archive_entry_symlink(item: *mut EntryRaw) -> *const c_char;
    fn archive_entry_set_pathname_utf8(item: *mut EntryRaw, path: *const c_char);
    fn archive_entry_set_pathname(item: *mut EntryRaw, path: *const c_char);
    fn archive_entry_set_filetype(item: *mut EntryRaw, kind: libc::mode_t);
    fn archive_entry_set_size(item: *mut EntryRaw, size: i64);
    fn archive_entry_set_perm(item: *mut EntryRaw, mode: libc::mode_t);
    fn archive_entry_set_mtime(item: *mut EntryRaw, secs: libc::time_t, nanos: libc::c_long);
}

struct Archive {
    raw: NonNull<ArchiveRaw>,
    writing: bool,
}

impl Archive {
    fn new(writing: bool) -> Result<Self, String> {
        // libarchive owns this opaque allocation until the matching free call.
        let raw = unsafe {
            if writing {
                archive_write_new()
            } else {
                archive_read_new()
            }
        };
        Ok(Self {
            raw: NonNull::new(raw).ok_or("Could not allocate an archive.")?,
            writing,
        })
    }

    fn failure(&self) -> String {
        let message = unsafe { archive_error_string(self.raw.as_ptr()) };
        if message.is_null() {
            "The archive could not be processed.".into()
        } else {
            unsafe { CStr::from_ptr(message) }
                .to_string_lossy()
                .into_owned()
        }
    }

    fn check(&self, result: c_int) -> Result<(), String> {
        if result == 0 {
            Ok(())
        } else {
            Err(self.failure())
        }
    }
}

impl Drop for Archive {
    fn drop(&mut self) {
        unsafe {
            if self.writing {
                archive_write_free(self.raw.as_ptr());
            } else {
                archive_read_free(self.raw.as_ptr());
            }
        }
    }
}

struct Header(NonNull<EntryRaw>);
impl Drop for Header {
    fn drop(&mut self) {
        unsafe { archive_entry_free(self.0.as_ptr()) };
    }
}

struct ArchiveLocale {
    current: libc::locale_t,
    previous: libc::locale_t,
}

impl ArchiveLocale {
    fn utf8() -> Result<Self, String> {
        // libarchive converts names using the calling thread's character encoding.
        unsafe {
            let current =
                libc::newlocale(libc::LC_CTYPE_MASK, c"C.UTF-8".as_ptr(), ptr::null_mut());
            if current.is_null() {
                return Err(error(io::Error::last_os_error()));
            }
            let previous = libc::uselocale(current);
            if previous.is_null() {
                let failure = io::Error::last_os_error();
                libc::freelocale(current);
                return Err(error(failure));
            }
            Ok(Self { current, previous })
        }
    }
}

impl Drop for ArchiveLocale {
    fn drop(&mut self) {
        unsafe {
            libc::uselocale(self.previous);
            libc::freelocale(self.current);
        }
    }
}

fn output(path: &Path) -> Result<fs::File, String> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(error)
}

fn regular(path: &Path) -> Result<(fs::File, fs::Metadata), String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .map_err(error)?;
    let info = file.metadata().map_err(error)?;
    if !info.is_file() {
        return Err("An archive entry must be a regular file.".into());
    }
    Ok((file, info))
}

pub fn compress(
    items: &[Item],
    folder: &gio::File,
    name: &str,
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    let filename = filename(name)?;
    let lower = name.to_ascii_lowercase();
    let zip = lower.ends_with(".zip");
    if !zip && !lower.ends_with(".tar.gz") {
        return Err("Use a .zip or .tar.gz filename.".into());
    }
    let destination = Destination::open(folder)?;
    let parent = destination.anchored();
    let target = parent.join(filename);
    check_vacant(&target)?;
    let mut sources = Vec::new();
    let mut names = HashSet::new();
    for item in items {
        item.check(cancel)?;
        let source = local_item(&item.file)?;
        let name = source.file_name().expect("non-root source");
        if !names.insert(name.to_os_string()) {
            return Err("The selection contains items with the same name.".into());
        }
        if fs::symlink_metadata(&source).map_err(error)?.is_dir()
            && destination.path().starts_with(&source)
        {
            return Err("Save the archive outside the selected folder.".into());
        }
        sources.push((item, source));
    }
    let stage = Stage::new(&parent)?;
    let payload = stage.path.join("archive");
    let file = output(&payload)?;
    let _locale = ArchiveLocale::utf8()?;
    let archive = Archive::new(true)?;
    let raw = archive.raw.as_ptr();
    unsafe {
        if zip {
            archive.check(archive_write_set_format_zip(raw))?;
        } else {
            archive.check(archive_write_set_format_pax_restricted(raw))?;
            archive.check(archive_write_add_filter_gzip(raw))?;
        }
        archive.check(archive_write_open_fd(raw, file.as_raw_fd()))?;
    }
    let mut buffer = vec![0; 256 * 1024];
    for (item, source) in sources {
        item.check(cancel)?;
        let relative = PathBuf::from(source.file_name().expect("non-root source"));
        add_tree(&archive, source, relative, &mut buffer, cancel)?;
    }
    archive.check(unsafe { archive_write_close(raw) })?;
    file.sync_all().map_err(error)?;
    check_cancel(cancel)?;
    destination.check()?;
    rename_exclusive(&payload, &target).map_err(conflict_error)
}

fn add_tree(
    archive: &Archive,
    source: PathBuf,
    relative: PathBuf,
    buffer: &mut [u8],
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    let mut stack = Vec::new();
    let mut current = Some((source, relative));
    while let Some((source, relative)) = current {
        check_cancel(cancel)?;
        let meta = fs::symlink_metadata(&source).map_err(error)?;
        if meta.is_dir() {
            let directory = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(&source)
                .map_err(error)?;
            let current = directory.metadata().map_err(error)?;
            if (current.dev(), current.ino()) != (meta.dev(), meta.ino()) {
                return Err("A source folder changed during compression.".into());
            }
            write_entry(archive, &relative, &current, None, buffer, cancel)?;
            let children =
                fs::read_dir(format!("/proc/self/fd/{}", directory.as_raw_fd())).map_err(error)?;
            stack.push((children, relative, directory));
        } else {
            let (file, meta) = regular(&source)?;
            write_entry(archive, &relative, &meta, Some(file), buffer, cancel)?;
        }
        current = loop {
            let Some((iter, parent, _)) = stack.last_mut() else {
                break None;
            };
            if let Some(entry) = iter.next() {
                let entry = entry.map_err(error)?;
                break Some((entry.path(), parent.join(entry.file_name())));
            }
            stack.pop();
        };
    }
    Ok(())
}

fn write_entry(
    archive: &Archive,
    relative: &Path,
    info: &fs::Metadata,
    file: Option<fs::File>,
    buffer: &mut [u8],
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    let bytes = relative.as_os_str().as_bytes();
    safe_path(bytes)?;
    let name = CString::new(bytes).map_err(error)?;
    let header = Header(
        NonNull::new(unsafe { archive_entry_new() })
            .ok_or("Could not allocate an archive header.")?,
    );
    let entry = header.0.as_ptr();
    let raw = archive.raw.as_ptr();
    let size = if info.is_dir() {
        0
    } else {
        i64::try_from(info.len()).map_err(error)?
    };
    unsafe {
        if relative.to_str().is_some() {
            archive_entry_set_pathname_utf8(entry, name.as_ptr());
        } else {
            archive_entry_set_pathname(entry, name.as_ptr());
        }
        archive_entry_set_filetype(
            entry,
            if info.is_dir() {
                libc::S_IFDIR
            } else {
                libc::S_IFREG
            },
        );
        archive_entry_set_size(entry, size);
        archive_entry_set_perm(entry, info.mode() & 0o777);
        archive_entry_set_mtime(
            entry,
            info.mtime() as libc::time_t,
            info.mtime_nsec() as libc::c_long,
        );
        archive.check(archive_write_header(raw, entry))?;
    }
    if let Some(mut file) = file {
        let mut remaining = size as u64;
        while remaining > 0 {
            check_cancel(cancel)?;
            let limit = (buffer.len() as u64).min(remaining) as usize;
            let count = file.read(&mut buffer[..limit]).map_err(error)?;
            if count == 0 {
                return Err("A source file changed during compression.".into());
            }
            let written = unsafe { archive_write_data(raw, buffer.as_ptr().cast(), count) };
            if written != count as isize {
                return Err(archive.failure());
            }
            remaining -= count as u64;
        }
        let current = file.metadata().map_err(error)?;
        if (info.len(), info.ctime(), info.ctime_nsec())
            != (current.len(), current.ctime(), current.ctime_nsec())
        {
            return Err("A source file changed during compression.".into());
        }
    }
    archive.check(unsafe { archive_write_finish_entry(raw) })
}

fn safe_path(raw: &[u8]) -> Result<PathBuf, String> {
    let path = Path::new(OsStr::from_bytes(raw));
    if raw.is_empty()
        || path.is_absolute()
        || raw.contains(&b'\\')
        || (raw.first().is_some_and(u8::is_ascii_alphabetic) && raw.get(1) == Some(&b':'))
    {
        return Err("The archive contains an unsafe path.".into());
    }
    let mut relative = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(part) => relative.push(part),
            _ => return Err("The archive contains an unsafe path.".into()),
        }
    }
    // Detect Windows drive syntax even after leading './' segments.
    let bytes = relative.as_os_str().as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':') {
        return Err("The archive contains an unsafe path.".into());
    }
    Ok(relative)
}

pub fn contents(file: &fs::File, cancel: &gio::Cancellable) -> Result<String, String> {
    const ENTRY_LIMIT: usize = 150;
    const SCAN_LIMIT: u64 = 32 * 1024 * 1024;
    let _locale = ArchiveLocale::utf8()?;
    let archive = reader(file, true)?;
    let mut rows = Vec::new();
    let mut scanned = 0u64;
    while rows.len() < ENTRY_LIMIT {
        check_cancel(cancel)?;
        let mut entry = ptr::null_mut();
        let result = unsafe { archive_read_next_header(archive.raw.as_ptr(), &mut entry) };
        if result == 1 {
            return Ok(rows.join("\n"));
        }
        archive.check(result)?;
        if entry.is_null() {
            return Err("The archive contains an invalid header.".into());
        }
        let (name, size) = unsafe {
            let utf8 = archive_entry_pathname_utf8(entry);
            let path = if utf8.is_null() {
                archive_entry_pathname(entry)
            } else {
                utf8
            };
            let name = if path.is_null() {
                "Unnamed entry".into()
            } else {
                CStr::from_ptr(path).to_string_lossy()
            };
            let size = (archive_entry_size_is_set(entry) != 0)
                .then(|| archive_entry_size(entry).max(0) as u64);
            (name, size)
        };
        rows.push(
            name.chars()
                .take(400)
                .map(|character| {
                    if character.is_control() {
                        '�'
                    } else {
                        character
                    }
                })
                .collect::<String>(),
        );
        let Some(size) = size else { break };
        scanned = scanned.saturating_add(size);
        if scanned > SCAN_LIMIT {
            break;
        }
    }
    rows.push("Archive listing limited for preview.".into());
    Ok(rows.join("\n"))
}

fn reader(file: &fs::File, built_in_only: bool) -> Result<Archive, String> {
    let archive = Archive::new(false)?;
    let raw = archive.raw.as_ptr();
    unsafe {
        for configure in [
            archive_read_support_format_tar as unsafe extern "C" fn(_) -> _,
            archive_read_support_format_zip,
        ] {
            archive.check(configure(raw))?;
        }
        for configure in [
            archive_read_support_filter_gzip as unsafe extern "C" fn(_) -> _,
            archive_read_support_filter_bzip2,
            archive_read_support_filter_xz,
            archive_read_support_filter_zstd,
        ] {
            let result = configure(raw);
            if result < -20 || (built_in_only && result != 0) {
                return Err(archive.failure());
            }
        }
        archive.check(archive_read_open_fd(raw, file.as_raw_fd(), 64 * 1024))?;
    }
    Ok(archive)
}

pub fn extract(
    item: &Item,
    folder: &gio::File,
    name: &str,
    cancel: &gio::Cancellable,
) -> Result<(), String> {
    item.check(cancel)?;
    let (file, info) = regular(&local_item(&item.file)?)?;
    let destination = Destination::open(folder)?;
    let parent = destination.anchored();
    let target = parent.join(filename(name)?);
    check_vacant(&target)?;
    let stage = Stage::new(&parent)?;
    let root = stage.path.join("extracted");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&root)
        .map_err(error)?;
    let _locale = ArchiveLocale::utf8()?;
    let archive = reader(&file, false)?;
    let raw = archive.raw.as_ptr();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        check_cancel(cancel)?;
        let mut entry = ptr::null_mut();
        let result = unsafe { archive_read_next_header(raw, &mut entry) };
        if result == 1 {
            break;
        }
        archive.check(result)?;
        if entry.is_null() {
            return Err("The archive contains an invalid header.".into());
        }
        let (relative, kind) = unsafe {
            if !archive_entry_hardlink(entry).is_null() || !archive_entry_symlink(entry).is_null() {
                return Err("Archive links cannot be extracted.".into());
            }
            let utf8 = archive_entry_pathname_utf8(entry);
            let path = if utf8.is_null() {
                archive_entry_pathname(entry)
            } else {
                utf8
            };
            if path.is_null() {
                return Err("An archive entry has no path.".into());
            }
            (
                safe_path(CStr::from_ptr(path).to_bytes())?,
                archive_entry_filetype(entry),
            )
        };
        if relative.as_os_str().is_empty() && kind != libc::S_IFDIR {
            return Err("An archive entry has no filename.".into());
        }
        let path = root.join(relative);
        match kind {
            libc::S_IFDIR => make_dirs(&path)?,
            libc::S_IFREG => {
                make_dirs(path.parent().expect("archive stage"))?;
                let mut dest = output(&path)?;
                loop {
                    check_cancel(cancel)?;
                    let count =
                        unsafe { archive_read_data(raw, buffer.as_mut_ptr().cast(), buffer.len()) };
                    if count < 0 {
                        return Err(archive.failure());
                    }
                    if count == 0 {
                        break;
                    }
                    dest.write_all(&buffer[..count as usize]).map_err(error)?;
                }
                dest.sync_all().map_err(error)?;
            }
            _ => return Err("The archive contains a link or special file.".into()),
        }
    }
    archive.check(unsafe { archive_read_close(raw) })?;
    let current = file.metadata().map_err(error)?;
    if (info.len(), info.ctime(), info.ctime_nsec())
        != (current.len(), current.ctime(), current.ctime_nsec())
    {
        return Err("The archive changed during extraction.".into());
    }
    check_cancel(cancel)?;
    destination.check()?;
    rename_exclusive(&root, &target).map_err(conflict_error)
}

fn make_dirs(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(path)
        .map_err(error)
}
