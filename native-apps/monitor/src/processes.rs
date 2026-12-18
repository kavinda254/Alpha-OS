use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const METADATA_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Identity {
    pub pid: i32,
    pub start: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Runtime {
    Wine,
    Flatpak,
    Android,
}

impl Runtime {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wine => "Wine",
            Self::Flatpak => "Flatpak",
            Self::Android => "Android",
        }
    }
}

#[derive(Debug)]
pub struct Stat {
    pub id: Identity,
    pub name: String,
    pub parent: i32,
    pub state: char,
    pub nice: i32,
    pub ticks: u64,
    pub rss_pages: u64,
}

pub struct Process {
    pub stat: Stat,
    pub uid: Option<u32>,
    pub cpu: Option<f64>,
    pub ram: Option<u64>,
    pub exe: Option<PathBuf>,
    pub scope: Option<String>,
    pub runtime: Option<Runtime>,
    pub flatpak_id: Option<String>,
}

struct Previous {
    name: String,
    ticks: u64,
    uid: Option<u32>,
    exe: Option<PathBuf>,
    scope: Option<String>,
    runtime: Option<Runtime>,
    flatpak_id: Option<String>,
    metadata_at: Instant,
}

pub struct ProcessSampler {
    previous: HashMap<Identity, Previous>,
    at: Option<Instant>,
    page_size: Option<u64>,
    ticks_per_second: Option<f64>,
}

impl Default for ProcessSampler {
    fn default() -> Self {
        Self {
            previous: HashMap::new(),
            at: None,
            page_size: sysconf(libc::_SC_PAGESIZE),
            ticks_per_second: sysconf(libc::_SC_CLK_TCK).map(|ticks| ticks as f64),
        }
    }
}

fn sysconf(key: libc::c_int) -> Option<u64> {
    // These sysconf queries have no pointer arguments and return positive sizes.
    let value = unsafe { libc::sysconf(key) };
    (value > 0).then_some(value as u64)
}

impl ProcessSampler {
    pub fn sample(&mut self) -> io::Result<Vec<Process>> {
        let at = Instant::now();
        let seconds = self.at.map(|old| at.duration_since(old).as_secs_f64());
        let mut next = HashMap::new();
        let mut processes = Vec::with_capacity(self.previous.len());
        for entry in fs::read_dir("/proc")?.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                continue;
            };
            let Ok(stat) = read_stat(pid) else {
                continue; // The process can exit while /proc is being enumerated.
            };
            let old = self.previous.remove(&stat.id);
            let cpu = old
                .as_ref()
                .and_then(|old| stat.ticks.checked_sub(old.ticks))
                .zip(seconds)
                .zip(self.ticks_per_second)
                .and_then(|((ticks, seconds), hz)| {
                    (seconds > 0.0).then(|| 100.0 * ticks as f64 / hz / seconds)
                });
            let mut meta = match old {
                Some(old)
                    if old.name == stat.name
                        && at.duration_since(old.metadata_at) < METADATA_INTERVAL =>
                {
                    old
                }
                _ => metadata(&stat, at),
            };
            meta.ticks = stat.ticks;
            let ram = self
                .page_size
                .and_then(|size| stat.rss_pages.checked_mul(size));
            next.insert(
                stat.id,
                Previous {
                    exe: meta.exe.clone(),
                    scope: meta.scope.clone(),
                    flatpak_id: meta.flatpak_id.clone(),
                    ..meta
                },
            );
            processes.push(Process {
                stat,
                uid: meta.uid,
                cpu,
                ram,
                exe: meta.exe,
                scope: meta.scope,
                runtime: meta.runtime,
                flatpak_id: meta.flatpak_id,
            });
        }
        self.previous = next;
        self.at = Some(at);
        Ok(processes)
    }

    pub fn reset(&mut self) {
        self.previous.clear();
        self.at = None;
    }
}

pub fn proc_path(pid: i32) -> PathBuf {
    Path::new("/proc").join(pid.to_string())
}

pub fn read_stat(pid: i32) -> io::Result<Stat> {
    let bytes = fs::read(proc_path(pid).join("stat"))?;
    parse_stat(&String::from_utf8_lossy(&bytes))
        .filter(|stat| stat.id.pid == pid)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid process status"))
}

fn parse_stat(stat: &str) -> Option<Stat> {
    // The command name can contain whitespace, parentheses and newlines.
    let (pid, rest) = stat.split_once(" (")?;
    let (name, fields) = rest.rsplit_once(") ")?;
    let fields: Vec<_> = fields.split_ascii_whitespace().take(22).collect();
    let field = |number: usize| fields.get(number - 3).copied();
    Some(Stat {
        id: Identity {
            pid: pid.parse().ok()?,
            start: field(22)?.parse().ok()?,
        },
        name: name
            .chars()
            .map(|c| if c.is_control() { '�' } else { c })
            .collect(),
        state: field(3)?.chars().next()?,
        parent: field(4)?.parse().ok()?,
        nice: field(19)?.parse().ok()?,
        ticks: field(14)?
            .parse::<u64>()
            .ok()?
            .checked_add(field(15)?.parse().ok()?)?,
        rss_pages: field(24)?.parse::<i64>().ok()?.max(0) as u64,
    })
}

