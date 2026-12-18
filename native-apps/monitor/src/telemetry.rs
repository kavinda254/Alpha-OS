use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::hardware_bus;
use crate::metrics::{Memory, Rates};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Cpu,
    Memory,
    Gpu,
    Storage,
    Network,
}

pub enum Detail {
    Cpu(CpuInfo),
    Memory(MemoryInfo),
    Gpu(Option<Vec<Gpu>>),
    Storage(Option<Vec<Drive>>),
    Network(Option<Vec<Link>>),
}

#[derive(Default)]
pub struct CpuInfo {
    pub model: Option<String>,
    pub clocks_mhz: Option<(f64, f64)>,
    pub temperature: Option<f64>,
}

pub struct MemoryInfo {
    pub ram: Option<Memory>,
    pub cache: Option<u64>,
    pub swap: Option<(u64, u64)>,
    pub pressure: [Option<f64>; 2],
    pub zram: Option<Vec<Zram>>,
}

pub struct Zram {
    pub name: String,
    pub capacity: Option<u64>,
    // Original data, compressed data, and RAM allocated, in bytes.
    pub sizes: Option<[u64; 3]>,
}

pub struct Gpu {
    pub name: String,
    pub model: Option<String>,
    pub pci: Option<String>,
    pub driver: Option<String>,
    pub version: Option<String>,
    pub utilization: Option<f64>,
    pub temperature: Option<f64>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
}

pub struct Drive {
    pub name: String,
    pub model: Option<String>,
    pub kind: &'static str,
    pub capacity: Option<u64>,
    pub rates: Option<Rates>,
    pub health: Option<String>,
}

pub struct Link {
    pub name: String,
    pub kind: &'static str,
    pub state: Option<String>,
    pub rates: Option<Rates>,
    pub signal: Option<Signal>,
}

pub enum Signal {
    Dbm(f64),
    Quality(u8),
}

impl fmt::Display for Signal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dbm(value) => write!(out, "{value:.0} dBm"),
            Self::Quality(value) => write!(out, "{value}% quality"),
        }
    }
}

type LinkRates = BTreeMap<String, Option<Rates>>;

#[derive(Default)]
pub struct Collector {
    gpu_paths: Option<(Instant, Option<Vec<(String, PathBuf)>>)>,
    gpu_models: HashMap<String, Option<String>>,
    nvidia: Probe<HashMap<String, Nvidia>>,
    health: Probe<HashMap<String, String>>,
    wifi: Probe<HashMap<String, u8>>,
}

impl Collector {
    pub fn detail(
        &mut self,
        section: Section,
        meminfo: Option<&str>,
        ram: Option<Memory>,
        disks: Option<&BTreeMap<String, Option<Rates>>>,
        links: Option<&LinkRates>,
    ) -> Detail {
        let root = Path::new("/");
        match section {
            Section::Cpu => Detail::Cpu(cpu_info(root)),
            Section::Memory => Detail::Memory(memory_info(root, meminfo, ram)),
            Section::Gpu => Detail::Gpu(self.gpus(root)),
            Section::Storage => {
                let health = self
                    .health
                    .get(Duration::from_secs(30), hardware_bus::drive_health);
                Detail::Storage(disks.map(|disks| drives(root, disks, health)))
            }
            Section::Network => Detail::Network(links.map(|links| self.links(root, links))),
        }
    }

