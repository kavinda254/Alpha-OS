use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gio::prelude::*;
use gtk::gio;

use crate::processes::{state_label, Identity, Process, Runtime};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Key {
    Process(Identity),
    App(String),
}

pub struct Row {
    pub key: Key,
    pub parent: Option<Key>,
    pub process: Option<Rc<Process>>,
    pub name: String,
    pub icon: gio::Icon,
    pub cpu: Option<f64>,
    pub ram: Option<u64>,
    pub status: &'static str,
    pub runtime: Option<Runtime>,
    pub flatpak: bool,
    pub count: usize,
    search: String,
}

impl Row {
    pub fn matches(&self, query: &str) -> bool {
        query
            .split_whitespace()
            .all(|word| self.search.contains(word))
    }

    pub fn runtime_label(&self) -> &'static str {
        runtime_label(self.runtime, self.flatpak)
    }
}

#[derive(Clone)]
struct App {
    key: String,
    name: String,
    icon: gio::Icon,
    runtime: Option<Runtime>,
    flatpak: bool,
}

#[derive(Default)]
pub struct DesktopCatalog {
    ids: HashMap<String, App>,
    executables: HashMap<PathBuf, Option<String>>,
}

impl DesktopCatalog {
    pub fn load() -> Self {
        Self::from_apps(gio::AppInfo::all())
    }

    pub(crate) fn from_apps(apps: impl IntoIterator<Item = gio::AppInfo>) -> Self {
        let mut catalog = Self::default();
        for app in apps.into_iter().filter(|app| app.should_show()) {
            let Some(id) = app
                .id()
                .and_then(|id| id.strip_suffix(".desktop").map(str::to_owned))
            else {
                continue;
            };
            let entry = App {
                key: id.clone(),
                name: app.display_name().into(),
                icon: app.icon().unwrap_or_else(application_icon),
                runtime: None,
                flatpak: false,
            };
            catalog.ids.insert(id.clone(), entry);
            let executable = app.executable();
            if let Some(exe) = executable.file_name().and_then(|name| name.to_str()) {
                // Shared interpreters and launch wrappers cannot identify an application.
                if !matches!(
                    exe,
                    "env"
                        | "sh"
                        | "bash"
                        | "dash"
                        | "flatpak"
                        | "snap"
                        | "wine"
                        | "wine64"
                        | "java"
                        | "node"
                        | "perl"
                        | "ruby"
                        | "electron"
                ) && !exe.starts_with("python")
                {
                    let path = if executable.is_absolute() {
                        Some(executable)
                    } else {
                        gtk::glib::find_program_in_path(executable)
                    };
                    if let Some(path) = path.and_then(|path| path.canonicalize().ok()) {
                        catalog
                            .executables
                            .entry(path)
                            .and_modify(|target| *target = None)
                            .or_insert(Some(id));
                    }
                }
            }
        }
        catalog
    }

    fn from_scope(&self, scope: &str) -> Option<&App> {
        let scope = scope.strip_prefix("app-")?.strip_suffix(".scope")?;
        let candidate = scope
            .rsplit_once('-')
            .filter(|(_, token)| !token.is_empty() && token.bytes().all(|c| c.is_ascii_hexdigit()));
        [Some(scope), candidate.map(|(id, _)| id)]
            .into_iter()
            .flatten()
            .find_map(|id| {
                self.ids.get(id).or_else(|| {
                    ["gnome-", "KDE-", "flatpak-"]
                        .iter()
                        .find_map(|prefix| self.ids.get(id.strip_prefix(prefix)?))
                })
            })
    }

    fn direct(&self, process: &Process) -> Option<App> {
        if let Some(id) = process.flatpak_id.as_deref() {
            let mut app = self.ids.get(id).cloned().unwrap_or_else(|| App {
                key: id.into(),
                name: id.into(),
                icon: application_icon(),
                runtime: None,
                flatpak: true,
            });
            app.runtime = Some(process.runtime.unwrap_or(Runtime::Flatpak));
            app.flatpak = true;
            return Some(app);
        }
        if let Some(mut app) = process
            .scope
            .as_deref()
            .and_then(|scope| self.from_scope(scope))
            .cloned()
        {
            app.runtime = process.runtime;
            return Some(app);
        }
        let exe = process.exe.as_ref()?;
        let mut app = self.ids.get(self.executables.get(exe)?.as_ref()?)?.clone();
        app.runtime = process.runtime;
        Some(app)
    }
}

