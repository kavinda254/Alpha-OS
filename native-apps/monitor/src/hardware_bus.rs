use std::collections::HashMap;
use std::path::Path;

use glib::variant::{ObjectPath, ToVariant};
use gtk::{gio, glib};

type Properties = HashMap<String, glib::Variant>;
type Interfaces = HashMap<String, Properties>;
type Objects = HashMap<ObjectPath, Interfaces>;

const UDISKS: &str = "org.freedesktop.UDisks2";
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const NM: &str = "org.freedesktop.NetworkManager";

fn system_bus() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()
}

pub fn drive_health() -> HashMap<String, String> {
    let objects = system_bus().and_then(|bus| {
        bus.call_sync(
            Some(UDISKS),
            "/org/freedesktop/UDisks2",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            600,
            gio::Cancellable::NONE,
        )
        .ok()?
        .get::<(Objects,)>()
        .map(|(objects,)| objects)
    });
    objects.as_ref().map_or_else(HashMap::new, health_by_device)
}

fn health_by_device(objects: &Objects) -> HashMap<String, String> {
    objects
        .values()
        .filter_map(|interfaces| {
            let block = interfaces.get(BLOCK)?;
            let device: Vec<u8> = block.get("Device")?.get()?;
            let device = std::str::from_utf8(&device).ok()?.trim_end_matches('\0');
            let name = Path::new(device)
                .strip_prefix("/dev")
                .ok()?
                .file_name()?
                .to_str()?;
            let drive_path: ObjectPath = block.get("Drive")?.get()?;
            let drive = objects.get(&drive_path);
            let health = drive
                .and_then(|interfaces| interfaces.get(ATA))
                .and_then(ata_health)
                .or_else(|| {
                    interfaces
                        .get(NVME)
                        .or_else(|| drive?.get(NVME))
                        .and_then(nvme_health)
                })?;
            Some((name.to_owned(), health))
        })
        .collect()
}

fn ata_health(props: &Properties) -> Option<String> {
    if !props.get("SmartEnabled")?.get::<bool>()? || props.get("SmartUpdated")?.get::<u64>()? == 0 {
        return None;
    }
    let failing = props.get("SmartFailing")?.get::<bool>()?;
    let mut status = if failing {
        "SMART reports a failing drive"
    } else {
        "SMART reports no failure"
    }
    .to_owned();
    if let Some(sectors) = props
        .get("SmartNumBadSectors")
        .and_then(|value| value.get::<i64>())
        .filter(|n| *n > 0)
    {
        status.push_str(&format!(" · {sectors} bad sectors"));
    }
    Some(status)
}

fn nvme_health(props: &Properties) -> Option<String> {
    if props.get("SmartUpdated")?.get::<u64>()? == 0 {
        return None;
    }
    let warnings = props.get("SmartCriticalWarning")?.get::<Vec<String>>()?;
    if warnings.is_empty() {
        Some("No NVMe critical warnings reported".into())
    } else {
        Some(format!("NVMe health warnings: {}", warnings.join(", ")))
    }
}

pub fn wifi_quality(names: &[String]) -> HashMap<String, u8> {
    let Some(bus) = system_bus() else {
        return HashMap::new();
    };
    names
        .iter()
        .filter_map(|name| {
            let (device,): (ObjectPath,) = bus
                .call_sync(
                    Some(NM),
                    "/org/freedesktop/NetworkManager",
                    NM,
                    "GetDeviceByIpIface",
                    Some(&(name.as_str(),).to_variant()),
                    None,
                    gio::DBusCallFlags::NO_AUTO_START,
                    250,
                    gio::Cancellable::NONE,
                )
                .ok()?
                .get()?;
            let ap = nm_property(
                &bus,
                &device,
                "org.freedesktop.NetworkManager.Device.Wireless",
                "ActiveAccessPoint",
            )?
            .get::<ObjectPath>()?;
            if ap.as_str() == "/" {
                return None;
            }
            let strength = nm_property(
                &bus,
                &ap,
                "org.freedesktop.NetworkManager.AccessPoint",
                "Strength",
            )?
            .get::<u8>()?;
            (strength <= 100).then(|| (name.clone(), strength))
        })
        .collect()
}

fn nm_property(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    name: &str,
) -> Option<glib::Variant> {
    let reply = bus
        .call_sync(
            Some(NM),
            path,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(interface, name).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            250,
            gio::Cancellable::NONE,
        )
        .ok()?;
    reply.get::<(glib::Variant,)>().map(|(value,)| value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_health_requires_a_sample_and_keeps_nvme_warnings() {
        let block = ObjectPath::try_from("/org/freedesktop/UDisks2/block_devices/sda").unwrap();
        let drive = ObjectPath::try_from("/org/freedesktop/UDisks2/drives/example").unwrap();
        let nvme = ObjectPath::try_from("/org/freedesktop/UDisks2/block_devices/nvme0n1").unwrap();
        let storage = HashMap::from([
            (
                block,
                HashMap::from([(
                    BLOCK.to_owned(),
                    HashMap::from([
                        ("Device".to_owned(), b"/dev/sda\0".as_slice().to_variant()),
                        ("Drive".to_owned(), drive.to_variant()),
                    ]),
                )]),
            ),
            (
                drive.clone(),
                HashMap::from([(
                    ATA.to_owned(),
                    HashMap::from([
                        ("SmartEnabled".to_owned(), true.to_variant()),
                        ("SmartUpdated".to_owned(), 0_u64.to_variant()),
                        ("SmartFailing".to_owned(), false.to_variant()),
                    ]),
                )]),
            ),
            (
                nvme,
                HashMap::from([
                    (
                        BLOCK.to_owned(),
                        HashMap::from([
                            (
                                "Device".to_owned(),
                                b"/dev/nvme0n1\0".as_slice().to_variant(),
                            ),
                            ("Drive".to_owned(), drive.to_variant()),
                        ]),
                    ),
                    (
                        NVME.to_owned(),
                        HashMap::from([
                            ("SmartUpdated".to_owned(), 100_u64.to_variant()),
                            (
                                "SmartCriticalWarning".to_owned(),
                                vec!["temperature".to_owned()].to_variant(),
                            ),
                        ]),
                    ),
                ]),
            ),
        ]);
        let (roundtrip,): (Objects,) = (storage,).to_variant().get().unwrap();
        let health = health_by_device(&roundtrip);
        assert!(!health.contains_key("sda"));
        assert_eq!(health["nvme0n1"], "NVMe health warnings: temperature");
        let ata = HashMap::from([
            ("SmartEnabled".into(), true.to_variant()),
            ("SmartUpdated".into(), 10_u64.to_variant()),
            ("SmartFailing".into(), true.to_variant()),
            ("SmartNumBadSectors".into(), 4_i64.to_variant()),
        ]);
        assert_eq!(
            ata_health(&ata).as_deref(),
            Some("SMART reports a failing drive · 4 bad sectors")
        );
    }
}