    fn gpus(&mut self, root: &Path) -> Option<Vec<Gpu>> {
        let now = Instant::now();
        if self
            .gpu_paths
            .as_ref()
            .is_none_or(|(at, _)| now.duration_since(*at) >= Duration::from_secs(5))
        {
            self.gpu_paths = Some((now, gpu_devices(root)));
        }
        let cards = self.gpu_paths.as_ref()?.1.as_ref()?;
        let has_nvidia = cards
            .iter()
            .any(|(_, device)| hex(device.join("vendor")) == Some(0x10de));
        let nvidia = has_nvidia
            .then(|| self.nvidia.get(Duration::from_secs(5), query_nvidia))
            .flatten();
        Some(
            cards
                .iter()
                .map(|(name, device)| {
                    let slot = device
                        .file_name()
                        .and_then(|name| name.to_str())
                        .and_then(pci_slot);
                    let nvidia = slot.as_ref().and_then(|slot| nvidia?.get(slot));
                    let driver = fs::read_link(device.join("driver"))
                        .ok()
                        .and_then(|path| path.file_name()?.to_str().map(str::to_owned));
                    let version = nvidia.and_then(|gpu| gpu.version.clone()).or_else(|| {
                        text(
                            root.join("sys/module")
                                .join(driver.as_deref()?)
                                .join("version"),
                        )
                    });
                    let vendor = hex(device.join("vendor"));
                    let id = hex(device.join("device"));
                    let revision = hex(device.join("revision"));
                    let pci = vendor
                        .zip(id)
                        .map(|(vendor, id)| format!("{vendor:04x}:{id:04x}"));
                    let model = nvidia
                        .and_then(|gpu| gpu.model.clone())
                        .or_else(|| text(device.join("product_name")))
                        .or_else(|| text(device.join("device_name")))
                        .or_else(|| {
                            text(
                                root.join("run/udev/data")
                                    .join(format!("+pci:{}", slot.as_ref()?)),
                            )?
                            .lines()
                            .find_map(|line| line.strip_prefix("E:ID_MODEL_FROM_DATABASE="))
                            .filter(|value| !value.is_empty())
                            .map(str::to_owned)
                        })
                        .or_else(|| {
                            let (vendor, id) = vendor.zip(id)?;
                            let key = format!("{vendor:04x}:{id:04x}:{revision:?}");
                            self.gpu_models
                                .entry(key)
                                .or_insert_with(|| pci_model(root, vendor, id, revision))
                                .clone()
                        })
                        .or_else(|| text(device.join("of_node/model")));
                    Gpu {
                        name: name.clone(),
                        model,
                        pci,
                        driver,
                        version,
                        utilization: nvidia.and_then(|gpu| gpu.utilization).or_else(|| {
                            number::<f64>(device.join("gpu_busy_percent")).and_then(percent)
                        }),
                        temperature: nvidia
                            .and_then(|gpu| gpu.temperature)
                            .or_else(|| gpu_temperature(device)),
                        vram_used: nvidia
                            .and_then(|gpu| gpu.used)
                            .or_else(|| number(device.join("mem_info_vram_used"))),
                        vram_total: nvidia
                            .and_then(|gpu| gpu.total)
                            .or_else(|| number(device.join("mem_info_vram_total"))),
                    }
                })
                .collect(),
        )
    }

    fn links(&mut self, root: &Path, samples: &LinkRates) -> Vec<Link> {
        let wireless = text(root.join("proc/net/wireless"))
            .map(|text| wireless_levels(&text))
            .unwrap_or_default();
        let mut links = Vec::with_capacity(samples.len());
        let mut nm_names = Vec::new();
        for (name, &rates) in samples {
            let path = root.join("sys/class/net").join(name);
            let kind = link_kind(&path, wireless.contains_key(name));
            let state = text(path.join("operstate"));
            let signal = (state.as_deref() != Some("down"))
                .then(|| wireless.get(name).copied().flatten())
                .flatten()
                .map(Signal::Dbm);
            if kind == "Wi-Fi" && state.as_deref() != Some("down") && signal.is_none() {
                nm_names.push(name.clone());
            }
            links.push(Link {
                name: name.clone(),
                kind,
                state,
                rates,
                signal,
            });
        }
        if !nm_names.is_empty() {
            let names = nm_names.clone();
            let quality = self.wifi.get(Duration::from_secs(5), move || {
                hardware_bus::wifi_quality(&names)
            });
            for link in &mut links {
                if nm_names.contains(&link.name) {
                    link.signal = quality
                        .and_then(|map| map.get(&link.name))
                        .copied()
                        .map(Signal::Quality);
                }
            }
        }
        links
    }
}

