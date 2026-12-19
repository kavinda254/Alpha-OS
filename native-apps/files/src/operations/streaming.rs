//! Plans, streams and publishes local transfers on bounded background workers.

use std::sync::{Arc, Condvar, Mutex};

use futures_channel::oneshot;

use super::*;

const CHUNK: usize = 1024 * 1024;
const ATTRIBUTES: &str = "standard::name,standard::type,standard::size";

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Amount {
    pub bytes: u64,
    pub files: u64,
}

impl Amount {
    fn add(&mut self, rhs: Self) {
        self.bytes = self.bytes.saturating_add(rhs.bytes);
        self.files = self.files.saturating_add(rhs.files);
    }

    fn subtract(&mut self, rhs: Self) {
        self.bytes = self.bytes.saturating_sub(rhs.bytes);
        self.files = self.files.saturating_sub(rhs.files);
    }
}

#[derive(Clone, Default)]
pub struct Progress {
    pub total: Option<Amount>,
    pub completed: Amount,
    pub written: u64,
    pub current: String,
    pub conflict: Option<String>,
    pub paused: bool,
}

#[derive(Default)]
struct State {
    progress: Progress,
    decision: Option<Conflict>,
}

pub struct Control {
    cancel: gio::Cancellable,
    state: Mutex<State>,
    changed: Condvar,
}

impl Control {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::with_cancel(gio::Cancellable::new()))
    }

    pub(super) fn with_cancel(cancel: gio::Cancellable) -> Self {
        Self {
            cancel,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        }
    }

    pub fn progress(&self) -> Progress {
        self.state.lock().unwrap().progress.clone()
    }

    pub fn cancel(&self) {
        // Hold the mutex while waking a paused worker so it cannot miss cancellation.
        let _state = self.state.lock().unwrap();
        self.cancel.cancel();
        self.changed.notify_all();
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn cancellable(&self) -> &gio::Cancellable {
        &self.cancel
    }

    pub fn toggle_pause(&self) {
        let mut state = self.state.lock().unwrap();
        if state.progress.conflict.is_none() && !self.cancelled() {
            state.progress.paused = !state.progress.paused;
            self.changed.notify_all();
        }
    }

    pub fn resolve(&self, decision: Conflict) {
        let mut state = self.state.lock().unwrap();
        if decision != Conflict::Ask && state.progress.conflict.is_some() {
            state.decision = Some(decision);
            state.progress.conflict = None;
            self.changed.notify_all();
        }
    }

    fn checkpoint(&self) -> Result<(), String> {
        let state = self.state.lock().unwrap();
        let _state = self
            .changed
            .wait_while(state, |state| state.progress.paused && !self.cancelled())
            .unwrap();
        check_cancel(&self.cancel)
    }

    fn collision(&self, name: &OsStr) -> Result<Conflict, String> {
        let mut state = self.state.lock().unwrap();
        state.progress.conflict = Some(name.to_string_lossy().into_owned());
        let mut state = self
            .changed
            .wait_while(state, |state| state.decision.is_none() && !self.cancelled())
            .unwrap();
        state.progress.conflict = None;
        check_cancel(&self.cancel)?;
        Ok(state.decision.take().expect("conflict decision"))
    }

    fn update(&self, update: impl FnOnce(&mut Progress)) {
        update(&mut self.state.lock().unwrap().progress);
    }
}

struct Plan<'a> {
    item: &'a Item,
    path: PathBuf,
    info: fs::Metadata,
    amount: Amount,
}

impl<'a> Plan<'a> {
    fn read(item: &'a Item, destination: &Destination, control: &Control) -> Result<Self, String> {
        control.checkpoint()?;
        item.check(&control.cancel)?;
        let path = local_item(&item.file)?;
        let info = fs::symlink_metadata(&path).map_err(io_error)?;
        if info.is_dir()
            && destination
                .path
                .starts_with(fs::canonicalize(&path).map_err(io_error)?)
        {
            return Err("A folder cannot be transferred into itself.".into());
        }
        let mut amount = Amount::default();
        walk(
            &gio::File::for_path(&path),
            Path::new(""),
            control,
            |_, _, file_info| {
                amount.add(measure(file_info)?);
                Ok(())
            },
        )?;
        Ok(Self {
            item,
            path,
            info,
            amount,
        })
    }

