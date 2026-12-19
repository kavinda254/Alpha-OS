use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::{
    browser::tool,
    file_actions,
    locations::{folder_label, Location},
    Files,
};

enum Target {
    Place(Location),
    Volume(gio::Volume),
}

pub struct Sidebar {
    pub list: glib::WeakRef<gtk::ListBox>,
    monitor: gio::VolumeMonitor,
    handlers: RefCell<Vec<glib::SignalHandlerId>>,
    targets: RefCell<HashMap<gtk::ListBoxRow, Target>>,
}

impl Sidebar {
    pub fn new(list: &gtk::ListBox) -> Self {
        Self {
            list: list.downgrade(),
            monitor: gio::VolumeMonitor::get(),
            handlers: RefCell::new(Vec::new()),
            targets: RefCell::new(HashMap::new()),
        }
    }

    pub fn bind(files: &Rc<Files>, list: &gtk::ListBox) {
        let weak = Rc::downgrade(files);
        list.connect_row_activated(move |_, row| {
            if let Some(files) = weak.upgrade() {
                activate(&files, row);
            }
        });
        let monitor = &files.sidebar.monitor;
        let changed = || {
            let weak = Rc::downgrade(files);
            move || {
                if let Some(files) = weak.upgrade() {
                    rebuild(&files);
                }
            }
        };
        let mut handlers = files.sidebar.handlers.borrow_mut();
        let cb = changed();
        handlers.push(monitor.connect_volume_added(move |_, _| cb()));
        let cb = changed();
        handlers.push(monitor.connect_volume_changed(move |_, _| cb()));
        let cb = changed();
        handlers.push(monitor.connect_volume_removed(move |_, _| cb()));
        let cb = changed();
        handlers.push(monitor.connect_mount_added(move |_, _| cb()));
        let cb = changed();
        handlers.push(monitor.connect_mount_changed(move |_, _| cb()));
        let weak = Rc::downgrade(files);
        handlers.push(monitor.connect_mount_removed(move |_, mount| {
            if let Some(files) = weak.upgrade() {
                let root = mount.root();
                for browser in files.browsers(true) {
                    browser.mount_removed(&root);
                }
                rebuild(&files);
            }
        }));
        drop(handlers);
        rebuild(files);
    }

    pub fn select(&self, location: &Location) {
        let Some(list) = self.list.upgrade() else {
            return;
        };
        // Prefer the built-in row when a bookmark points at the same directory.
        let row = (0..).map_while(|index| list.row_at_index(index)).find(|row| {
            matches!(self.targets.borrow().get(row), Some(Target::Place(place)) if place == location)
        });
        list.select_row(row.as_ref());
    }
}

impl Drop for Sidebar {
    fn drop(&mut self) {
        for id in self.handlers.get_mut().drain(..) {
            self.monitor.disconnect(id);
        }
    }
}

pub fn rebuild(files: &Rc<Files>) {
    let Some(list) = files.sidebar.list.upgrade() else {
        return;
    };
    let mut targets = HashMap::new();
    while let Some(row) = list.first_child() {
        list.remove(&row);
    }
    for title in files
        .preferences
        .order(files.places.iter().map(|place| place.label))
    {
        if !files.preferences.place_visibility(title) {
            continue;
        }
        let place = files
            .places
            .iter()
            .find(|place| place.label == title)
            .unwrap();
        let row = row(title, &gio::ThemedIcon::new(place.icon), None);
        row.set_widget_name(&title.to_lowercase());
        list.append(&row);
        targets.insert(row, Target::Place(place.location.clone()));
    }
    if files.preferences.bookmarks_visible() {
        for (_, file) in files.favorites.files() {
            let (label, _) = files.preferences.decoration(&file);
            let title = if label.is_empty() {
                folder_label(&file)
            } else {
                label
            };
            let row = row(&title, &gio::ThemedIcon::new("bookmark-new-symbolic"), None);
            row.set_widget_name("files-bookmark");
            row.set_tooltip_text(Some(&file.parse_name()));
            list.append(&row);
            targets.insert(row, Target::Place(Location::Folder(file)));
        }
    }
    if files.preferences.devices_visible() {
        let mut seen: Vec<gio::File> = Vec::new();
        for volume in files.sidebar.monitor.volumes() {
            if let Some(mount) = volume.get_mount() {
                add_mount(files, &list, &mut targets, &mut seen, mount);
            } else if volume.can_mount() {
                let row = row(&volume.name(), &volume.symbolic_icon(), None);
                row.set_widget_name("files-volume");
                list.append(&row);
                targets.insert(row, Target::Volume(volume));
            }
        }
        for mount in files.sidebar.monitor.mounts() {
            add_mount(files, &list, &mut targets, &mut seen, mount);
        }
    }
    files.sidebar.targets.replace(targets);
    if let Some(browser) = files.active() {
        files.sidebar.select(&browser.location());
    }
}