fn gpu_devices(root: &Path) -> Option<Vec<(String, PathBuf)>> {
    let drm = children(&root.join("sys/class/drm"));
    let pci = children(&root.join("sys/bus/pci/devices"));
    if drm.is_none() && pci.is_none() {
        return None;
    }
    let mut seen = HashSet::new();
    let mut cards = Vec::new();
    for (name, path) in drm.into_iter().flatten() {
        if !name
            .strip_prefix("card")
            .is_some_and(|index| index.parse::<u32>().is_ok())
        {
            continue;
        }
        if let Ok(device) = fs::canonicalize(path.join("device")) {
            if seen.insert(device.clone()) {
                cards.push((name, device));
            }
        }
    }
    for (slot, path) in pci.into_iter().flatten() {
        let display = text(path.join("class"))
            .and_then(|class| u32::from_str_radix(class.trim_start_matches("0x"), 16).ok())
            .is_some_and(|class| class >> 16 == 0x03);
        if display {
            if let Ok(device) = fs::canonicalize(path) {
                if seen.insert(device.clone()) {
                    cards.push((slot, device));
                }
            }
        }
    }
    Some(cards)
}

struct Probe<T> {
    pending: Option<mpsc::Receiver<(Instant, T)>>,
    started: Option<Instant>,
    last: Option<(Instant, T)>,
}

impl<T> Default for Probe<T> {
    fn default() -> Self {
        Self {
            pending: None,
            started: None,
            last: None,
        }
    }
}

impl<T: Send + 'static> Probe<T> {
    fn get(&mut self, interval: Duration, read: impl FnOnce() -> T + Send + 'static) -> Option<&T> {
        let now = Instant::now();
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(result) => {
                    self.last = Some(result);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && self
                .started
                .is_none_or(|at| now.duration_since(at) >= interval)
        {
            let (send, receive) = mpsc::sync_channel(1);
            self.started = Some(now);
            if std::thread::Builder::new()
                .name("alpha-monitor-hardware".into())
                .spawn(move || {
                    let value = read();
                    let _ = send.send((Instant::now(), value));
                })
                .is_ok()
            {
                self.pending = Some(receive);
            }
        }
        self.last
            .as_ref()
            .filter(|(at, _)| now.duration_since(*at) <= interval * 2)
            .map(|(_, value)| value)
    }
}

fn text(path: impl AsRef<Path>) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim().trim_end_matches('\0').trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn number<T: std::str::FromStr>(path: impl AsRef<Path>) -> Option<T> {
    text(path)?.parse().ok()
}

fn hex(path: impl AsRef<Path>) -> Option<u16> {
    u16::from_str_radix(text(path)?.trim_start_matches("0x"), 16).ok()
}

fn children(path: &Path) -> Option<Vec<(String, PathBuf)>> {
    let mut children = Vec::new();
    for entry in fs::read_dir(path).ok()? {
        let entry = entry.ok()?;
        if let Ok(name) = entry.file_name().into_string() {
            children.push((name, entry.path()));
        }
    }
    children.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Some(children)
}

fn cpu_info(root: &Path) -> CpuInfo {
    let info = text(root.join("proc/cpuinfo"));
    let model = info.as_deref().and_then(|info| {
        ["model name", "Processor", "uarch"]
            .into_iter()
            .find_map(|key| {
                info.lines()
                    .filter_map(|line| line.split_once(':'))
                    .find_map(|(k, v)| {
                        (k.trim() == key && !v.trim().is_empty()).then(|| v.trim().to_owned())
                    })
            })
    });
    let policy_clocks: Vec<_> = children(&root.join("sys/devices/system/cpu/cpufreq"))
        .into_iter()
        .flatten()
        .filter(|(name, _)| {
            name.strip_prefix("policy")
                .is_some_and(|id| id.parse::<u32>().is_ok())
        })
        .filter_map(|(_, path)| {
            number::<u64>(path.join("cpuinfo_cur_freq"))
                .or_else(|| number(path.join("scaling_cur_freq")))
                .filter(|khz| *khz > 0)
                .map(|khz| khz as f64 / 1000.0)
        })
        .collect();
    let clocks_mhz = clock_range(policy_clocks.into_iter()).or_else(|| {
        clock_range(info.as_deref()?.lines().filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "cpu MHz")
                .then(|| value.trim().parse().ok())
                .flatten()
        }))
    });
    CpuInfo {
        model,
        clocks_mhz,
        temperature: cpu_temperature(root),
    }
}

