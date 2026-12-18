use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use alpha_design::{self as ui, AppWindow};
use gtk::{gio, glib};

use crate::process_control::{basic_control_allowed, user_id};
use crate::process_dialogs as dialogs;
use crate::process_rows::{self, DesktopCatalog, Key, Row};
use crate::processes::{Process, Runtime};

type Snapshot = Rc<Result<Vec<Rc<Process>>, String>>;
type Update = Rc<dyn Fn()>;

pub struct ProcessViews {
    applications: Rc<Table>,
    processes: Rc<Table>,
}

impl ProcessViews {
    pub fn new(shell: &AppWindow) -> Self {
        let catalog = Rc::new(OnceCell::new());
        let applications = Table::new(&shell.window, true, Rc::clone(&catalog));
        let processes = Table::new(&shell.window, false, catalog);
        shell.add_page(
            "applications",
            "Applications",
            "view-app-grid-symbolic",
            &applications.root,
        );
        shell.add_page(
            "processes",
            "Processes",
            "view-list-tree-symbolic",
            &processes.root,
        );
        Self {
            applications,
            processes,
        }
    }

    pub fn active(&self) -> bool {
        self.applications.root.is_mapped() || self.processes.root.is_mapped()
    }

    pub fn on_refresh(&self, refresh: Update) {
        for table in [&self.applications, &self.processes] {
            let mapped = Rc::clone(&refresh);
            table.root.connect_map(move |_| mapped());
            table.refresh.replace(Some(Rc::clone(&refresh)));
        }
    }

    pub fn update(&self, result: std::io::Result<Vec<Process>>) {
        let result = result
            .map(|processes| processes.into_iter().map(Rc::new).collect())
            .map_err(|error| format!("Could not read the process table. {error}"));
        let snapshot = Rc::new(result);
        for table in [&self.applications, &self.processes] {
            table.snapshot.replace(Some(Rc::clone(&snapshot)));
            if table.root.is_mapped() {
                table.render();
            }
        }
    }
}

struct Item {
    row: Row,
    depth: Cell<usize>,
    expanded: Cell<Option<bool>>,
}

struct Table {
    root: gtk::Box,
    window: glib::WeakRef<adw::ApplicationWindow>,
    applications: bool,
    catalog: Rc<OnceCell<DesktopCatalog>>,
    snapshot: RefCell<Option<Snapshot>>,
    toggled: RefCell<HashSet<Key>>,
    refresh: RefCell<Option<Update>>,
    model: gio::ListStore,
    selection: gtk::SingleSelection,
    view: gtk::ColumnView,
    search: gtk::SearchEntry,
    filter: gtk::DropDown,
    tree: gtk::CheckButton,
    results: gtk::Stack,
    empty: gtk::Label,
}

#[derive(Clone, Copy)]
enum Column {
    Name,
    Pid,
    Cpu,
    Memory,
    Status,
    Runtime,
}

impl Column {
    const ALL: [Self; 6] = [
        Self::Name,
        Self::Pid,
        Self::Cpu,
        Self::Memory,
        Self::Status,
        Self::Runtime,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Pid => "PID",
            Self::Cpu => "CPU",
            Self::Memory => "RAM",
            Self::Status => "Status",
            Self::Runtime => "Runtime",
        }
    }

    fn compare(self, a: &Row, b: &Row) -> gtk::Ordering {
        let cmp = match self {
            Self::Name => a.name.cmp(&b.name),
            Self::Pid => pid(a).cmp(&pid(b)),
            Self::Cpu => a
                .cpu
                .partial_cmp(&b.cpu)
                .unwrap_or(std::cmp::Ordering::Equal),
            Self::Memory => a.ram.cmp(&b.ram),
            Self::Status => a.status.cmp(b.status),
            Self::Runtime => a.runtime_label().cmp(b.runtime_label()),
        };
        cmp.into()
    }

    fn value(self, row: &Row) -> String {
        match self {
            Self::Name if row.count > 0 => format!("{} ({})", row.name, row.count),
            Self::Name => row.name.clone(),
            Self::Pid => pid(row).map_or_else(|| "—".into(), |pid| pid.to_string()),
            Self::Cpu => dialogs::cpu(row.cpu),
            Self::Memory => dialogs::memory(row.ram),
            Self::Status => row.status.into(),
            Self::Runtime => row.runtime_label().into(),
        }
    }

    fn numeric(self) -> bool {
        matches!(self, Self::Pid | Self::Cpu | Self::Memory)
    }
}

