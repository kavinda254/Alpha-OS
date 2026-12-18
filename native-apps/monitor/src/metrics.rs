use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::time::Instant;

type Counters = HashMap<String, [u64; 2]>;

#[derive(Clone, Copy)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
}

impl Memory {
    pub fn percent(self) -> f64 {
        100.0 * self.used as f64 / self.total as f64
    }
}

pub struct Sample {
    pub at: Instant,
    pub cpu: Option<f64>,
    pub ram: Option<Memory>,
    pub disk: Option<[f64; 2]>,
    pub network: Option<[f64; 2]>,
    pub uptime: Option<u64>,
    pub processes: Option<usize>,
}

struct Cpu {
    busy: u64,
    total: u64,
}

struct Snapshot {
    at: Instant,
    cpu: Option<Cpu>,
    disk: Option<Counters>,
    network: Option<Counters>,
}

#[derive(Default)]
pub struct Sampler {
    previous: Option<Snapshot>,
}

impl Sampler {
    pub fn sample(&mut self) -> Sample {
        let at = Instant::now();
        let cpu = File::open("/proc/stat")
            .ok()
            .and_then(|file| BufReader::new(file).lines().next()?.ok())
            .and_then(|line| cpu_counters(&line));
        let disk = read_disk_counters();
        let network = fs::read_to_string("/proc/net/dev")
            .ok()
            .and_then(|text| network_counters(&text));
        let mut sample = Sample {
            at,
            cpu: None,
            ram: fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|text| memory(&text)),
            disk: None,
            network: None,
            uptime: fs::read_to_string("/proc/uptime")
                .ok()
                .and_then(|text| uptime(&text)),
            processes: process_count(),
        };
        if let Some(previous) = &self.previous {
            let elapsed = at.duration_since(previous.at).as_secs_f64();
            sample.cpu = cpu
                .as_ref()
                .zip(previous.cpu.as_ref())
                .and_then(|(new, old)| cpu_usage(new, old));
            sample.disk = disk
                .as_ref()
                .zip(previous.disk.as_ref())
                .and_then(|(new, old)| rates(new, old, elapsed, 512.0));
            sample.network = network
                .as_ref()
                .zip(previous.network.as_ref())
                .and_then(|(new, old)| rates(new, old, elapsed, 1.0));
        }
        self.previous = Some(Snapshot {
            at,
            cpu,
            disk,
            network,
        });
        sample
    }
}

fn cpu_counters(line: &str) -> Option<Cpu> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // Guest time is already included in user and nice. Count idle and I/O wait separately.
    let mut busy = 0_u64;
    let mut total = 0_u64;
    for index in 0..8 {
        let ticks = fields.next()?.parse::<u64>().ok()?;
        total = total.checked_add(ticks)?;
        if index != 3 && index != 4 {
            busy = busy.checked_add(ticks)?;
        }
    }
    Some(Cpu { busy, total })
}

fn cpu_usage(current: &Cpu, previous: &Cpu) -> Option<f64> {
    let busy = current.busy.checked_sub(previous.busy)?;
    let total = current.total.checked_sub(previous.total)?;
    (total > 0 && busy <= total).then(|| 100.0 * busy as f64 / total as f64)
}

fn memory(text: &str) -> Option<Memory> {
    fn kib(text: &str, key: &str) -> Option<u64> {
        let mut fields = text
            .lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace();
        let value = fields.next()?.parse::<u64>().ok()?;
        (fields.next()? == "kB")
            .then(|| value.checked_mul(1024))
            .flatten()
    }
    let total = kib(text, "MemTotal:")?;
    let available = kib(text, "MemAvailable:")?;
    let used = total.checked_sub(available)?;
    (total > 0).then_some(Memory { total, used })
}

fn uptime(text: &str) -> Option<u64> {
    text.split_whitespace()
        .next()?
        .split('.')
        .next()?
        .parse()
        .ok()
}

fn process_count() -> Option<usize> {
    fs::read_dir("/proc").ok()?.try_fold(0, |count, entry| {
        let name = entry.ok()?.file_name();
        let is_pid = name.as_encoded_bytes().iter().all(u8::is_ascii_digit);
        Some(count + usize::from(is_pid))
    })
}

fn read_disk_counters() -> Option<Counters> {
    // Select hardware-backed whole devices to avoid counting partitions and stacked devices twice.
    let mut devices = HashSet::new();
    for entry in fs::read_dir("/sys/block").ok()? {
        let entry = entry.ok()?;
        if entry.path().join("device").exists() {
            devices.insert(entry.file_name().into_string().ok()?);
        }
    }
    disk_counters(&fs::read_to_string("/proc/diskstats").ok()?, &devices)
}