fn clock_range(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    let mut values = values.filter(|value| value.is_finite() && *value > 0.0);
    let first = values.next()?;
    Some(values.fold((first, first), |(lo, hi), value| {
        (lo.min(value), hi.max(value))
    }))
}

fn temperature(value: f64) -> Option<f64> {
    (-273.15..=250.0).contains(&value).then_some(value)
}

fn millidegrees(path: PathBuf) -> Option<f64> {
    temperature(number::<f64>(path)? / 1000.0)
}

fn hwmon_temperatures(path: &Path) -> Vec<(String, f64)> {
    children(path)
        .into_iter()
        .flatten()
        .filter_map(|(name, input)| {
            let sensor = name.strip_suffix("_input")?.strip_prefix("temp")?;
            sensor.parse::<u32>().ok()?;
            if number::<u8>(path.join(format!("temp{sensor}_fault")))
                .is_some_and(|fault| fault != 0)
            {
                return None;
            }
            let label = text(path.join(format!("temp{sensor}_label"))).unwrap_or_default();
            Some((label, millidegrees(input)?))
        })
        .collect()
}

fn cpu_temperature(root: &Path) -> Option<f64> {
    let mut maximum: Option<f64> = None;
    for (_, monitor) in children(&root.join("sys/class/hwmon"))
        .into_iter()
        .flatten()
    {
        if !matches!(
            text(monitor.join("name")).as_deref(),
            Some("coretemp" | "k10temp" | "zenpower" | "cpu_thermal" | "k8temp")
        ) {
            continue;
        }
        let sensors = hwmon_temperatures(&monitor);
        let primary = sensors
            .iter()
            .filter(|(label, _)| label.starts_with("Package") || label == "Tdie")
            .map(|(_, temp)| *temp)
            .reduce(f64::max);
        if let Some(value) =
            primary.or_else(|| sensors.iter().map(|(_, temp)| *temp).reduce(f64::max))
        {
            maximum = Some(maximum.map_or(value, |old| old.max(value)));
        }
    }
    maximum.or_else(|| {
        children(&root.join("sys/class/thermal"))
            .into_iter()
            .flatten()
            .filter(|(name, _)| name.starts_with("thermal_zone"))
            .filter_map(|(_, path)| {
                matches!(
                    text(path.join("type")).as_deref(),
                    Some("x86_pkg_temp" | "cpu-thermal" | "cpu_thermal" | "cpu")
                )
                .then(|| millidegrees(path.join("temp")))
                .flatten()
            })
            .reduce(f64::max)
    })
}

fn gpu_temperature(device: &Path) -> Option<f64> {
    let sensors = children(&device.join("hwmon"))
        .into_iter()
        .flatten()
        .flat_map(|(_, path)| hwmon_temperatures(&path))
        .collect::<Vec<_>>();
    sensors
        .iter()
        .find(|(label, _)| label.eq_ignore_ascii_case("edge") || label.eq_ignore_ascii_case("gpu"))
        .or_else(|| sensors.iter().find(|(label, _)| label.is_empty()))
        .map(|(_, value)| *value)
}

fn percent(value: f64) -> Option<f64> {
    (0.0..=100.0).contains(&value).then_some(value)
}

pub fn meminfo_bytes(text: &str, key: &str) -> Option<u64> {
    let (_, value) = text
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(k, _)| *k == key)?;
    let mut fields = value.split_whitespace();
    let kib = fields.next()?.parse::<u64>().ok()?;
    (fields.next()? == "kB")
        .then(|| kib.checked_mul(1024))
        .flatten()
}