fn pid(row: &Row) -> Option<i32> {
    row.process.as_ref().map(|process| process.stat.id.pid)
}

const FILTERS: &[&str] = &[
    "All processes",
    "My processes",
    "Running",
    "Sleeping",
    "Stopped",
    "Zombie",
    "Wine",
    "Flatpak",
    "Android",
];

fn filter_matches(index: u32, row: &Row) -> bool {
    match index {
        1 => row
            .process
            .as_ref()
            .is_some_and(|process| process.uid == Some(user_id())),
        2 => row.status == "Running",
        3 => matches!(row.status, "Sleeping" | "Uninterruptible sleep"),
        4 => row.status == "Stopped",
        5 => row.status == "Zombie",
        6 => row.runtime == Some(Runtime::Wine),
        7 => row.flatpak,
        8 => row.runtime == Some(Runtime::Android),
        _ => true,
    }
}

impl Table {
    fn new(
        window: &adw::ApplicationWindow,
        applications: bool,
        catalog: Rc<OnceCell<DesktopCatalog>>,
    ) -> Rc<Self> {
        let name = if applications {
            "applications"
        } else {
            "processes"
        };
        let title = if applications {
            "Applications"
        } else {
            "Processes"
        };
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_start(16)
            .margin_end(16)
            .margin_top(16)
            .margin_bottom(16)
            .build();
        let heading = gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["title-1"])
            .build();
        root.append(&heading);
        let search = ui::search_field(if applications {
            "Search applications or processes"
        } else {
            "Search name, PID or executable"
        });
        search.set_widget_name(&format!("monitor-{name}-search"));
        root.append(&search);

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let filter = gtk::DropDown::from_strings(FILTERS);
        filter.set_widget_name(&format!("monitor-{name}-filter"));
        filter.update_property(&[gtk::accessible::Property::Label("Filter processes")]);
        controls.append(&filter);
        let tree = gtk::CheckButton::with_label("Process tree");
        tree.set_active(true);
        tree.set_widget_name("monitor-process-tree");
        if !applications {
            controls.append(&tree);
        }
        root.append(&controls);

        let model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(model.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let view = gtk::ColumnView::new(Some(selection.clone()));
        view.set_widget_name(&format!("monitor-{name}-table"));
        view.set_show_column_separators(true);
        let scrolled = gtk::ScrolledWindow::builder().child(&view).build();
        let empty = gtk::Label::builder()
            .label("Reading processes…")
            .wrap(true)
            .build();
        let results = gtk::Stack::builder().vexpand(true).hexpand(true).build();
        results.add_named(&empty, Some("empty"));
        results.add_named(&scrolled, Some("rows"));
        root.append(&results);

        let table = Rc::new(Self {
            root,
            window: window.downgrade(),
            applications,
            catalog,
            snapshot: RefCell::new(None),
            toggled: RefCell::new(HashSet::new()),
            refresh: RefCell::new(None),
            model,
            selection,
            view,
            search,
            filter,
            tree,
            results,
            empty,
        });
        table.setup_columns();
        table.setup_actions(&controls);
        table.connect_rendering();
        table
    }