fn add_mount(
    files: &Rc<Files>,
    list: &gtk::ListBox,
    targets: &mut HashMap<gtk::ListBoxRow, Target>,
    seen: &mut Vec<gio::File>,
    mount: gio::Mount,
) {
    if mount.is_shadowed() {
        return;
    }
    let root = mount.root();
    if seen.iter().any(|file| file.equal(&root)) {
        return;
    }
    seen.push(root.clone());
    let eject = mount.can_eject();
    let button = (eject || mount.can_unmount()).then(|| {
        tool(
            "media-eject-symbolic",
            if eject { "Eject" } else { "Unmount" },
            "files-unmount",
        )
    });
    if let Some(button) = &button {
        let weak = Rc::downgrade(files);
        let to_unmount = mount.clone();
        button.connect_clicked(move |_| {
            let Some(files) = weak.upgrade() else { return };
            if files.file_ui.busy() {
                files
                    .file_ui
                    .message("Wait for file operations to finish before disconnecting storage.");
                return;
            }
            let Some(window) = files.file_ui.parent() else {
                return;
            };
            let operation = gtk::MountOperation::new(Some(&window));
            let weak = Rc::downgrade(&files);
            let complete = move |result| {
                if let (Some(files), Err(error)) = (weak.upgrade(), result) {
                    mount_error(&files, error);
                }
            };
            if eject {
                to_unmount.eject_with_operation(
                    gio::MountUnmountFlags::NONE,
                    Some(&operation),
                    gio::Cancellable::NONE,
                    complete,
                );
            } else {
                to_unmount.unmount_with_operation(
                    gio::MountUnmountFlags::NONE,
                    Some(&operation),
                    gio::Cancellable::NONE,
                    complete,
                );
            }
        });
    }
    let row = row(&mount.name(), &mount.symbolic_icon(), button.as_ref());
    row.set_widget_name("files-mount");
    row.set_tooltip_text(Some(&root.parse_name()));
    list.append(&row);
    targets.insert(row, Target::Place(Location::Folder(root)));
}

fn row(label: &str, icon: &impl IsA<gio::Icon>, suffix: Option<&gtk::Button>) -> gtk::ListBoxRow {
    let contents = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    contents.append(&gtk::Image::from_gicon(icon));
    let title = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    contents.append(&title);
    if let Some(suffix) = suffix {
        contents.append(suffix);
    }
    gtk::ListBoxRow::builder().child(&contents).build()
}

fn activate(files: &Rc<Files>, row: &gtk::ListBoxRow) {
    let Some(browser) = files.active() else {
        return;
    };
    let targets = files.sidebar.targets.borrow();
    match targets.get(row) {
        Some(Target::Place(location)) => browser.visit(location.clone()),
        Some(Target::Volume(volume)) => {
            let Some(window) = files.file_ui.parent() else {
                return;
            };
            let operation = gtk::MountOperation::new(Some(&window));
            let weak = Rc::downgrade(files);
            let browser = Rc::downgrade(&browser);
            let mounted = volume.clone();
            volume.mount(
                gio::MountMountFlags::NONE,
                Some(&operation),
                gio::Cancellable::NONE,
                move |result| {
                    if let Err(error) = result {
                        if !error.matches(gio::IOErrorEnum::AlreadyMounted) {
                            if let Some(files) = weak.upgrade() {
                                mount_error(&files, error);
                            }
                            return;
                        }
                    }
                    if let (Some(browser), Some(mount)) = (browser.upgrade(), mounted.get_mount()) {
                        browser.visit(Location::Folder(mount.root()));
                    }
                },
            );
        }
        None => {}
    }
}