fn disk_counters(text: &str, devices: &HashSet<String>) -> Option<Counters> {
    let mut counters = HashMap::with_capacity(devices.len());
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (major, minor, name) = (fields.next()?, fields.next()?, fields.next()?);
        if devices.contains(name) {
            let read = fields.nth(2)?.parse().ok()?;
            let write = fields.nth(3)?.parse().ok()?;
            counters.insert(format!("{major}:{minor}:{name}"), [read, write]);
        }
    }
    (counters.len() == devices.len()).then_some(counters)
}

fn network_counters(text: &str) -> Option<Counters> {
    let mut counters = HashMap::new();
    for line in text.lines().skip(2) {
        let (name, stats) = line.rsplit_once(':')?;
        let name = name.trim();
        if name != "lo" {
            let mut fields = stats.split_whitespace();
            let received = fields.next()?.parse().ok()?;
            let sent = fields.nth(7)?.parse().ok()?;
            counters.insert(name.into(), [received, sent]);
        }
    }
    Some(counters)
}

fn rates(current: &Counters, previous: &Counters, elapsed: f64, unit: f64) -> Option<[f64; 2]> {
    if elapsed <= 0.0 || current.is_empty() || current.len() != previous.len() {
        return None;
    }
    let mut changes = [0.0, 0.0];
    for (key, values) in current {
        let old = previous.get(key)?;
        for direction in 0..2 {
            changes[direction] += values[direction].checked_sub(old[direction])? as f64;
        }
    }
    Some(changes.map(|delta| delta * unit / elapsed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn cpu_counts_busy_ticks_without_double_counting_guest() {
        let old = cpu_counters("cpu  10 0 10 80 0 0 0 0 4 0").unwrap();
        let new = cpu_counters("cpu  40 0 20 130 10 0 0 0 14 0").unwrap();
        assert_eq!(cpu_usage(&new, &old), Some(40.0));
        assert!(cpu_usage(&old, &new).is_none());
        assert!(cpu_counters("cpu  0 1 2").is_none());
    }

    #[test]
    fn memory_uses_available_memory_and_rejects_missing_fields() {
        let mem = memory("MemTotal: 8192 kB\nMemFree: 1024 kB\nMemAvailable: 6144 kB\n").unwrap();
        assert_eq!(mem.used, 2 * 1024 * 1024);
        assert_eq!(mem.percent(), 25.0);
        assert!(memory("MemTotal: 4096 kB\n").is_none());
        assert!(memory("MemTotal: 0 kB\nMemAvailable: 0 kB\n").is_none());
        assert_eq!(uptime("123456.99 100.00\n"), Some(123456));
    }

    #[test]
    fn disk_uses_whole_device_sectors_and_rejects_topology_changes() {
        let devices = HashSet::from(["sda".into()]);
        let old = disk_counters(
            "8 0 sda 1 0 10 0 1 0 12 0\n8 1 sda1 1 0 4 0 1 0 5 0\n",
            &devices,
        )
        .unwrap();
        let new = disk_counters(
            "8 0 sda 2 0 18 0 2 0 16 0\n8 1 sda1 2 0 12 0 2 0 9 0\n",
            &devices,
        )
        .unwrap();
        assert_eq!(rates(&new, &old, 2.0, 512.0), Some([2048.0, 1024.0]));
        let replacement = disk_counters("8 16 sda 2 0 18 0 2 0 16 0\n", &devices).unwrap();
        assert!(rates(&replacement, &old, 2.0, 512.0).is_none());
        assert!(rates(&old, &new, 2.0, 512.0).is_none());
    }

    #[test]
    fn network_excludes_loopback_and_reports_idle_as_zero() {
        let data = "headers\nheaders\nlo: 999 0 0 0 0 0 0 0 999 0 0 0 0 0 0 0\n eth0: 100 0 0 0 0 0 0 0 20 0 0 0 0 0 0 0\n";
        let counters = network_counters(data).unwrap();
        assert_eq!(counters, HashMap::from([("eth0".into(), [100, 20])]));
        assert_eq!(rates(&counters, &counters, 1.0, 1.0), Some([0.0, 0.0]));
        assert!(rates(&HashMap::new(), &HashMap::new(), 1.0, 1.0).is_none());
    }

    #[test]
    fn reads_live_linux_procfs() {
        let mut sampler = Sampler::default();
        let first = sampler.sample();
        assert!(first.cpu.is_none());
        assert!(first.ram.unwrap().total > 0);
        assert!(first.processes.unwrap() > 0);
        std::thread::sleep(Duration::from_millis(100));
        let second = sampler.sample();
        assert!(second.uptime.unwrap() >= first.uptime.unwrap());
        assert!((0.0..=100.0).contains(&second.cpu.unwrap()));
        if read_disk_counters().is_some_and(|counters| !counters.is_empty()) {
            assert!(second.disk.is_some());
        }
        let network = fs::read_to_string("/proc/net/dev").unwrap();
        if !network_counters(&network).unwrap().is_empty() {
            assert!(second.network.is_some());
        }
    }
}