fn application_icon() -> gio::Icon {
    gio::ThemedIcon::new("application-x-executable-symbolic").upcast()
}

fn runtime_icon(runtime: Runtime) -> gio::Icon {
    let name = match runtime {
        Runtime::Wine => "wine",
        Runtime::Flatpak => "application-x-executable-symbolic",
        Runtime::Android => "phone-symbolic",
    };
    gio::ThemedIcon::from_names(&[name, "application-x-executable-symbolic"]).upcast()
}

fn parent_of<'a>(
    process: &Process,
    by_pid: &HashMap<i32, &'a Rc<Process>>,
) -> Option<&'a Rc<Process>> {
    by_pid.get(&process.stat.parent).copied().filter(|parent| {
        parent.stat.id != process.stat.id && parent.stat.id.start <= process.stat.id.start
    })
}

fn attributed(
    process: &Process,
    by_pid: &HashMap<i32, &Rc<Process>>,
    desktop: &DesktopCatalog,
) -> Option<App> {
    // Keep independent runtime instances separate when no desktop ID is available.
    let mut runtime = process.runtime;
    let mut runtime_root = runtime.map(|kind| (kind, process.stat.id, &process.stat.name));
    let mut current = process;
    for _ in 0..128 {
        if let Some(mut app) = desktop.direct(current) {
            app.runtime = runtime.or(app.runtime);
            return Some(app);
        }
        let Some(parent) = parent_of(current, by_pid) else {
            break;
        };
        if current.uid.is_none() || current.uid != parent.uid {
            break;
        }
        if let (Some(child_scope), Some(parent_scope)) = (&current.scope, &parent.scope) {
            if child_scope != parent_scope {
                break;
            }
        } else if current.scope.is_some() {
            break;
        }
        if let Some(kind) = parent.runtime {
            if runtime.is_some_and(|old| old != kind) {
                break;
            }
            runtime = Some(kind);
            runtime_root = Some((kind, parent.stat.id, &parent.stat.name));
        }
        current = parent;
    }
    runtime_root.map(|(kind, root, name)| App {
        key: format!("{}:{}:{}", kind.label(), root.pid, root.start),
        name: match kind {
            Runtime::Wine => format!("{name} (Wine)"),
            _ => kind.label().into(),
        },
        icon: runtime_icon(kind),
        runtime: Some(kind),
        flatpak: false,
    })
}

