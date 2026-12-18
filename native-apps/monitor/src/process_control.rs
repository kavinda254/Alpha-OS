use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::processes::{proc_path, read_stat, uids, Identity, Stat};

pub fn user_id() -> u32 {
    // UID queries have no pointer arguments.
    unsafe { libc::getuid() }
}

pub fn unprivileged() -> bool {
    let uid = user_id();
    uid != 0 && uid == unsafe { libc::geteuid() }
}

fn denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn gone() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "The selected process has exited or changed",
    )
}

pub fn current(id: Identity) -> io::Result<Stat> {
    match read_stat(id.pid) {
        Ok(stat) if stat.id == id => Ok(stat),
        Ok(_) => Err(gone()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(gone()),
        Err(error) => Err(error),
    }
}

pub fn executable(id: Identity) -> io::Result<PathBuf> {
    current(id)?;
    let path = fs::read_link(proc_path(id.pid).join("exe"))?;
    current(id)?;
    Ok(path)
}

pub fn executable_location(id: Identity) -> io::Result<PathBuf> {
    let path = executable(id)?;
    let target = fs::metadata(proc_path(id.pid).join("exe"))?;
    let same_file = fs::metadata(&path)
        .is_ok_and(|host| host.dev() == target.dev() && host.ino() == target.ino());
    current(id)?;
    if !path.is_absolute() || !same_file {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "The executable is unavailable in the host filesystem",
        ));
    }
    path.parent().map(Path::to_path_buf).ok_or_else(gone)
}

fn protected_name(name: &str) -> bool {
    matches!(
        name,
        "systemd"
            | "init"
            | "systemd-logind"
            | "systemd-udevd"
            | "dbus-daemon"
            | "dbus-broker"
            | "dbus-broker-launch"
            | "gnome-shell"
            | "gnome-session"
            | "gnome-session-b"
            | "gnome-session-binary"
            | "gnome-shell-calendar-server"
            | "gnome-keyring-d"
            | "gnome-keyring-daemon"
            | "gdm"
            | "gdm-wayland-session"
            | "Xorg"
            | "Xwayland"
            | "kwin_wayland"
            | "kwin_x11"
            | "plasmashell"
            | "pipewire"
            | "pipewire-pulse"
            | "wireplumber"
            | "xdg-desktop-por"
            | "xdg-desktop-portal"
            | "xdg-document-portal"
            | "xdg-permission-store"
    ) || name.starts_with("xdg-desktop-portal-")
}

pub fn basic_control_allowed(stat: &Stat, uid: Option<u32>) -> bool {
    unprivileged()
        && uid == Some(user_id())
        && stat.id.pid > 1
        && stat.id.pid as u32 != std::process::id()
        && !matches!(stat.state, 'Z' | 'X' | 'x' | 'I')
        && !protected_name(&stat.name)
}

fn ancestor(candidate: i32) -> io::Result<bool> {
    let mut pid = std::process::id() as i32;
    while pid > 1 {
        if pid == candidate {
            return Ok(true);
        }
        let parent = read_stat(pid)?.parent;
        if parent == pid {
            return Err(denied("Could not verify the Monitor process ancestry"));
        }
        pid = parent;
    }
    Ok(false)
}

fn authorize(id: Identity) -> io::Result<Stat> {
    let stat = current(id)?;
    let path = proc_path(id.pid);
    let status = fs::read_to_string(path.join("status"))?;
    let owners = uids(&status).ok_or_else(|| denied("Could not verify the process owner"))?;
    if !basic_control_allowed(&stat, Some(owners[0])) || owners != [user_id(); 4] {
        return Err(denied(
            "This process is protected or does not belong to your user",
        ));
    }
    let privileged = status.lines().any(|line| {
        line == "Kthread:\t1"
            || line
                .strip_prefix("CapPrm:")
                .is_some_and(|value| u64::from_str_radix(value.trim(), 16) != Ok(0))
    });
    let cgroups = fs::read_to_string(path.join("cgroup"))?;
    let system_scope = cgroups
        .lines()
        .filter_map(|line| line.splitn(3, ':').nth(2))
        .flat_map(|path| path.split('/'))
        .any(|unit| matches!(unit, "system.slice" | "session.slice" | "init.scope"));
    let exe = executable(id)?;
    let critical = exe
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(protected_name);
    if privileged || system_scope || critical || ancestor(id.pid)? {
        return Err(denied("System and session processes are protected"));
    }
    current(id)
}