fn pressure(text: &str, kind: &str) -> Option<f64> {
    text.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        if fields.next()? != kind {
            return None;
        }
        percent(
            fields
                .find_map(|field| field.strip_prefix("avg10="))?
                .parse()
                .ok()?,
        )
    })
}

fn memory_info(root: &Path, meminfo: Option<&str>, ram: Option<Memory>) -> MemoryInfo {
    let value = |key| meminfo_bytes(meminfo?, key);
    let swap = value("SwapTotal")
        .zip(value("SwapFree"))
        .and_then(|(total, free)| Some((total.checked_sub(free)?, total)));
    let psi = text(root.join("proc/pressure/memory"));
    let pressure = ["some", "full"].map(|kind| psi.as_deref().and_then(|psi| pressure(psi, kind)));
    let zram = children(&root.join("sys/block")).map(|devices| {
        devices
            .into_iter()
            .filter_map(|(name, path)| {
                name.strip_prefix("zram")?.parse::<u32>().ok()?;
                let sizes = text(path.join("mm_stat")).and_then(|text| {
                    let mut fields = text.split_whitespace();
                    Some([
                        fields.next()?.parse().ok()?,
                        fields.next()?.parse().ok()?,
                        fields.next()?.parse().ok()?,
                    ])
                });
                Some(Zram {
                    name,
                    capacity: number(path.join("disksize")),
                    sizes,
                })
            })
            .collect()
    });
    MemoryInfo {
        ram,
        cache: value("Cached"),
        swap,
        pressure,
        zram,
    }
}

fn drives(
    root: &Path,
    rates: &BTreeMap<String, Option<Rates>>,
    health: Option<&HashMap<String, String>>,
) -> Vec<Drive> {
    rates
        .iter()
        .map(|(name, &rates)| {
            let disk = root.join("sys/block").join(name);
            let model = text(disk.join("device/model"));
            let kind = disk_kind(name, &disk, model.as_deref());
            Drive {
                name: name.clone(),
                model,
                kind,
                rates,
                capacity: number::<u64>(disk.join("size")).and_then(|size| size.checked_mul(512)),
                health: health.and_then(|map| map.get(name)).cloned(),
            }
        })
        .collect()
}

fn disk_kind(name: &str, path: &Path, model: Option<&str>) -> &'static str {
    if name.starts_with("nvme") {
        "NVMe"
    } else if name.starts_with("mmcblk") {
        "MMC / SD"
    } else if name.starts_with("vd")
        || model.is_some_and(|model| model.to_ascii_lowercase().contains("virtual disk"))
    {
        "Virtual disk"
    } else if number::<u8>(path.join("device/type")) == Some(5) {
        "Optical drive"
    } else {
        match number::<u8>(path.join("queue/rotational")) {
            Some(1) => "HDD",
            Some(0) => "SSD / non-rotational",
            _ => "Unavailable",
        }
    }
}

fn link_kind(path: &Path, wireless: bool) -> &'static str {
    if wireless
        || path.join("wireless").is_dir()
        || path.join("phy80211").exists()
        || text(path.join("uevent"))
            .is_some_and(|text| text.lines().any(|line| line == "DEVTYPE=wlan"))
    {
        "Wi-Fi"
    } else if number::<u16>(path.join("type")) == Some(1) {
        if path.join("device").exists() {
            "Ethernet"
        } else {
            "Ethernet (virtual)"
        }
    } else {
        "Other interface"
    }
}

fn wireless_levels(text: &str) -> HashMap<String, Option<f64>> {
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, fields) = line.split_once(':')?;
            let level = fields
                .split_whitespace()
                .nth(2)
                .and_then(|level| level.trim_end_matches('.').parse::<f64>().ok())
                .filter(|level| (-200.0..0.0).contains(level));
            Some((name.trim().to_owned(), level))
        })
        .collect()
}

fn pci_slot(slot: &str) -> Option<String> {
    let (domain, address) = slot.split_once(':')?;
    let domain = u16::from_str_radix(domain, 16).ok()?;
    (!address.is_empty()).then(|| format!("{domain:04x}:{}", address.to_ascii_lowercase()))
}