    fn connect_rendering(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |_| {
            if let Some(table) = weak.upgrade() {
                table.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.filter.connect_selected_notify(move |_| {
            if let Some(table) = weak.upgrade() {
                table.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.tree.connect_toggled(move |_| {
            if let Some(table) = weak.upgrade() {
                table.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.view
            .sorter()
            .expect("column sorter")
            .connect_changed(move |_, _| {
                if let Some(table) = weak.upgrade() {
                    table.render();
                }
            });
        let weak = Rc::downgrade(self);
        self.root.connect_map(move |_| {
            if let Some(table) = weak.upgrade() {
                table.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.view.connect_activate(move |_, position| {
            let Some(table) = weak.upgrade() else { return };
            let Some(object) = table
                .model
                .item(position)
                .and_downcast::<glib::BoxedAnyObject>()
            else {
                return;
            };
            let item = object.borrow::<Item>();
            if let Some(window) = table.window.upgrade() {
                if item.row.process.is_some() {
                    dialogs::properties(&window, &item.row);
                } else if item.expanded.get().is_some() {
                    table.toggle(&item.row.key);
                }
            }
        });
    }

    fn setup_columns(self: &Rc<Self>) {
        for field in Column::ALL {
            let factory = if matches!(field, Column::Name) {
                self.name_factory()
            } else {
                text_factory(field)
            };
            let column = gtk::ColumnViewColumn::new(Some(field.title()), Some(factory));
            column.set_resizable(true);
            if matches!(field, Column::Name) {
                column.set_expand(true);
                column.set_fixed_width(240);
            }
            let sorter = gtk::CustomSorter::new(move |a, b| {
                let a = a
                    .downcast_ref::<glib::BoxedAnyObject>()
                    .expect("row type")
                    .borrow::<Item>();
                let b = b
                    .downcast_ref::<glib::BoxedAnyObject>()
                    .expect("row type")
                    .borrow::<Item>();
                field.compare(&a.row, &b.row)
            });
            column.set_sorter(Some(&sorter));
            self.view.append_column(&column);
            if (self.applications && matches!(field, Column::Name))
                || (!self.applications && matches!(field, Column::Cpu))
            {
                let direction = if self.applications {
                    gtk::SortType::Ascending
                } else {
                    gtk::SortType::Descending
                };
                self.view.sort_by_column(Some(&column), direction);
            }
        }
    }

    fn name_factory(self: &Rc<Self>) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        factory.connect_setup(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
            let cell = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let expander = gtk::Button::from_icon_name("pan-end-symbolic");
            expander.add_css_class("flat");
            let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            slot.set_size_request(32, -1);
            slot.append(&expander);
            cell.append(&slot);
            let icon = gtk::Image::new();
            icon.set_pixel_size(20);
            cell.append(&icon);
            let label = cell_label(false);
            cell.append(&label);
            let item_ref = item.downgrade();
            let table = weak.clone();
            expander.connect_clicked(move |_| {
                if let (Some(table), Some(item)) = (table.upgrade(), item_ref.upgrade()) {
                    let Some(object) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                        return;
                    };
                    table.toggle(&object.borrow::<Item>().row.key);
                }
            });
            item.set_child(Some(&cell));
        });
        factory.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
            let object = item
                .item()
                .and_downcast::<glib::BoxedAnyObject>()
                .expect("row type");
            let data = object.borrow::<Item>();
            let cell = item.child().and_downcast::<gtk::Box>().expect("name cell");
            let slot = cell.first_child().expect("expander slot");
            let expander = slot
                .first_child()
                .and_downcast::<gtk::Button>()
                .expect("expander");
            let icon = slot
                .next_sibling()
                .and_downcast::<gtk::Image>()
                .expect("row icon");
            let label = cell
                .last_child()
                .and_downcast::<gtk::Label>()
                .expect("name label");
            cell.set_margin_start(data.depth.get().min(12) as i32 * 12);
            expander.set_visible(data.expanded.get().is_some());
            let open = data.expanded.get().unwrap_or(false);
            expander.set_icon_name(if open {
                "pan-down-symbolic"
            } else {
                "pan-end-symbolic"
            });
            expander.set_tooltip_text(Some(if open {
                "Collapse children"
            } else {
                "Expand children"
            }));
            icon.set_from_gicon(&data.row.icon);
            label.set_label(&Column::Name.value(&data.row));
            label.set_tooltip_text(Some(&data.row.name));
        });
        factory
    }

    fn setup_actions(self: &Rc<Self>, controls: &gtk::Box) {
        let group = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        for (name, title) in [
            ("properties", "Properties"),
            ("location", "Open Executable Location"),
            ("priority", "Change Priority"),
            ("end", "End Task"),
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(false);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(table) = weak.upgrade() {
                    table.action(name);
                }
            });
            let weak = Rc::downgrade(self);
            let update = action.clone();
            self.selection.connect_selected_item_notify(move |_| {
                let enabled = weak
                    .upgrade()
                    .and_then(|table| table.selected())
                    .is_some_and(|object| {
                        let item = object.borrow::<Item>();
                        item.row.process.as_ref().is_some_and(|process| match name {
                            "priority" | "end" => basic_control_allowed(&process.stat, process.uid),
                            "location" => process.exe.is_some(),
                            _ => true,
                        })
                    });
                update.set_enabled(enabled);
            });
            group.add_action(&action);
            menu.append(Some(title), Some(&format!("task.{name}")));
        }
        self.root.insert_action_group("task", Some(&group));
        let actions = gtk::MenuButton::builder()
            .label("Actions")
            .menu_model(&menu)
            .halign(gtk::Align::End)
            .hexpand(true)
            .build();
        controls.append(&actions);
    }

    fn action(&self, name: &str) {
        let (Some(window), Some(object)) = (self.window.upgrade(), self.selected()) else {
            return;
        };
        let item = object.borrow::<Item>();
        let Some(process) = &item.row.process else {
            return;
        };
        let refresh = self
            .refresh
            .borrow()
            .clone()
            .unwrap_or_else(|| Rc::new(|| {}));
        match name {
            "properties" => dialogs::properties(&window, &item.row),
            "location" => dialogs::open_location(&window, process),
            "priority" => dialogs::priority(&window, process, refresh),
            "end" => dialogs::end_task(&window, process, refresh),
            _ => {}
        }
    }

    fn selected(&self) -> Option<glib::BoxedAnyObject> {
        self.selection
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()
    }

    fn toggle(&self, key: &Key) {
        if !self.toggled.borrow_mut().remove(key) {
            self.toggled.borrow_mut().insert(key.clone());
        }
        self.render();
    }

    fn render(&self) {
        let snapshot = self.snapshot.borrow();
        let Some(snapshot) = snapshot.as_ref() else {
            return;
        };
        let selected = self
            .selected()
            .map(|obj| obj.borrow::<Item>().row.key.clone());
        let data = match snapshot.as_ref() {
            Ok(data) => data,
            Err(message) => {
                self.model.remove_all();
                self.empty.set_label(message);
                self.results.set_visible_child_name("empty");
                return;
            }
        };
        let catalog = self.catalog.get_or_init(DesktopCatalog::load);
        let items: Vec<_> = process_rows::rows(data, catalog, self.applications)
            .into_iter()
            .map(|row| {
                glib::BoxedAnyObject::new(Item {
                    row,
                    depth: Cell::new(0),
                    expanded: Cell::new(None),
                })
            })
            .collect();
        let query = self.search.text().trim().to_lowercase();
        let filter = self.filter.selected();
        let tree = self.applications || self.tree.is_active();
        let sorter = self.view.sorter().expect("column sorter");
        let indices: HashMap<_, _> = items
            .iter()
            .enumerate()
            .map(|(i, obj)| (obj.borrow::<Item>().row.key.clone(), i))
            .collect();
        self.toggled
            .borrow_mut()
            .retain(|key| indices.contains_key(key));
        let toggled = self.toggled.borrow();
        let parents: Vec<_> = items
            .iter()
            .map(|obj| {
                let item = obj.borrow::<Item>();
                item.row
                    .parent
                    .as_ref()
                    .filter(|_| tree)
                    .and_then(|key| indices.get(key).copied())
            })
            .collect();
        let mut shown = vec![false; items.len()];
        for (index, obj) in items.iter().enumerate() {
            let item = obj.borrow::<Item>();
            if item.row.process.is_none() || !filter_matches(filter, &item.row) {
                continue;
            }
            let app_match = self.applications
                && parents[index].is_some_and(|p| items[p].borrow::<Item>().row.matches(&query));
            if app_match || item.row.matches(&query) {
                let mut next = Some(index);
                while let Some(i) = next {
                    if shown[i] {
                        break;
                    }
                    shown[i] = true;
                    next = parents[i];
                }
            }
        }
        let root = items.len();
        let mut children = vec![Vec::new(); root + 1];
        for (index, parent) in parents.into_iter().enumerate() {
            if shown[index] {
                children[parent.unwrap_or(root)].push(index);
            }
        }
        let compare = |a: &usize, b: &usize| match sorter.compare(&items[*a], &items[*b]) {
            gtk::Ordering::Smaller => std::cmp::Ordering::Less,
            gtk::Ordering::Larger => std::cmp::Ordering::Greater,
            _ => items[*a]
                .borrow::<Item>()
                .row
                .key
                .cmp(&items[*b].borrow::<Item>().row.key),
        };
        let mut visible = Vec::new();
        let mut stack = vec![(root, 0)];
        let mut selected_position = gtk::INVALID_LIST_POSITION;
        let searching = !query.is_empty() || filter != 0;
        while let Some((index, depth)) = stack.pop() {
            let branch = &mut children[index];
            let mut expanded = true;
            if index != root {
                let obj = &items[index];
                let item = obj.borrow::<Item>();
                item.depth.set(depth);
                if !branch.is_empty() {
                    expanded = searching || (toggled.contains(&item.row.key) == self.applications);
                    item.expanded.set((!searching).then_some(expanded));
                }
                if selected.as_ref() == Some(&item.row.key) {
                    selected_position = visible.len() as u32;
                }
                visible.push(obj.clone());
            }
            if expanded {
                branch.sort_unstable_by(&compare);
                let child_depth = depth + usize::from(index != root);
                stack.extend(branch.iter().rev().map(|child| (*child, child_depth)));
            }
        }
        drop(toggled);
        self.model.splice(0, self.model.n_items(), &visible);
        self.selection.set_selected(selected_position);
        if visible.is_empty() {
            self.empty.set_label(if searching {
                "No matching processes"
            } else if self.applications {
                "No identifiable applications are running"
            } else {
                "No processes are visible"
            });
            self.results.set_visible_child_name("empty");
        } else {
            self.results.set_visible_child_name("rows");
        }
    }
}

fn cell_label(numeric: bool) -> gtk::Label {
    gtk::Label::builder()
        .xalign(if numeric { 1.0 } else { 0.0 })
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

fn text_factory(field: Column) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let label = cell_label(field.numeric());
        label.set_margin_start(6);
        label.set_margin_end(6);
        item.set_child(Some(&label));
    });
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let object = item
            .item()
            .and_downcast::<glib::BoxedAnyObject>()
            .expect("row type");
        let label = item
            .child()
            .and_downcast::<gtk::Label>()
            .expect("value label");
        label.set_label(&field.value(&object.borrow::<Item>().row));
    });
    factory
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::read_stat;
    use crate::tests::{find, until};
    use std::fs;
    use std::os::unix::process::ExitStatusExt;
    use std::path::PathBuf;
    use std::process::{Child, Command};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(5);

