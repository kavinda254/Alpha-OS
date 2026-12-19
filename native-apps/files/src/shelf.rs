use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::browser::tool;
use crate::file_actions;
use crate::operations::{Item, Report, Transfer};

const CAPACITY: usize = 256;

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "AlphaFilesShelfDrop")]
pub struct Payload {
    pub entries: Vec<(u64, Item)>,
    pub kind: Transfer,
}

struct Entry {
    id: u64,
    file: gio::File,
    item: Option<Item>,
    row: gtk::ListBoxRow,
    drag: gtk::DragSource,
    check: gio::Cancellable,
}

pub struct Shelf {
    window: adw::Window,
    list: gtk::ListBox,
    hint: gtk::Label,
    message: gtk::Label,
    movement: gtk::ToggleButton,
    entries: RefCell<Vec<Entry>>,
    next_id: Cell<u64>,
}

impl Shelf {
    pub fn new(parent: &adw::ApplicationWindow) -> Rc<Self> {
        let window = adw::Window::builder()
            .title("ALPHA Drop")
            .transient_for(parent)
            .destroy_with_parent(true)
            .hide_on_close(true)
            .default_width(390)
            .default_height(345)
            .build();
        window.set_widget_name("files-drop");
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.append(&adw::HeaderBar::new());
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        content.add_css_class("files-quick-panel");
        let choices = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        choices.add_css_class("linked");
        let copy = gtk::ToggleButton::with_label("Copy");
        copy.set_active(true);
        let movement = gtk::ToggleButton::with_label("Move");
        movement.set_widget_name("files-drop-move");
        movement.set_group(Some(&copy));
        choices.append(&copy);
        choices.append(&movement);
        content.append(&choices);

        let hint = gtk::Label::builder().xalign(0.0).wrap(true).build();
        hint.set_widget_name("files-drop-hint");
        content.append(&hint);
        let message = gtk::Label::builder().xalign(0.0).wrap(true).build();
        message.add_css_class("dim-label");
        message.set_visible(false);
        content.append(&message);
        let list = gtk::ListBox::new();
        list.set_widget_name("files-drop-list");
        list.set_selection_mode(gtk::SelectionMode::Multiple);
        list.add_css_class("boxed-list");
        let empty = gtk::Label::new(Some("Drop files here to collect them"));
        empty.add_css_class("dim-label");
        empty.set_margin_top(24);
        empty.set_margin_bottom(24);
        list.set_placeholder(Some(&empty));
        content.append(
            &gtk::ScrolledWindow::builder()
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&list)
                .build(),
        );
        container.append(&content);
        window.set_content(Some(&container));