pub fn connect_server(files: &Rc<Files>) {
    let Some(window) = files.file_ui.parent() else {
        return;
    };
    let Some(browser) = files.active() else {
        return;
    };
    let weak = Rc::downgrade(files);
    let browser = Rc::downgrade(&browser);
    file_actions::prompt(
        &window,
        "Connect to server",
        "Server URI",
        "",
        "Connect",
        move |address| {
            let Some(files) = weak.upgrade() else { return };
            let Ok(uri) = glib::Uri::parse(address.trim(), glib::UriFlags::HAS_PASSWORD) else {
                files
                    .file_ui
                    .message("Enter a server URI such as smb://server/share or sftp://server.");
                return;
            };
            if !crate::locations::network_scheme(&uri.scheme())
                || uri.host().is_none_or(|host| host.is_empty())
                || uri.password().is_some()
                || uri.query().is_some()
                || uri.fragment().is_some()
            {
                files
                    .file_ui
                    .message("Enter a supported server URI. The desktop will ask for credentials.");
                return;
            }
            if let Some(browser) = browser.upgrade() {
                browser.visit(Location::Folder(gio::File::for_uri(address.trim())));
            }
        },
    );
}

fn mount_error(files: &Files, error: glib::Error) {
    if !error.matches(gio::IOErrorEnum::FailedHandled)
        && !error.matches(gio::IOErrorEnum::Cancelled)
    {
        files.file_ui.message(&error.to_string());
    }
}

pub fn customize(files: &Rc<Files>) {
    let Some(window) = files.file_ui.parent() else {
        return;
    };
    let dialog = adw::MessageDialog::new(Some(&window), Some("Customize Sidebar"), None);
    dialog.set_widget_name("files-sidebar-settings");
    dialog.add_response("close", "Done");
    dialog.set_close_response("close");
    dialog.set_default_response(Some("close"));
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    for title in files
        .preferences
        .order(files.places.iter().map(|place| place.label))
        .into_iter()
        .chain(["Bookmarks", "Devices"])
    {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let enabled = gtk::CheckButton::with_label(title);
        enabled.set_hexpand(true);
        enabled.set_active(files.preferences.place_visibility(title));
        let weak = Rc::downgrade(files);
        enabled.connect_toggled(move |button| {
            let Some(files) = weak.upgrade() else { return };
            if let Err(error) = files
                .preferences
                .set_place_visibility(title, button.is_active())
            {
                files
                    .file_ui
                    .message(&format!("Could not save the sidebar. {error}"));
            }
            rebuild(&files);
        });
        line.append(&enabled);
        let row = gtk::ListBoxRow::builder()
            .child(&line)
            .activatable(false)
            .build();
        row.set_widget_name(title);
        if title != "Bookmarks" && title != "Devices" {
            for (delta, icon, text) in [
                (-1, "go-up-symbolic", "Move up"),
                (1, "go-down-symbolic", "Move down"),
            ] {
                let button = tool(icon, text, "files-move-sidebar");
                let weak = Rc::downgrade(files);
                let row = row.downgrade();
                let list = list.downgrade();
                button.connect_clicked(move |_| {
                    if let (Some(files), Some(row), Some(list)) =
                        (weak.upgrade(), row.upgrade(), list.upgrade())
                    {
                        let position = row.index() + delta;
                        if (0..files.places.len() as i32).contains(&position) {
                            list.remove(&row);
                            list.insert(&row, position);
                            let names: Vec<_> = (0..files.places.len() as i32)
                                .filter_map(|i| list.row_at_index(i))
                                .map(|row| row.widget_name())
                                .collect();
                            let names: Vec<_> = names.iter().map(|name| name.as_str()).collect();
                            if let Err(error) = files.preferences.set_order(&names) {
                                files
                                    .file_ui
                                    .message(&format!("Could not save the sidebar. {error}"));
                            }
                            rebuild(&files);
                        }
                    }
                });
                line.append(&button);
            }
        }
        list.append(&row);
    }
    dialog.set_extra_child(Some(
        &gtk::ScrolledWindow::builder()
            .min_content_width(260)
            .min_content_height(320)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .build(),
    ));
    dialog.present();
}