    struct Fixture {
        directory: PathBuf,
        children: Vec<Child>,
    }

    impl Fixture {
        fn new() -> Self {
            let directory =
                glib::mkdtemp(std::env::temp_dir().join("alpha-monitor-test-XXXXXX")).unwrap();
            Self {
                directory,
                children: Vec::new(),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            for child in &mut self.children {
                if child.try_wait().ok().flatten().is_none() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    fn items(table: &Table) -> Vec<glib::BoxedAnyObject> {
        (0..table.model.n_items())
            .filter_map(|position| table.model.item(position).and_downcast())
            .collect()
    }

    fn dialog_with(heading: &str) -> adw::MessageDialog {
        let find_dialog = || {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<adw::MessageDialog>().ok())
                .find(|dialog| dialog.is_visible() && dialog.heading().as_deref() == Some(heading))
        };
        until(heading, WAIT, || find_dialog().is_some());
        find_dialog().unwrap()
    }

    impl ProcessViews {
        pub fn test_live_views(&self, root: &gtk::Widget, window: &adw::ApplicationWindow) {
            let mut fixture = Fixture::new();
            let executable = fixture.directory.join("alpha-mon-probe");
            fs::copy("/bin/sleep", &executable).unwrap();
            let desktop_file = fixture.directory.join("org.alpha.MonitorProbe.desktop");
            fs::write(&desktop_file, format!(
                "[Desktop Entry]\nType=Application\nName=Monitor Test Application\nExec={} 60\nIcon=utilities-system-monitor-symbolic\n",
                executable.display()
            )).unwrap();
            let app = gio::DesktopAppInfo::from_filename(&desktop_file).unwrap();
            assert!(self
                .applications
                .catalog
                .set(DesktopCatalog::from_apps([app.upcast()]))
                .is_ok());
            for _ in 0..2 {
                fixture
                    .children
                    .push(Command::new(&executable).arg("60").spawn().unwrap());
            }
            let pids = [
                fixture.children[0].id() as i32,
                fixture.children[1].id() as i32,
            ];

            let navigation: gtk::ToggleButton = find(root, "navigation-toggle");
            navigation.set_active(true);
            assert!(find::<gtk::ListBoxRow>(root, "applications").activate());
            until("one grouped application", WAIT, || {
                self.applications.model.n_items() == 1
            });
            let group = self
                .applications
                .model
                .item(0)
                .and_downcast::<glib::BoxedAnyObject>()
                .unwrap();
            let row = group.borrow::<Item>();
            assert_eq!(row.row.name, "Monitor Test Application");
            assert_eq!(row.row.count, 2);
            assert!(row.row.ram.unwrap() > 0);
            assert!(row.row.icon.is::<gio::ThemedIcon>());
            let icon = row.row.icon.downcast_ref::<gio::ThemedIcon>().unwrap();
            assert_eq!(icon.names()[0], "utilities-system-monitor-symbolic");
            self.applications
                .view
                .emit_by_name::<()>("activate", &[&0_u32]);
            until("application expansion", WAIT, || {
                self.applications.model.n_items() == 3
            });
            self.applications
                .search
                .set_text("monitor test application");
            until("application search retains group members", WAIT, || {
                self.applications.model.n_items() == 3
            });
            drop(row);

            navigation.set_active(true);
            assert!(find::<gtk::ListBoxRow>(root, "processes").activate());
            window.set_default_size(1000, 760);
            let table = &self.processes;
            table.search.set_text("alpha-mon-probe");
            until(
                "live processes with CPU and RAM after sampling",
                WAIT,
                || {
                    items(table)
                        .iter()
                        .filter(|object| {
                            let item = object.borrow::<Item>();
                            pid(&item.row).is_some_and(|pid| pids.contains(&pid))
                                && item.row.cpu.is_some()
                                && item.row.ram.is_some_and(|ram| ram > 0)
                                && item.depth.get() > 0
                                && item.row.status == "Sleeping"
                        })
                        .count()
                        == 2
                },
            );
            table.tree.set_active(false);
            let columns = table.view.columns();
            let pid_column = columns
                .item(1)
                .and_downcast::<gtk::ColumnViewColumn>()
                .unwrap();
            table
                .view
                .sort_by_column(Some(&pid_column), gtk::SortType::Descending);
            let flat_pids = || {
                items(table)
                    .iter()
                    .filter_map(|obj| pid(&obj.borrow::<Item>().row))
                    .collect::<Vec<_>>()
            };
            let mut expected = pids.to_vec();
            expected.sort_unstable_by(|a, b| b.cmp(a));
            until("flat search results sorted by PID", WAIT, || {
                flat_pids() == expected
            });
            table.filter.set_selected(6);
            until("Wine filter excludes native test processes", WAIT, || {
                table.model.n_items() == 0
            });
            table.filter.set_selected(0);
            let target = pids[0];
            table.search.set_text(&format!("alpha-mon-probe {target}"));
            until("PID search", WAIT, || flat_pids() == [target]);
            table.selection.set_selected(0);

            table.root.activate_action("task.properties", None).unwrap();
            dialog_with("Process properties").response("close");
            if let Some(marker) = std::env::var_os("ALPHA_MONITOR_TEST_FOLDER_OUT") {
                table.root.activate_action("task.location", None).unwrap();
                until("executable folder opened through GIO", WAIT, || {
                    fs::read_to_string(&marker).is_ok_and(|directory| {
                        gio::File::for_commandline_arg(directory.trim())
                            .path()
                            .as_deref()
                            == Some(fixture.directory.as_path())
                    })
                });
            }
            table.root.activate_action("task.priority", None).unwrap();
            let dialog = dialog_with("Change process priority");
            let spin = dialog
                .extra_child()
                .and_downcast::<gtk::SpinButton>()
                .unwrap();
            spin.set_value(19.0);
            dialog.response("apply");
            until("disposable process priority changed", WAIT, || {
                read_stat(target).is_ok_and(|stat| stat.nice == 19)
            });

            table.root.activate_action("task.end", None).unwrap();
            dialog_with("End task?").response("cancel");
            assert!(fixture.children[0].try_wait().unwrap().is_none());
            table.root.activate_action("task.end", None).unwrap();
            dialog_with("End task?").response("end");
            until("disposable process termination", WAIT, || {
                fixture.children[0].try_wait().unwrap().is_some()
            });
            assert_eq!(
                fixture.children[0].try_wait().unwrap().unwrap().signal(),
                Some(libc::SIGTERM)
            );
            assert!(fixture.children[1].try_wait().unwrap().is_none());
            until("exited process removed from the live table", WAIT, || {
                table.model.n_items() == 0
            });
        }
    }
}