pub fn state_label(state: char) -> &'static str {
    match state {
        'R' => "Running",
        'S' => "Sleeping",
        'D' => "Uninterruptible sleep",
        'T' | 't' => "Stopped",
        'Z' => "Zombie",
        'I' => "Idle",
        'X' | 'x' => "Dead",
        _ => "Unknown",
    }
}

pub fn uids(status: &str) -> Option<[u32; 4]> {
    let mut values = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace();
    Some([
        values.next()?.parse().ok()?,
        values.next()?.parse().ok()?,
        values.next()?.parse().ok()?,
        values.next()?.parse().ok()?,
    ])
}

fn metadata(stat: &Stat, at: Instant) -> Previous {
    let base = proc_path(stat.id.pid);
    let uid = fs::read_to_string(base.join("status"))
        .ok()
        .and_then(|status| uids(&status))
        .map(|uid| uid[0]);
    let exe = fs::read_link(base.join("exe")).ok();
    let cgroups = fs::read_to_string(base.join("cgroup")).unwrap_or_default();
    let scope = cgroups
        .lines()
        .filter_map(|line| line.splitn(3, ':').nth(2))
        .flat_map(|path| path.split('/'))
        .find(|part| part.starts_with("app-") && part.ends_with(".scope"))
        .map(|part| part.replace("\\x2d", "-"));
    let flatpak_id = flatpak_id(&base.join("root/.flatpak-info"));
    let runtime = identify_runtime(exe.as_deref(), &cgroups, flatpak_id.is_some());
    Previous {
        name: stat.name.clone(),
        ticks: stat.ticks,
        uid,
        exe,
        scope,
        runtime,
        flatpak_id,
        metadata_at: at,
    }
}

fn flatpak_id(path: &Path) -> Option<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(16 * 1024).read_to_string(&mut text).ok()?;
    let mut application = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            application = line == "[Application]";
        }
        if application {
            if let Some(id) = line.strip_prefix("name=") {
                let valid = id.split('.').count() >= 3
                    && id.split('.').all(|part| {
                        !part.is_empty()
                            && part
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                    });
                return valid.then(|| id.to_owned());
            }
        }
    }
    None
}

fn identify_runtime(exe: Option<&Path>, cgroups: &str, flatpak: bool) -> Option<Runtime> {
    let executable = exe.and_then(Path::file_name).and_then(|name| name.to_str());
    if matches!(
        executable,
        Some(
            "wine"
                | "wine64"
                | "wine-preloader"
                | "wine64-preloader"
                | "wineserver"
                | "wineserver64"
        )
    ) {
        return Some(Runtime::Wine);
    }
    if matches!(
        executable,
        Some("waydroid" | "anbox" | "anbox-session-manager" | "anbox-bridge")
    ) || cgroups.split(['/', '\n']).any(|unit| {
        matches!(
            unit,
            "waydroid-container.service"
                | "lxc.payload.waydroid"
                | "lxc.monitor.waydroid"
                | "anbox-container-manager.service"
        )
    }) {
        return Some(Runtime::Android);
    }
    flatpak.then_some(Runtime::Flatpak)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_process_names_and_kernel_fields() {
        let sample = "123 (a ) weird\nname) S 7 1 1 0 0 0 0 0 0 0 40 20 0 0 20 5 1 0 456 0 9";
        let stat = parse_stat(sample).unwrap();
        assert_eq!(
            stat.id,
            Identity {
                pid: 123,
                start: 456
            }
        );
        assert_eq!(stat.name, "a ) weird�name");
        assert_eq!(
            (stat.parent, stat.nice, stat.ticks, stat.rss_pages),
            (7, 5, 60, 9)
        );
        assert!(parse_stat("123 (truncated) Z 1").is_none());
    }

    #[test]
    fn classifies_only_explicit_runtime_evidence() {
        assert_eq!(
            identify_runtime(Some(Path::new("/usr/bin/wine64-preloader")), "", false),
            Some(Runtime::Wine)
        );
        assert_eq!(
            identify_runtime(None, "0::/lxc.payload.waydroid/child", false),
            Some(Runtime::Android)
        );
        assert_eq!(identify_runtime(None, "", true), Some(Runtime::Flatpak));
        assert_eq!(
            identify_runtime(
                Some(Path::new("/tmp/wine-notes")),
                "0::/app-waydroidish.scope",
                false
            ),
            None
        );
    }
}