fn pci_model(root: &Path, vendor: u16, device: u16, revision: Option<u16>) -> Option<String> {
    if let (0x1002, Some(revision)) = (vendor, revision) {
        if let Some(db) = text(root.join("usr/share/libdrm/amdgpu.ids")) {
            let found = db.lines().find_map(|line| {
                let mut fields = line.splitn(3, ',').map(str::trim);
                let id = u16::from_str_radix(fields.next()?, 16).ok()?;
                let rev = u16::from_str_radix(fields.next()?, 16).ok()?;
                let model = fields.next()?;
                (id == device && rev == revision && !model.is_empty()).then(|| model.to_owned())
            });
            if found.is_some() {
                return found;
            }
        }
    }
    let db = [
        "usr/share/misc/pci.ids",
        "usr/share/hwdata/pci.ids",
        "usr/share/pci.ids",
    ]
    .into_iter()
    .find_map(|path| text(root.join(path)))?;
    pci_database_name(&db, vendor, device)
}

fn pci_database_name(db: &str, vendor: u16, device: u16) -> Option<String> {
    let mut found_vendor = false;
    for line in db
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let (id, name) = match line.trim_start().split_once(char::is_whitespace) {
            Some((id, name)) => (u16::from_str_radix(id, 16).ok(), name.trim()),
            None => continue,
        };
        if !line.starts_with('\t') {
            if found_vendor {
                break;
            }
            found_vendor = id == Some(vendor);
        } else if found_vendor
            && !line.starts_with("\t\t")
            && id == Some(device)
            && !name.is_empty()
        {
            return Some(name.to_owned());
        }
    }
    None
}

#[derive(Default)]
struct Nvidia {
    model: Option<String>,
    version: Option<String>,
    utilization: Option<f64>,
    temperature: Option<f64>,
    used: Option<u64>,
    total: Option<u64>,
}

