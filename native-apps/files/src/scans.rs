use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, Metadata, ReadDir};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use gio::prelude::*;
use gtk::{gio, glib};

use crate::operations::{self as ops, Item};

const MAX_DEPTH: usize = 128;
const MAX_CANDIDATES: usize = 100_000;
const TOP_ENTRIES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub len: u64,
    device: u64,
    inode: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Snapshot {
    pub fn from_metadata(stat: &Metadata) -> Self {
        Self {
            len: stat.len(),
            device: stat.dev(),
            inode: stat.ino(),
            modified: (stat.mtime(), stat.mtime_nsec()),
            changed: (stat.ctime(), stat.ctime_nsec()),
        }
    }

    pub fn matches(&self, stat: &Metadata) -> bool {
        stat.is_file() && *self == Self::from_metadata(stat)
    }
}

struct Directory {
    anchored: PathBuf,
    entries: ReadDir,
    file: File,
}

impl Directory {
    fn open(path: &Path, device: Option<u64>) -> io::Result<Option<Self>> {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)?;
        if let Some(device) = device {
            if file.metadata()?.dev() != device {
                return Ok(None);
            }
        }
        let anchored = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        let entries = fs::read_dir(&anchored)?;
        Ok(Some(Self {
            anchored,
            entries,
            file,
        }))
    }
}

struct Scan<'a> {
    cancel: &'a gio::Cancellable,
    device: u64,
    skipped: usize,
}

impl Scan<'_> {
    fn check(&self) -> Result<(), String> {
        self.cancel
            .set_error_if_cancelled()
            .map_err(|error| error.to_string())
    }

    fn walk(
        &mut self,
        directory: &mut Directory,
        relative: &Path,
        depth: usize,
        visit: &mut impl FnMut(&Path, &Metadata) -> Result<(), String>,
    ) -> Result<(), String> {
        for entry in &mut directory.entries {
            self.check()?;
            let Ok(entry) = entry else {
                self.skipped += 1;
                continue;
            };
            let name = entry.file_name();
            let anchored = directory.anchored.join(&name);
            let path = relative.join(name);
            self.visit(&anchored, &path, depth, visit)?;
        }
        Ok(())
    }

    fn visit(
        &mut self,
        anchored: &Path,
        relative: &Path,
        depth: usize,
        visit: &mut impl FnMut(&Path, &Metadata) -> Result<(), String>,
    ) -> Result<(), String> {
        let Ok(stat) = fs::symlink_metadata(anchored) else {
            self.skipped += 1;
            return Ok(());
        };
        if stat.dev() != self.device {
            self.skipped += 1;
            return Ok(());
        }
        visit(relative, &stat)?;
        if stat.is_dir() {
            if depth < MAX_DEPTH {
                match Directory::open(anchored, Some(self.device)) {
                    Ok(Some(mut directory)) => {
                        self.walk(&mut directory, relative, depth + 1, visit)?
                    }
                    _ => self.skipped += 1,
                }
            } else {
                self.skipped += 1;
            }
        }
        Ok(())
    }
}

fn begin<'a>(
    folder: &gio::File,
    cancel: &'a gio::Cancellable,
) -> Result<(PathBuf, Directory, Scan<'a>), String> {
    let root = ops::folder(folder)?;
    let directory = Directory::open(&root, None)
        .map_err(|error| error.to_string())?
        .ok_or("The folder is unavailable.")?;
    let device = directory
        .file
        .metadata()
        .map_err(|error| error.to_string())?
        .dev();
    Ok((
        root,
        directory,
        Scan {
            cancel,
            device,
            skipped: 0,
        },
    ))
}

#[derive(Clone)]
pub struct Candidate {
    pub path: PathBuf,
    snapshot: Snapshot,
}

impl Candidate {
    fn check(&self) -> Result<(), String> {
        if fs::symlink_metadata(&self.path).is_ok_and(|stat| self.snapshot.matches(&stat)) {
            Ok(())
        } else {
            Err(format!(
                "{} changed since the scan. Scan again.",
                self.path.display()
            ))
        }
    }

    fn checksum(&self, buffer: &mut [u8], cancel: &gio::Cancellable) -> Result<String, String> {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)
            .map_err(|error| error.to_string())?;
        if !file
            .metadata()
            .is_ok_and(|stat| self.snapshot.matches(&stat))
        {
            return Err("The file changed since the scan.".into());
        }
        let digest = ops::checksum_file(&mut file, buffer, cancel)?;
        self.check()?;
        Ok(digest)
    }
}

pub struct Duplicates {
    pub groups: Vec<Vec<Candidate>>,
    pub skipped: usize,
}