pub fn rows(processes: &[Rc<Process>], desktop: &DesktopCatalog, applications: bool) -> Vec<Row> {
    let by_pid: HashMap<_, _> = processes
        .iter()
        .map(|process| (process.stat.id.pid, process))
        .collect();
    let mut rows = Vec::with_capacity(processes.len());
    let mut groups: HashMap<Key, usize> = HashMap::new();
    for process in processes {
        let app = attributed(process, &by_pid, desktop);
        let runtime = process
            .runtime
            .or_else(|| app.as_ref().and_then(|app| app.runtime));
        let flatpak = process.flatpak_id.is_some() || app.as_ref().is_some_and(|app| app.flatpak);
        let status = state_label(process.stat.state);
        let parent = if applications {
            let Some(app) = &app else { continue };
            let key = Key::App(format!("{:?}:{}", process.uid, app.key));
            let index = *groups.entry(key.clone()).or_insert_with(|| {
                rows.push(Row {
                    key: key.clone(),
                    parent: None,
                    process: None,
                    name: app.name.clone(),
                    icon: app.icon.clone(),
                    cpu: Some(0.0),
                    ram: Some(0),
                    status,
                    runtime,
                    flatpak,
                    count: 0,
                    search: format!("{} {}", app.name, app.key).to_lowercase(),
                });
                rows.len() - 1
            });
            let group = &mut rows[index];
            group.cpu = group.cpu.zip(process.cpu).map(|(a, b)| a + b);
            group.ram = group
                .ram
                .zip(process.ram)
                .and_then(|(a, b)| a.checked_add(b));
            group.count += 1;
            if group.status != status {
                group.status = "Mixed";
            }
            if group.runtime != runtime {
                group.runtime = None;
            }
            group.flatpak |= flatpak;
            Some(key)
        } else {
            parent_of(process, &by_pid).map(|parent| Key::Process(parent.stat.id))
        };
        let search = format!(
            "{} {} {} {} {}",
            process.stat.name,
            process.stat.id.pid,
            status,
            runtime_label(runtime, flatpak),
            process
                .exe
                .as_deref()
                .map_or_else(String::new, |path| path.to_string_lossy().into_owned()),
        )
        .to_lowercase();
        rows.push(Row {
            key: Key::Process(process.stat.id),
            parent,
            process: Some(Rc::clone(process)),
            name: process.stat.name.clone(),
            icon: app
                .map(|app| app.icon)
                .or_else(|| runtime.map(runtime_icon))
                .unwrap_or_else(application_icon),
            cpu: process.cpu,
            ram: process.ram,
            status,
            runtime,
            flatpak,
            count: 0,
            search,
        });
    }
    rows
}

fn runtime_label(runtime: Option<Runtime>, flatpak: bool) -> &'static str {
    match (runtime, flatpak) {
        (Some(Runtime::Wine), true) => "Wine · Flatpak",
        (Some(Runtime::Android), true) => "Android · Flatpak",
        (None, true) => "Flatpak",
        (Some(kind), _) => kind.label(),
        (None, false) => "—",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::Stat;

    fn process(pid: i32, parent: i32, name: &str, exe: &str) -> Rc<Process> {
        Rc::new(Process {
            stat: Stat {
                id: Identity {
                    pid,
                    start: pid as u64,
                },
                name: name.into(),
                parent,
                state: 'S',
                nice: 0,
                ticks: 10,
                rss_pages: 2,
            },
            uid: Some(1000),
            cpu: Some(10.0),
            ram: Some(8192),
            exe: Some(PathBuf::from(exe)),
            scope: None,
            runtime: None,
            flatpak_id: None,
        })
    }

    #[test]
    fn groups_desktop_helpers_and_preserves_the_process_tree() {
        let mut desktop = DesktopCatalog::default();
        let id = "org.alpha.Test";
        desktop.ids.insert(
            id.into(),
            App {
                key: id.into(),
                name: "Test Application".into(),
                icon: application_icon(),
                runtime: None,
                flatpak: false,
            },
        );
        desktop
            .executables
            .insert("/usr/bin/alpha-test-app".into(), Some(id.into()));
        let processes = [
            process(20, 1, "test", "/usr/bin/alpha-test-app"),
            process(21, 20, "test-helper", "/usr/bin/alpha-test-worker"),
            process(22, 1, "unrelated", "/usr/bin/alpha-test-worker"),
        ];
        let groups = rows(&processes, &desktop, true);
        assert_eq!(groups.len(), 3);
        let group = &groups[0];
        assert_eq!(
            (group.name.as_str(), group.count, group.cpu, group.ram),
            ("Test Application", 2, Some(20.0), Some(16384))
        );
        assert_eq!(groups[2].parent.as_ref(), Some(&group.key));
        let tree = rows(&processes, &desktop, false);
        assert_eq!(tree[1].parent.as_ref(), Some(&tree[0].key));
        assert!(tree[1].matches("21 helper sleeping"));
        assert!(tree[2].parent.is_none());
        assert!(desktop
            .from_scope("app-gnome-org.alpha.Test-123.scope")
            .is_some());
        assert_eq!(runtime_label(Some(Runtime::Wine), true), "Wine · Flatpak");
    }
}