struct Target(OwnedFd);

impl Target {
    fn open(id: Identity) -> io::Result<Self> {
        if id.pid <= 1 || !unprivileged() {
            return Err(denied("System processes are protected"));
        }
        let proc_pid = fs::read_link("/proc/self")?;
        if proc_pid != PathBuf::from(std::process::id().to_string()) {
            return Err(denied(
                "The process table belongs to a different PID namespace",
            ));
        }
        // pidfd_open returns a new, exclusively owned descriptor on success.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, id.pid, 0_u32) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let target = Self(unsafe { OwnedFd::from_raw_fd(fd as i32) });
        authorize(id)?;
        target.check_alive()?;
        Ok(target)
    }

    fn check_alive(&self) -> io::Result<()> {
        let mut fd = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // The descriptor and poll record remain valid for the call.
        match unsafe { libc::poll(&mut fd, 1, 0) } {
            0 => Ok(()),
            -1 => Err(io::Error::last_os_error()),
            _ => Err(gone()),
        }
    }

    fn terminate(&self) -> io::Result<()> {
        // Send SIGTERM to this pidfd's process. PID reuse cannot redirect this signal.
        let result = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.0.as_raw_fd(),
                libc::SIGTERM,
                std::ptr::null::<libc::siginfo_t>(),
                0_u32,
            )
        };
        if result < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

pub fn end_task(id: Identity) -> io::Result<()> {
    Target::open(id)?.terminate()
}

pub fn set_nice(id: Identity, nice: i32) -> io::Result<()> {
    if !(-20..=19).contains(&nice) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Nice must be between −20 and 19",
        ));
    }
    let target = Target::open(id)?;
    // Linux setpriority accepts a numeric task ID. Check identity immediately before
    // the call, check for exit afterward, and let the kernel enforce UID and priority.
    current(id)?;
    target.check_alive()?;
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, id.pid as libc::id_t, nice) } < 0 {
        let error = io::Error::last_os_error();
        if matches!(error.raw_os_error(), Some(libc::EACCES | libc::EPERM)) {
            return Err(denied("Linux did not authorize this priority change"));
        }
        return Err(error);
    }
    target.check_alive()?;
    current(id)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    struct Sleeper(Child);
    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn only_manages_a_disposable_owned_process() {
        assert!(
            unprivileged(),
            "run the process control test as a regular user"
        );
        let mut sleeper = Sleeper(Command::new("/bin/sleep").arg("30").spawn().unwrap());
        let id = read_stat(sleeper.0.id() as i32).unwrap().id;
        assert!(executable_location(id).unwrap().is_dir());
        assert!(end_task(Identity {
            start: id.start + 1,
            ..id
        })
        .is_err());
        let own = read_stat(std::process::id() as i32).unwrap().id;
        assert!(!basic_control_allowed(
            &current(own).unwrap(),
            Some(user_id())
        ));
        assert!(set_nice(own, 19).is_err());
        assert!(end_task(Identity { pid: 1, start: 0 }).is_err());
        assert!(protected_name("gnome-shell"));
        assert!(protected_name("dbus-broker"));
        assert!(set_nice(id, 20).is_err());
        set_nice(id, 19).unwrap();
        assert_eq!(current(id).unwrap().nice, 19);
        let increase = set_nice(id, 18);
        if let Err(error) = increase {
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(current(id).unwrap().nice, 19);
        } else {
            assert_eq!(current(id).unwrap().nice, 18);
        }
        end_task(id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let status = loop {
            if let Some(status) = sleeper.0.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "temporary child did not exit");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status.signal(), Some(libc::SIGTERM));
        assert!(end_task(id).is_err());
    }
}