pub fn duplicates(folder: &gio::File, cancel: &gio::Cancellable) -> Result<Duplicates, String> {
    let (root, mut directory, mut scan) = begin(folder, cancel)?;
    let mut sizes = BTreeMap::<u64, Vec<_>>::new();
    let mut links = HashSet::new();
    let mut count = 0;
    scan.walk(&mut directory, Path::new(""), 0, &mut |relative, stat| {
        if stat.is_file() && (stat.nlink() <= 1 || links.insert(stat.ino())) {
            count += 1;
            if count > MAX_CANDIDATES {
                return Err(
                    "This folder exceeds the 100,000-file scan limit. Choose a subfolder.".into(),
                );
            }
            sizes.entry(stat.len()).or_default().push(Candidate {
                path: root.join(relative),
                snapshot: Snapshot::from_metadata(stat),
            });
        }
        Ok(())
    })?;
    let mut groups = Vec::new();
    let mut buffer = vec![0; 256 * 1024];
    for (_, candidates) in sizes
        .into_iter()
        .rev()
        .filter(|(_, candidates)| candidates.len() > 1)
    {
        let mut hashes = BTreeMap::<_, Vec<_>>::new();
        for candidate in candidates {
            scan.check()?;
            match candidate.checksum(&mut buffer, cancel) {
                Ok(hash) => hashes.entry(hash).or_default().push(candidate),
                Err(_) => scan.skipped += 1,
            }
        }
        for mut group in hashes.into_values().filter(|group| group.len() > 1) {
            group.sort_unstable_by(|a, b| a.path.cmp(&b.path));
            groups.push(group);
        }
    }
    scan.check()?;
    Ok(Duplicates {
        groups,
        skipped: scan.skipped,
    })
}

pub fn duplicate_size(candidate: &Candidate) -> u64 {
    candidate.snapshot.len
}

pub fn trash_copies(
    keep: Candidate,
    copies: Vec<Candidate>,
    cancel: &gio::Cancellable,
) -> ops::Report {
    let mut report = ops::Report::default();
    for copy in copies {
        if cancel.is_cancelled() {
            break;
        }
        let result = keep.check().and_then(|()| copy.check()).and_then(|()| {
            cancel
                .set_error_if_cancelled()
                .map_err(|error| error.to_string())?;
            let item = Item::new(gio::File::for_path(&copy.path));
            ops::trash(&item, cancel)
        });
        report.record(copy.path.to_string_lossy(), result);
    }
    report.cancelled = cancel.is_cancelled();
    report
}

pub struct Usage {
    pub top: Vec<(PathBuf, u64)>,
    pub other: u64,
    pub total: u64,
    pub skipped: usize,
    pub capacity: Option<(u64, u64)>,
}

pub fn usage(folder: &gio::File, cancel: &gio::Cancellable) -> Result<Usage, String> {
    let (_, mut directory, mut scan) = begin(folder, cancel)?;
    let mut top = Vec::new();
    let mut total = 0_u64;
    let mut links = HashSet::new();
    for entry in &mut directory.entries {
        scan.check()?;
        let Ok(entry) = entry else {
            scan.skipped += 1;
            continue;
        };
        let name = PathBuf::from(entry.file_name());
        let mut bytes = 0_u64;
        scan.visit(&directory.anchored.join(&name), &name, 0, &mut |_, stat| {
            if stat.is_file() && stat.nlink() > 1 {
                if !links.insert(stat.ino()) {
                    return Ok(());
                }
                if links.len() > MAX_CANDIDATES {
                    return Err(
                        "This folder has too many hard links to analyze. Choose a subfolder."
                            .into(),
                    );
                }
            }
            bytes = bytes.saturating_add(stat.blocks().saturating_mul(512));
            Ok(())
        })?;
        total = total.saturating_add(bytes);
        if bytes > 0 {
            top.push((name, bytes));
            top.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            top.truncate(TOP_ENTRIES);
        }
    }
    let other = total.saturating_sub(
        top.iter()
            .fold(0_u64, |sum, (_, size)| sum.saturating_add(*size)),
    );
    let capacity = folder
        .query_filesystem_info("filesystem::size,filesystem::free", Some(cancel))
        .ok()
        .filter(|info| {
            info.has_attribute("filesystem::size") && info.has_attribute("filesystem::free")
        })
        .map(|info| {
            (
                info.attribute_uint64("filesystem::size"),
                info.attribute_uint64("filesystem::free"),
            )
        });
    scan.check()?;
    Ok(Usage {
        top,
        other,
        total,
        skipped: scan.skipped,
        capacity,
    })
}

pub fn size(bytes: u64) -> glib::GString {
    glib::format_size_full(bytes, glib::FormatSizeFlags::IEC_UNITS)
}
