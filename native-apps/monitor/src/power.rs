use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use glib::variant::ToVariant;
use gtk::{gio, glib};

const SYS: &str = "/sys";

#[derive(Debug)]
pub struct Battery {
    pub name: String,
    pub model: Option<String>,
    pub status: Option<String>,
    pub charge: Option<f64>,
    pub health: Option<f64>,
    pub cycles: Option<u64>,
    pub watts: Option<f64>,
}

#[derive(Default)]
pub struct Power {
    pub batteries: Option<Vec<Battery>>,
    pub packages: Vec<(String, Option<f64>)>,
    pub profile: Option<String>,
}

#[derive(Default)]
pub struct PowerSampler {
    previous: BTreeMap<String, Energy>,
    profile: Option<(Instant, Option<String>)>,
}

struct Energy {
    name: String,
    at: Instant,
    reading: u64,
    range: Option<u64>,
}

impl PowerSampler {
    pub fn sample(&mut self) -> Power {
        let now = Instant::now();
        if self
            .profile
            .as_ref()
            .is_none_or(|(at, _)| now.duration_since(*at) >= Duration::from_secs(12))
        {
            self.profile = Some((now, active_profile()));
        }
        let current = package_energy(Path::new(SYS), now);
        let packages = current
            .iter()
            .map(|(id, energy)| {
                let reading = self
                    .previous
                    .get(id)
                    .and_then(|old| average_watts(old, energy));
                (energy.name.clone(), reading)
            })
            .collect();
        self.previous = current;
        Power {
            batteries: batteries(Path::new(SYS)),
            packages,
            profile: self
                .profile
                .as_ref()
                .and_then(|(_, profile)| profile.clone()),
        }
    }
}

fn read(path: &Path, key: &str) -> Option<String> {
    let data = fs::read_to_string(path.join(key)).ok()?;
    let value = data.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn number<T: std::str::FromStr>(path: &Path, key: &str) -> Option<T> {
    read(path, key)?.parse().ok()
}

fn batteries(sys: &Path) -> Option<Vec<Battery>> {
    let mut list = Vec::new();
    for item in fs::read_dir(sys.join("class/power_supply")).ok()?.flatten() {
        let path = item.path();
        if read(&path, "type").as_deref() != Some("Battery")
            || number::<u8>(&path, "present") == Some(0)
        {
            continue;
        }
        let ratio = |current, design| {
            let actual = number::<u64>(&path, current)?;
            let rated = number::<u64>(&path, design)?;
            (rated > 0).then(|| 100.0 * actual as f64 / rated as f64)
        };
        let watts = number::<i64>(&path, "power_now")
            .map(|power| power.unsigned_abs() as f64 / 1_000_000.0)
            .or_else(|| {
                let voltage = number::<u64>(&path, "voltage_now")?;
                let current = number::<i64>(&path, "current_now")?;
                (voltage > 0)
                    .then(|| voltage as f64 * current.unsigned_abs() as f64 / 1_000_000_000_000.0)
            });
        list.push(Battery {
            name: item.file_name().to_string_lossy().into_owned(),
            model: read(&path, "model_name"),
            status: read(&path, "status"),
            charge: number::<f64>(&path, "capacity").filter(|value| (0.0..=100.0).contains(value)),
            health: ratio("energy_full", "energy_full_design")
                .or_else(|| ratio("charge_full", "charge_full_design")),
            cycles: number(&path, "cycle_count"),
            watts,
        });
    }
    list.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Some(list)
}

fn package_energy(sys: &Path, at: Instant) -> BTreeMap<String, Energy> {
    let mut results = BTreeMap::new();
    let Ok(zones) = fs::read_dir(sys.join("class/powercap")) else {
        return results;
    };
    for item in zones.flatten() {
        let id = item.file_name().to_string_lossy().into_owned();
        let Some((driver, index)) = id.split_once(':') else {
            continue;
        };
        if !driver.contains("rapl") || index.parse::<u32>().is_err() {
            continue;
        }
        let path = item.path();
        let Some(name) = read(&path, "name").filter(|name| name.starts_with("package")) else {
            continue;
        };
        if let Some(reading) = number(&path, "energy_uj") {
            results.insert(
                id,
                Energy {
                    name,
                    at,
                    reading,
                    range: number(&path, "max_energy_range_uj"),
                },
            );
        }
    }
    results
}

fn average_watts(old: &Energy, new: &Energy) -> Option<f64> {
    let elapsed = new.at.checked_duration_since(old.at)?.as_secs_f64();
    if elapsed <= 0.0 || elapsed > 30.0 || old.name != new.name || old.range != new.range {
        return None;
    }
    let delta = new.reading.checked_sub(old.reading).or_else(|| {
        let range = old.range?;
        // Allow one wrap across the end of the counter, while rejecting ordinary resets.
        (old.reading > range - range / 4 && new.reading < range / 4)
            .then(|| range.checked_sub(old.reading)?.checked_add(new.reading))
            .flatten()
    })?;
    Some(delta as f64 / elapsed / 1_000_000.0)
}

fn active_profile() -> Option<String> {
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
    [
        (
            "org.freedesktop.UPower.PowerProfiles",
            "/org/freedesktop/UPower/PowerProfiles",
        ),
        ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
    ]
    .into_iter()
    .find_map(|(service, path)| {
        let (profile,): (glib::Variant,) = bus
            .call_sync(
                Some(service),
                path,
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&(service, "ActiveProfile").to_variant()),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                350,
                gio::Cancellable::NONE,
            )
            .ok()?
            .get()?;
        let profile = profile.get::<String>()?;
        Some(match profile.as_str() {
            "power-saver" => "Eco".into(),
            "balanced" => "Balanced".into(),
            "performance" => "Turbo".into(),
            _ => profile,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_uses_battery_units_and_separates_rapl_domains() {
        let root = glib::mkdtemp(std::env::temp_dir().join("alpha-power-XXXXXX")).unwrap();
        let battery = root.join("class/power_supply/BAT0");
        fs::create_dir_all(&battery).unwrap();
        for (key, value) in [
            ("type", "Battery"),
            ("status", "Discharging"),
            ("charge_full", "4500000"),
            ("charge_full_design", "5000000"),
            ("capacity", "63"),
            ("current_now", "-1200000"),
            ("voltage_now", "10000000"),
        ] {
            fs::write(battery.join(key), value).unwrap();
        }
        let values = batteries(&root).unwrap();
        assert_eq!(values[0].health, Some(90.0));
        assert_eq!(values[0].charge, Some(63.0));
        assert_eq!(values[0].watts, Some(12.0));
        assert_eq!(values[0].cycles, None);
        let zones = root.join("class/powercap");
        for (id, name) in [("intel-rapl:0", "package-0"), ("intel-rapl:0:0", "core")] {
            fs::create_dir_all(zones.join(id)).unwrap();
            fs::write(zones.join(id).join("name"), name).unwrap();
            fs::write(zones.join(id).join("energy_uj"), "99000000").unwrap();
            fs::write(zones.join(id).join("max_energy_range_uj"), "100000000").unwrap();
        }
        let now = Instant::now();
        let old = package_energy(&root, now);
        assert_eq!(old.len(), 1);
        fs::write(zones.join("intel-rapl:0/energy_uj"), "19000000").unwrap();
        let new = package_energy(&root, now + Duration::from_secs(2));
        assert_eq!(
            average_watts(&old["intel-rapl:0"], &new["intel-rapl:0"]),
            Some(10.0)
        );
        fs::remove_dir_all(root).unwrap();
    }
}