        let shelf = Rc::new(Self {
            window,
            list,
            hint,
            message,
            movement,
            entries: RefCell::new(Vec::new()),
            next_id: Cell::new(0),
        });
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let weak = Rc::downgrade(&shelf);
        target.connect_drop(move |_, value, _, _| {
            let Some(shelf) = weak.upgrade() else {
                return false;
            };
            value
                .get::<gdk::FileList>()
                .is_ok_and(|files| shelf.add(files.files()))
        });
        content.add_controller(target);
        let weak = Rc::downgrade(&shelf);
        shelf.movement.connect_toggled(move |_| {
            if let Some(shelf) = weak.upgrade() {
                shelf.update_mode();
            }
        });
        shelf.update_mode();
        shelf
    }

    pub fn show(&self) {
        self.window.present();
    }

    pub fn add(self: &Rc<Self>, files: Vec<gio::File>) -> bool {
        let mut accepted = false;
        let mut ignored = false;
        for file in files {
            if file.path().is_none() {
                ignored = true;
                continue;
            }
            let entries = self.entries.borrow();
            if entries.iter().any(|entry| entry.file.equal(&file)) {
                accepted = true;
                continue;
            }
            if entries.len() == CAPACITY {
                self.message
                    .set_label("The shelf holds up to 256 items. Remove an item to add more.");
                self.message.set_visible(true);
                return accepted;
            }
            drop(entries);
            self.add_entry(file);
            accepted = true;
        }
        self.message
            .set_label("Choose files on a local or mounted drive.");
        self.message.set_visible(ignored);
        accepted
    }

    fn add_entry(self: &Rc<Self>, file: gio::File) {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.add_css_class("files-shelf-row");
        line.append(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
        let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
        labels.set_hexpand(true);
        let name = gtk::Label::builder()
            .label(crate::locations::folder_label(&file))
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        labels.append(&name);
        let origin = gtk::Label::builder()
            .label("Checking source…")
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        origin.add_css_class("dim-label");
        origin.set_widget_name("files-drop-source");
        labels.append(&origin);
        line.append(&labels);
        let remove = tool(
            "window-close-symbolic",
            "Remove from shelf",
            "files-drop-remove",
        );
        line.append(&remove);
        let row = gtk::ListBoxRow::builder()
            .child(&line)
            .activatable(false)
            .build();
        row.set_widget_name("files-drop-entry");
        row.set_tooltip_text(Some(&file.parse_name()));

        let drag = gtk::DragSource::new();
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        drag.set_actions(self.action());
        let weak = Rc::downgrade(self);
        let row_ref = row.downgrade();
        drag.connect_prepare(move |_, _, _| {
            let (shelf, row) = (weak.upgrade()?, row_ref.upgrade()?);
            if !row.is_selected() {
                shelf.list.unselect_all();
                shelf.list.select_row(Some(&row));
            }
            shelf.provider()
        });
        row.add_controller(drag.clone());
        let weak = Rc::downgrade(self);
        remove.connect_clicked(move |_| {
            if let Some(shelf) = weak.upgrade() {
                shelf.remove(id);
            }
        });
        self.list.append(&row);
        let check = gio::Cancellable::new();
        self.entries.borrow_mut().push(Entry {
            id,
            file: file.clone(),
            item: None,
            row,
            drag,
            check: check.clone(),
        });
        let weak = Rc::downgrade(self);
        let source = file.clone();
        file.query_info_async(
            "id::file,standard::type",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            glib::Priority::DEFAULT,
            Some(&check),
            move |result| {
                let Some(shelf) = weak.upgrade() else { return };
                let mut entries = shelf.entries.borrow_mut();
                let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) else {
                    return;
                };
                entry.item = result.ok().and_then(|info| {
                    let identity = info.attribute_string("id::file")?.to_string();
                    let directory = info.has_attribute("standard::type")
                        && info.file_type() == gio::FileType::Directory;
                    Some(Item {
                        file: source.clone(),
                        identity: Some(identity),
                        directory,
                    })
                });
                if entry.item.is_some() {
                    let parent = source
                        .parent()
                        .map_or_else(|| source.parse_name(), |folder| folder.parse_name());
                    origin.set_label(&parent);
                } else {
                    origin.set_label("Source unavailable");
                }
            },
        );
    }

    fn provider(&self) -> Option<gdk::ContentProvider> {
        let entries: Option<Vec<_>> = self
            .entries
            .borrow()
            .iter()
            .filter(|entry| entry.row.is_selected())
            .map(|entry| entry.item.clone().map(|item| (entry.id, item)))
            .collect();
        let Some(entries) = entries.filter(|entries| !entries.is_empty()) else {
            self.message
                .set_label("Wait for the source to be checked or remove unavailable items.");
            self.message.set_visible(true);
            return None;
        };
        let kind = if self.movement.is_active() {
            Transfer::Move
        } else {
            Transfer::Copy
        };
        let files: Vec<_> = entries.iter().map(|(_, item)| item.file.clone()).collect();
        let payload = Payload { entries, kind };
        let internal = gdk::ContentProvider::for_value(&payload.to_value());
        Some(if kind == Transfer::Move {
            internal
        } else {
            gdk::ContentProvider::new_union(&[internal, file_actions::provider(&files, false)])
        })
    }

    fn remove(&self, id: u64) {
        let mut entries = self.entries.borrow_mut();
        if let Some(position) = entries.iter().position(|entry| entry.id == id) {
            let entry = entries.remove(position);
            entry.check.cancel();
            self.list.remove(&entry.row);
            self.message.set_visible(false);
        }
    }

    pub fn finish_move(&self, sources: &[(u64, gio::File)], report: &Report) {
        for (id, source) in sources {
            if report.transferred.iter().any(|file| file.equal(source)) {
                self.remove(*id);
            }
        }
    }

    fn action(&self) -> gdk::DragAction {
        if self.movement.is_active() {
            gdk::DragAction::MOVE
        } else {
            gdk::DragAction::COPY
        }
    }

    fn update_mode(&self) {
        self.hint.set_label(if self.movement.is_active() {
            "Move mode · Drag into a folder in ALPHA Files"
        } else {
            "Copy mode · Drag into a destination folder"
        });
        for entry in self.entries.borrow().iter() {
            entry.drag.set_actions(self.action());
        }
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        for entry in self.entries.get_mut() {
            entry.check.cancel();
        }
    }
}