    fn check(&self, control: &Control) -> Result<(), String> {
        self.item.check(&control.cancel)?;
        if changed(
            &self.info,
            &fs::symlink_metadata(&self.path).map_err(io_error)?,
        ) {
            return Err("The source changed during the transfer. Try again.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
pub fn run(
    items: &[Item],
    folder: &gio::File,
    kind: Transfer,
    policy: Conflict,
    control: &Control,
) -> Report {
    run_at(items, folder, kind, policy, control, None)
}

pub fn run_at(
    items: &[Item],
    folder: &gio::File,
    kind: Transfer,
    policy: Conflict,
    control: &Control,
    expected_folder: Option<&str>,
) -> Report {
    let context = glib::MainContext::new();
    let result = context.with_thread_default(|| {
        run_on_context(
            items,
            folder,
            kind,
            policy,
            control,
            &context,
            expected_folder,
        )
    });
    result.unwrap_or_else(|err| {
        let mut report = Report::default();
        report.record(folder.parse_name(), Err(err.to_string()));
        report
    })
}

fn run_on_context(
    items: &[Item],
    folder: &gio::File,
    kind: Transfer,
    policy: Conflict,
    control: &Control,
    context: &glib::MainContext,
    expected_folder: Option<&str>,
) -> Report {
    let mut report = Report::default();
    let destination = check_cancel(&control.cancel).and_then(|()| {
        let destination = Destination::open(folder)?;
        if let Some(expected) = expected_folder {
            destination.check_queued_identity(expected, &control.cancel)?;
        }
        Ok(destination)
    });
    let destination = match destination {
        Ok(destination) => destination,
        Err(err) => {
            if control.cancelled() {
                report.cancelled = true;
            } else {
                report.record(folder.parse_name(), Err(err));
            }
            return report;
        }
    };
    let mut plans = Vec::new();
    let mut total = Amount::default();
    for item in items {
        if control.cancelled() {
            break;
        }
        control.update(|progress| progress.current = item_name(&item.file));
        match Plan::read(item, &destination, control) {
            Ok(plan) => {
                total.add(plan.amount);
                plans.push(plan);
            }
            Err(err) if !control.cancelled() => report.record(item.file.parse_name(), Err(err)),
            Err(_) => break,
        }
    }
    control.update(|progress| progress.total = Some(total));
    let mut committed = Amount::default();
    for plan in plans {
        if control.checkpoint().is_err() {
            break;
        }
        control.update(|progress| progress.current = item_name(&plan.item.file));
        match process(&plan, &destination, kind, policy, control, context) {
            Ok(true) => {
                report.done += 1;
                report.transferred.push(plan.item.file.clone());
                committed.add(plan.amount);
            }
            Ok(false) => {
                report.skipped += 1;
                total.subtract(plan.amount);
            }
            Err(err) if !control.cancelled() => {
                report.record(plan.item.file.parse_name(), Err(err))
            }
            Err(_) => break,
        }
        control.update(|progress| {
            progress.total = Some(total);
            progress.completed = committed;
        });
    }
    if control.cancelled() {
        control.update(|progress| progress.completed = committed);
        report.cancelled = true;
    }
    report
}

fn process(
    plan: &Plan<'_>,
    destination: &Destination,
    kind: Transfer,
    mut policy: Conflict,
    control: &Control,
    context: &glib::MainContext,
) -> Result<bool, String> {
    destination.check()?;
    plan.check(control)?;
    let name = plan.path.file_name().expect("non-root source");
    if kind == Transfer::Move && plan.path == destination.path.join(name) {
        return Ok(true);
    }
    let parent = destination.anchored();
    let target = parent.join(name);
    if policy != Conflict::KeepBoth {
        match fs::symlink_metadata(&target) {
            Ok(_) if policy == Conflict::Ask => {
                if control.collision(name)? == Conflict::Skip {
                    return Ok(false);
                }
                policy = Conflict::KeepBoth;
            }
            Ok(_) => return Err(conflict_error(io::ErrorKind::AlreadyExists.into())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(io_error(err)),
        }
    }
    if kind == Transfer::Move {
        match commit(&plan.path, destination, plan, &mut policy, control)? {
            Some(Ok(())) => return Ok(true),
            None => return Ok(false),
            Some(Err(err)) if err.raw_os_error() == Some(libc::EXDEV) => {}
            Some(Err(err)) => return Err(io_error(err)),
        }
    }

    destination.check_space(plan.amount.bytes)?;
    let stage = Stage::new(&parent)?;
    let payload = stage.path.join("data");
    let mut copied = Amount::default();
    let source = gio::File::for_path(&plan.path);
    walk(&source, &payload, control, |file, target, info| {
        destination.check()?;
        let part = measure(info)?;
        let mut next = copied;
        next.add(part);
        if next.bytes > plan.amount.bytes || next.files > plan.amount.files {
            return Err("The contents changed during the transfer. Try again.".into());
        }
        control.update(|progress| progress.current = item_name(file));
        match info.file_type() {
            gio::FileType::Directory => fs::DirBuilder::new()
                .mode(0o700)
                .create(target)
                .map_err(io_error)?,
            gio::FileType::SymbolicLink => {
                file.copy(
                    &gio::File::for_path(target),
                    COPY,
                    Some(&control.cancel),
                    None,
                )
                .map_err(gio_error)?;
            }
            gio::FileType::Regular => stream(
                &file.path().ok_or("The source file is unavailable.")?,
                target,
                part.bytes,
                destination,
                control,
                context,
            )?,
            _ => unreachable!("file type checked by measure"),
        };
        copied = next;
        control.update(|progress| {
            progress.completed.files = progress.completed.files.saturating_add(part.files)
        });
        Ok(())
    })?;
    if copied != plan.amount {
        return Err("The source changed during the transfer. Try again.".into());
    }
    match commit(&payload, destination, plan, &mut policy, control)? {
        None => return Ok(false),
        Some(result) => result.map_err(io_error)?,
    }
    if kind == Transfer::Move {
        if fs::symlink_metadata(&plan.path).map_or(true, |info| changed(&plan.info, &info)) {
            return Err("A copy was saved. The original changed and was left in place.".into());
        }
        source.trash(gio::Cancellable::NONE).map_err(|err| {
            format!("A copy was saved. The original could not be moved to Trash. {err}")
        })?;
    }
    Ok(true)
}

fn commit(
    source: &Path,
    destination: &Destination,
    plan: &Plan<'_>,
    policy: &mut Conflict,
    control: &Control,
) -> Result<Option<io::Result<()>>, String> {
    let name = plan.path.file_name().expect("non-root source");
    control.checkpoint()?;
    destination.check()?;
    plan.check(control)?;
    let parent = destination.anchored();
    let result = publish(source, &parent, name, plan.info.is_dir(), *policy);
    if *policy == Conflict::Ask
        && result
            .as_ref()
            .is_err_and(|err| err.kind() == io::ErrorKind::AlreadyExists)
    {
        if control.collision(name)? == Conflict::Skip {
            return Ok(None);
        }
        control.checkpoint()?;
        destination.check()?;
        plan.check(control)?;
        *policy = Conflict::KeepBoth;
        return Ok(Some(publish(
            source,
            &parent,
            name,
            plan.info.is_dir(),
            *policy,
        )));
    }
    Ok(Some(result))
}

fn measure(info: &gio::FileInfo) -> Result<Amount, String> {
    match info.file_type() {
        gio::FileType::Directory => Ok(Amount::default()),
        gio::FileType::SymbolicLink => Ok(Amount { bytes: 0, files: 1 }),
        gio::FileType::Regular => Ok(Amount {
            bytes: info.size().max(0) as u64,
            files: 1,
        }),
        _ => Err("Only regular files, folders and symbolic links can be transferred.".into()),
    }
}

fn walk(
    source: &gio::File,
    target: &Path,
    control: &Control,
    mut visit: impl FnMut(&gio::File, &Path, &gio::FileInfo) -> Result<(), String>,
) -> Result<(), String> {
    let cancel = Some(&control.cancel);
    let info = source
        .query_info(ATTRIBUTES, NOFOLLOW, cancel)
        .map_err(gio_error)?;
    let mut current = Some((source.clone(), target.to_owned(), info));
    let mut stack = Vec::new();
    while let Some((file, path, info)) = current {
        control.checkpoint()?;
        visit(&file, &path, &info)?;
        if info.file_type() == gio::FileType::Directory {
            let children = file
                .enumerate_children(ATTRIBUTES, NOFOLLOW, cancel)
                .map_err(gio_error)?;
            stack.push((children, path));
        }
        current = loop {
            let Some((children, path)) = stack.last() else {
                break None;
            };
            if let Some(info) = children.next_file(cancel).map_err(gio_error)? {
                break Some((children.child(&info), path.join(info.name()), info));
            }
            let (children, _) = stack.pop().unwrap();
            children.close(gio::Cancellable::NONE).map_err(gio_error)?;
        };
    }
    Ok(())
}

struct Chunk {
    data: Vec<u8>,
    length: usize,
}

impl AsMut<[u8]> for Chunk {
    fn as_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }
}

impl AsRef<[u8]> for Chunk {
    fn as_ref(&self) -> &[u8] {
        &self.data[..self.length]
    }
}

fn stream(
    source: &Path,
    target: &Path,
    expected: u64,
    destination: &Destination,
    control: &Control,
    context: &glib::MainContext,
) -> Result<(), String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(source)
        .map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() || metadata.len() != expected {
        return Err("The source changed during the transfer. Try again.".into());
    }
    let target = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(target)
        .map_err(io_error)?;
    // Each stream owns a duplicate descriptor with its required access mode.
    let input = unsafe { gio::UnixInputStream::take_fd(file.try_clone().map_err(io_error)?) };
    let output = unsafe { gio::UnixOutputStream::take_fd(target.try_clone().map_err(io_error)?) };
    let mut buffer = Chunk {
        data: vec![0; CHUNK],
        length: 0,
    };
    let mut bytes = 0;
    loop {
        control.checkpoint()?;
        destination.check()?;
        let (send, receive) = oneshot::channel();
        input.read_async(
            buffer,
            glib::Priority::DEFAULT,
            Some(&control.cancel),
            move |result| {
                let _ = send.send(result);
            },
        );
        let (mut chunk, count) = context
            .block_on(receive)
            .map_err(error)?
            .map_err(|(_, err)| gio_error(err))?;
        if count == 0 {
            break;
        }
        if bytes + count as u64 > expected {
            return Err("The source grew during the transfer. Try again.".into());
        }
        control.checkpoint()?;
        chunk.length = count;
        let (send, receive) = oneshot::channel();
        output.write_all_async(
            chunk,
            glib::Priority::DEFAULT,
            Some(&control.cancel),
            move |result| {
                let _ = send.send(result);
            },
        );
        let (chunk, written, failure) = context
            .block_on(receive)
            .map_err(error)?
            .map_err(|(_, err)| gio_error(err))?;
        bytes += written as u64;
        control.update(|progress| {
            progress.completed.bytes = progress.completed.bytes.saturating_add(written as u64);
            progress.written = progress.written.saturating_add(written as u64);
        });
        if let Some(err) = failure {
            return Err(gio_error(err));
        }
        if written != count {
            return Err("A write ended before all data was saved.".into());
        }
        buffer = chunk;
    }
    if bytes != expected || changed(&metadata, &file.metadata().map_err(io_error)?) {
        return Err("The source changed during the transfer. Try again.".into());
    }
    target
        .set_permissions(fs::Permissions::from_mode(metadata.mode() & 0o777))
        .map_err(io_error)?;
    if let Ok(modified) = metadata.modified() {
        target
            .set_times(fs::FileTimes::new().set_modified(modified))
            .map_err(io_error)?;
    }
    target.sync_all().map_err(io_error)?;
    output.close(gio::Cancellable::NONE).map_err(gio_error)
}

fn changed(first: &fs::Metadata, second: &fs::Metadata) -> bool {
    let stamp = |info: &fs::Metadata| {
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
    stamp(first) != stamp(second)
}

pub(crate) struct Destination {
    path: PathBuf,
    fd: fs::File,
    identity: (u64, u64),
}

impl Destination {
    pub(crate) fn open(file: &gio::File) -> Result<Self, String> {
        let path = folder(file)?;
        let fd = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&path)
            .map_err(io_error)?;
        let info = fd.metadata().map_err(io_error)?;
        Ok(Self {
            path,
            fd,
            identity: (info.dev(), info.ino()),
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn anchored(&self) -> PathBuf {
        // Keep stage cleanup and publication on the original directory if its mount path changes.
        PathBuf::from(format!("/proc/self/fd/{}", self.fd.as_raw_fd()))
    }

    fn check_queued_identity(
        &self,
        expected: &str,
        cancel: &gio::Cancellable,
    ) -> Result<(), String> {
        let info = gio::File::for_path(self.anchored())
            .query_info("id::file", gio::FileQueryInfoFlags::NONE, Some(cancel))
            .map_err(gio_error)?;
        if info.attribute_string("id::file").as_deref() == Some(expected) {
            Ok(())
        } else {
            Err("The destination changed while this transfer was queued.".into())
        }
    }

    pub(super) fn check(&self) -> Result<(), String> {
        match fs::metadata(&self.path) {
            Ok(info) if (info.dev(), info.ino()) == self.identity => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => Err(io_error(err)),
            _ => Err("The destination folder moved or its drive disconnected.".into()),
        }
    }

    pub(crate) fn check_space(&self, bytes: u64) -> Result<(), String> {
        let available = gio::File::for_path(self.anchored())
            .query_filesystem_info("filesystem::free", gio::Cancellable::NONE)
            .map_err(gio_error)?;
        if available.has_attribute("filesystem::free")
            && available.attribute_uint64("filesystem::free") < bytes
        {
            return Err("Not enough free space at the destination.".into());
        }
        Ok(())
    }
}

fn item_name(file: &gio::File) -> String {
    file.basename().map_or_else(
        || file.parse_name().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn gio_error(err: glib::Error) -> String {
    if err.matches(gio::IOErrorEnum::NoSpace) {
        format!("Not enough free space at the destination. {err}")
    } else {
        err.to_string()
    }
}

fn io_error(err: io::Error) -> String {
    match err.raw_os_error() {
        Some(libc::ENOSPC | libc::EDQUOT) => {
            format!("Not enough free space at the destination. {err}")
        }
        Some(libc::EIO | libc::ENODEV | libc::ESTALE) => {
            format!("The drive is unavailable or returned an I/O error. {err}")
        }
        _ if err.kind() == io::ErrorKind::AlreadyExists => conflict_error(err),
        _ => err.to_string(),
    }
}