fn query_nvidia() -> HashMap<String, Nvidia> {
    let query = Command::new("timeout")
        .args(["--signal=KILL", "1s", "nvidia-smi",
            "--query-gpu=pci.bus_id,name,driver_version,utilization.gpu,temperature.gpu,memory.used,memory.total",
            "--format=csv,noheader,nounits"])
        .output();
    query
        .ok()
        .filter(|output| output.status.success())
        .map(|output| nvidia_csv(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

fn nvidia_csv(report: &str) -> HashMap<String, Nvidia> {
    report
        .lines()
        .filter_map(|line| {
            // pci.bus_id is first. Parse the fixed numeric tail from the right so a
            // comma in a product name does not shift any of the measurements.
            let (slot, rest) = line.split_once(',')?;
            let mut fields = rest.rsplitn(6, ',').map(str::trim);
            let mib = |value: &str| value.parse::<u64>().ok()?.checked_mul(1024 * 1024);
            let available = |value: &str| {
                (!value.is_empty() && !value.starts_with('[') && value != "N/A")
                    .then(|| value.trim_matches('"').to_owned())
            };
            Some((
                pci_slot(slot.trim())?,
                Nvidia {
                    total: mib(fields.next()?),
                    used: mib(fields.next()?),
                    temperature: fields.next()?.parse().ok().and_then(temperature),
                    utilization: fields.next()?.parse().ok().and_then(percent),
                    version: available(fields.next()?),
                    model: available(fields.next()?),
                },
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Files(PathBuf);

    impl Files {
        fn new() -> Self {
            Self(gtk::glib::mkdtemp(std::env::temp_dir().join("alpha-telemetry-XXXXXX")).unwrap())
        }

        fn put(&self, path: &str, data: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn cpu_model_current_clocks_and_cpu_sensor() {
        let f = Files::new();
        f.put(
            "proc/cpuinfo",
            "processor : 0\nmodel name : Example Processor\ncpu MHz : 1900.0\n",
        );
        assert_eq!(cpu_info(&f.0).clocks_mhz, Some((1900.0, 1900.0)));
        f.put(
            "sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq",
            "2300000",
        );
        f.put(
            "sys/devices/system/cpu/cpufreq/policy0/cpuinfo_cur_freq",
            "2200000",
        );
        f.put(
            "sys/devices/system/cpu/cpufreq/policy1/scaling_cur_freq",
            "3600000",
        );
        f.put("sys/class/hwmon/hwmon0/name", "amdgpu");
        f.put("sys/class/hwmon/hwmon0/temp1_input", "98000");
        f.put("sys/class/hwmon/hwmon1/name", "k10temp");
        f.put("sys/class/hwmon/hwmon1/temp1_input", "71000");
        f.put("sys/class/hwmon/hwmon1/temp1_label", "Tctl");
        f.put("sys/class/hwmon/hwmon1/temp2_input", "65000");
        f.put("sys/class/hwmon/hwmon1/temp2_label", "Tdie");
        let cpu = cpu_info(&f.0);
        assert_eq!(cpu.model.as_deref(), Some("Example Processor"));
        assert_eq!(cpu.clocks_mhz, Some((2200.0, 3600.0)));
        assert_eq!(cpu.temperature, Some(65.0));
        assert!(cpu_info(&Files::new().0).temperature.is_none());
    }

    #[test]
    fn memory_cache_swap_zram_and_pressure_units() {
        let f = Files::new();
        f.put("proc/pressure/memory", "some avg10=0.00 avg60=3.14 avg300=0.25 total=789\nfull avg10=1.25 avg60=0.09 avg300=1.00 total=430");
        f.put("sys/block/zram0/disksize", "1048576");
        f.put("sys/block/zram0/mm_stat", "8224 2168 4096 0 0 0 0");
        let meminfo = "Cached: 750 kB\nSwapCached: 800 kB\nSwapTotal: 1024 kB\nSwapFree: 256 kB";
        let info = memory_info(&f.0, Some(meminfo), None);
        assert_eq!(info.cache, Some(750 * 1024));
        assert_eq!(info.swap, Some((768 * 1024, 1024 * 1024)));
        assert_eq!(info.pressure, [Some(0.0), Some(1.25)]);
        let zram = &info.zram.unwrap()[0];
        assert_eq!(zram.capacity, Some(1048576));
        assert_eq!(zram.sizes, Some([8224, 2168, 4096]));
        let missing = memory_info(
            &Files::new().0,
            Some("SwapTotal: 0 kB\nSwapFree: 0 kB"),
            None,
        );
        assert_eq!(missing.swap, Some((0, 0)));
        assert!(missing.cache.is_none());
        assert!(missing.zram.is_none());
        assert_eq!(missing.pressure, [None; 2]);
    }

    #[test]
    fn drm_sensor_and_pci_database_preserve_missing_fields() {
        let f = Files::new();
        f.put("sys/class/drm/card2/device/vendor", "0x1002");
        f.put("sys/class/drm/card2/device/device", "0x1114");
        f.put("sys/class/drm/card2/device/revision", "0xc2");
        f.put("sys/class/drm/card2/device/gpu_busy_percent", "27");
        f.put("sys/class/drm/card2/device/mem_info_vram_total", "8388608");
        f.put(
            "sys/class/drm/card2/device/hwmon/hwmon0/temp1_label",
            "edge",
        );
        f.put(
            "sys/class/drm/card2/device/hwmon/hwmon0/temp1_input",
            "51300",
        );
        f.put("sys/class/drm/card2-HDMI-A-1/device/vendor", "0x1002");
        f.put("sys/bus/pci/devices/0000:01:00.0/class", "0x030200");
        f.put("sys/bus/pci/devices/0000:01:00.0/vendor", "0x8086");
        f.put("sys/bus/pci/devices/0000:01:00.0/device", "0x1234");
        f.put("sys/bus/pci/devices/0000:02:00.0/class", "0x020000");
        f.put("usr/share/libdrm/amdgpu.ids", "1114, C2, Radeon Sample\n");
        let mut state = Collector::default();
        let cards = state.gpus(&f.0).unwrap();
        assert_eq!(cards.len(), 2);
        let gpu = &cards[0];
        assert_eq!(gpu.name, "card2");
        assert_eq!(gpu.model.as_deref(), Some("Radeon Sample"));
        assert_eq!(gpu.pci.as_deref(), Some("1002:1114"));
        assert_eq!(gpu.utilization, Some(27.0));
        assert_eq!(gpu.temperature, Some(51.3));
        assert_eq!(gpu.vram_total, Some(8388608));
        assert!(gpu.vram_used.is_none());
        assert!(gpu.driver.is_none());
        assert_eq!(cards[1].pci.as_deref(), Some("8086:1234"));
        assert!(cards[1].utilization.is_none());
        assert_eq!(
            pci_database_name(
                "1002 Radeon\n\t1114 GPU name\n\t\t0102 0304 Subsystem\n8086 Other",
                0x1002,
                0x1114
            )
            .as_deref(),
            Some("GPU name")
        );
    }

    #[test]
    fn nvidia_merges_by_pci_address_and_keeps_unsupported_telemetry_empty() {
        let data = nvidia_csv(
            "00000000:02:00.0, Sample, with comma, 565.10, 40, [Not Supported], 25, 100",
        );
        let sample = &data["0000:02:00.0"];
        assert_eq!(sample.model.as_deref(), Some("Sample, with comma"));
        assert_eq!(sample.version.as_deref(), Some("565.10"));
        assert_eq!(sample.used, Some(25 * 1024 * 1024));
        assert_eq!(sample.total, Some(100 * 1024 * 1024));
        assert_eq!(sample.utilization, Some(40.0));
        assert!(sample.temperature.is_none());
    }

    #[test]
    fn storage_uses_kernel_sector_units_and_reported_device_types() {
        let f = Files::new();
        f.put("sys/block/sda/size", "200");
        f.put("sys/block/sda/queue/rotational", "1");
        f.put("sys/block/sdb/queue/rotational", "0");
        f.put("sys/block/vda/queue/rotational", "0");
        let rates = BTreeMap::from([
            ("sda".into(), Some([2048.0, 0.0])),
            ("sdb".into(), None),
            ("nvme0n1".into(), None),
            ("vda".into(), None),
        ]);
        let health = HashMap::from([("sda".into(), "SMART reports no failure".into())]);
        let disks = drives(&f.0, &rates, Some(&health));
        assert_eq!(
            disks.iter().map(|disk| disk.kind).collect::<Vec<_>>(),
            ["NVMe", "HDD", "SSD / non-rotational", "Virtual disk"]
        );
        assert_eq!(disks[1].capacity, Some(102400));
        assert_eq!(disks[1].rates, Some([2048.0, 0.0]));
        assert_eq!(disks[1].health.as_deref(), Some("SMART reports no failure"));
        assert!(disks[2].health.is_none());
    }

    #[test]
    fn network_distinguishes_wired_and_wireless_with_real_units() {
        let f = Files::new();
        f.put(
            "proc/net/wireless",
            "headers\nheaders\nwlan0: 0000 50. -53. -89. 0 0 0\nwlan1: 0000 19. 27. 00. 0 0",
        );
        f.put("sys/class/net/eth0/type", "1");
        f.put("sys/class/net/eth0/device/vendor", "0x8086");
        f.put("sys/class/net/wlan0/operstate", "up");
        f.put("sys/class/net/wlan1/operstate", "down");
        let rates = BTreeMap::from([
            ("eth0".into(), Some([400.0, 100.0])),
            ("wlan0".into(), Some([500.0, 200.0])),
            ("wlan1".into(), None),
        ]);
        let links = Collector::default().links(&f.0, &rates);
        assert_eq!(links[0].kind, "Ethernet");
        assert!(links[0].signal.is_none());
        assert_eq!(links[1].kind, "Wi-Fi");
        assert_eq!(
            links[1].signal.as_ref().map(ToString::to_string).as_deref(),
            Some("-53 dBm")
        );
        assert_eq!(links[1].rates, Some([500.0, 200.0]));
        assert_eq!(links[2].kind, "Wi-Fi");
        assert!(links[2].signal.is_none());
    }
}
