use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use glib::variant::{ObjectPath, ToVariant};
use gtk::{gio, glib};

const MANAGER: &str = "org.freedesktop.systemd1";
const PATH: &str = "/org/freedesktop/systemd1";
const UNIT: &str = "org.freedesktop.systemd1.Unit";
const SERVICE: &str = "org.freedesktop.systemd1.Service";
type Unit = (
    String,
    String,
    String,
    String,
    String,
    String,
    ObjectPath,
    u32,
    String,
    ObjectPath,
);

pub struct Entry {
    pub name: String,
    pub description: Option<String>,
    pub active: Option<String>,
    pub substate: Option<String>,
    pub load: Option<String>,
    pub unit_file: Option<String>,
    pub file_state: Option<String>,
    pub object_path: Option<ObjectPath>,
}

pub struct ServiceList {
    pub entries: Vec<Entry>,
    pub unit_files_available: bool,
}

fn bus(session: bool) -> Result<gio::DBusConnection, glib::Error> {
    let bus_type = if session {
        gio::BusType::Session
    } else {
        gio::BusType::System
    };
    gio::bus_get_sync(bus_type, gio::Cancellable::NONE)
}

pub fn list(session: bool) -> Result<ServiceList, String> {
    let bus = bus(session).map_err(|error| error.to_string())?;
    let patterns = vec!["*.service"];
    let options: Vec<String> = Vec::new();
    let args = (&options, &patterns).to_variant();
    let query = |method| {
        bus.call_sync(
            Some(MANAGER),
            PATH,
            "org.freedesktop.systemd1.Manager",
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            1500,
            gio::Cancellable::NONE,
        )
    };
    let (units,): (Vec<Unit>,) = query("ListUnitsByPatterns")
        .map_err(|error| error.to_string())?
        .get()
        .ok_or("Unexpected systemd unit list")?;
    let files = query("ListUnitFilesByPatterns")
        .ok()
        .and_then(|value| value.get::<(Vec<(String, String)>,)>())
        .map(|(files,)| files);
    let unit_files_available = files.is_some();
    let entries = merge(units, files.unwrap_or_default());
    Ok(ServiceList {
        entries,
        unit_files_available,
    })
}

fn merge(units: Vec<Unit>, files: Vec<(String, String)>) -> Vec<Entry> {
    let mut entries = BTreeMap::new();
    for (name, description, load, active, substate, _, path, ..) in units {
        entries.insert(
            name.clone(),
            Entry {
                name,
                description: Some(description),
                active: Some(active),
                substate: Some(substate),
                load: Some(load),
                unit_file: None,
                file_state: None,
                object_path: Some(path),
            },
        );
    }
    for (path, state) in files {
        let Some(name) = Path::new(&path).file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let entry = entries.entry(name.to_owned()).or_insert_with(|| Entry {
            name: name.to_owned(),
            description: None,
            active: None,
            substate: None,
            load: None,
            unit_file: None,
            file_state: None,
            object_path: None,
        });
        entry.file_state = Some(state);
        entry.unit_file = Some(path);
    }
    entries.into_values().collect()
}

pub struct Properties {
    pub main_pid: Option<u32>,
    pub result: Option<String>,
    pub fragment: Option<String>,
}

pub fn properties(session: bool, path: ObjectPath) -> Result<Properties, String> {
    let bus = bus(session).map_err(|error| error.to_string())?;
    let get = |interface: &str| {
        let reply = bus
            .call_sync(
                Some(MANAGER),
                &path,
                "org.freedesktop.DBus.Properties",
                "GetAll",
                Some(&(interface,).to_variant()),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                750,
                gio::Cancellable::NONE,
            )
            .map_err(|error| error.to_string())?;
        reply
            .get::<(HashMap<String, glib::Variant>,)>()
            .map(|(props,)| props)
            .ok_or_else(|| "Unexpected systemd properties".to_owned())
    };
    let unit = get(UNIT)?;
    let service = get(SERVICE)?;
    Ok(Properties {
        main_pid: service
            .get("MainPID")
            .and_then(|pid| pid.get::<u32>())
            .filter(|pid| *pid > 0),
        result: service.get("Result").and_then(glib::Variant::get),
        fragment: unit
            .get("FragmentPath")
            .and_then(|file| file.get::<String>())
            .filter(|file| !file.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_inspection_merges_loaded_and_installed_entries() {
        let object = ObjectPath::try_from("/org/freedesktop/systemd1/unit/test").unwrap();
        let no_job = ObjectPath::try_from("/").unwrap();
        let loaded = vec![(
            "test.service".to_owned(),
            "Test service".to_owned(),
            "loaded".into(),
            "active".into(),
            "running".into(),
            "".into(),
            object,
            0,
            "".into(),
            no_job,
        )];
        let files = vec![
            (
                "/usr/lib/systemd/system/test.service".into(),
                "enabled".into(),
            ),
            (
                "/usr/lib/systemd/system/other.service".into(),
                "disabled".into(),
            ),
        ];
        let entries = merge(loaded, files);
        assert_eq!(entries[0].name, "other.service");
        assert!(entries[0].active.is_none());
        assert_eq!(entries[1].active.as_deref(), Some("active"));
        assert_eq!(entries[1].file_state.as_deref(), Some("enabled"));
    }
}
