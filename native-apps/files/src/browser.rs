use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::locations::{folder_label, History, Location};
use crate::model::{Entry, Favorites, ATTRIBUTES};

pub struct Browser {
    pub root: gtk::Box,
    pub search: gtk::SearchEntry,
    pub selection: gtk::SingleSelection,
    favorites: Rc<Favorites>,
    history: RefCell<History>,
    job: RefCell<Option<gio::Cancellable>>,
    location_changed: Box<dyn Fn(&Location)>,
    entries: gio::ListStore,
    filtered: gtk::FilterListModel,
    filter: gtk::CustomFilter,
    hidden: Rc<Cell<bool>>,
    views: gtk::Stack,
    path: gtk::Stack,
    crumbs: gtk::Box,
    address: gtk::Entry,
    back: gtk::Button,
    forward: gtk::Button,
    star: gtk::Button,
    spinner: gtk::Spinner,
    status: gtk::Label,
    available: Cell<bool>,
    error: RefCell<Option<String>>,
}

impl Browser {
    pub fn new(
        initial: Location,
        favorites: Rc<Favorites>,
        icons: &gtk::Adjustment,
        location_changed: impl Fn(&Location) + 'static,
    ) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        toolbar.add_css_class("files-toolbar");
        let back = tool("go-previous-symbolic", "Back", "files-back");
        let forward = tool("go-next-symbolic", "Forward", "files-forward");
        let refresh = tool("view-refresh-symbolic", "Refresh", "files-refresh");
        let steps = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        steps.add_css_class("linked");
        steps.append(&back);
        steps.append(&forward);
        toolbar.append(&steps);
        toolbar.append(&refresh);

        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        crumbs.add_css_class("files-crumbs");
        crumbs.set_widget_name("files-crumbs");
        let edit = tool("document-edit-symbolic", "Edit location", "files-edit");
        let breadcrumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        crumbs.set_hexpand(true);
        breadcrumbs.append(&crumbs);
        breadcrumbs.append(&edit);
        let address = gtk::Entry::builder()
            .placeholder_text("Folder path or URI")
            .build();
        address.set_widget_name("files-address");
        address.update_property(&[gtk::accessible::Property::Label("Folder path or URI")]);
        address.set_width_chars(1);
        address.set_hexpand(true);
        let path = gtk::Stack::builder()
            .hexpand(true)
            .hhomogeneous(false)
            .build();
        path.add_named(&breadcrumbs, Some("crumbs"));
        path.add_named(&address, Some("address"));
        toolbar.append(&path);
        let star = tool("non-starred-symbolic", "Add to Favorites", "files-favorite");
        toolbar.append(&star);
        root.append(&toolbar);

        let search = alpha_design::search_field("Search this folder");
        search.set_widget_name("files-search");
        search.set_margin_start(12);
        search.set_margin_end(12);
        search.set_margin_bottom(8);
        root.append(&search);

        let entries = gio::ListStore::new::<glib::BoxedAnyObject>();
        let hidden = Rc::new(Cell::new(false));
        let query = Rc::new(RefCell::new(glib::GString::from("")));
        let filter = {
            let (hidden, query) = (Rc::clone(&hidden), Rc::clone(&query));
            gtk::CustomFilter::new(move |object| {
                let entry = entry(object);
                (hidden.get() || !entry.hidden) && entry.search.contains(query.borrow().as_str())
            })
        };
        let filtered = gtk::FilterListModel::new(Some(entries.clone()), Some(filter.clone()));
        let sorter = gtk::CustomSorter::new(|left, right| {
            let (left, right) = (entry(left), entry(right));
            right
                .directory
                .cmp(&left.directory)
                .then_with(|| left.sort.cmp(&right.sort))
                .into()
        });
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), Some(sorter));
        let selection = gtk::SingleSelection::new(Some(sorted));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let list = gtk::ListView::new(Some(selection.clone()), Some(factory(icons, false)));
        list.set_widget_name("files-list");
        list.add_css_class("files-list");
        let grid = gtk::GridView::new(Some(selection.clone()), Some(factory(icons, true)));
        grid.set_widget_name("files-grid");
        grid.add_css_class("files-grid");
        grid.set_max_columns(12);
        let views = gtk::Stack::builder().vexpand(true).build();
        views.set_widget_name("files-views");
        views.add_named(&scroll(&grid), Some("grid"));
        views.add_named(&scroll(&list), Some("list"));
        root.append(&views);

        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        footer.add_css_class("files-footer");
        let spinner = gtk::Spinner::new();
        spinner.set_visible(false);
        let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
        status.set_widget_name("files-status");
        status.add_css_class("dim-label");
        footer.append(&spinner);
        footer.append(&status);
        root.append(&footer);

        let browser = Rc::new(Self {
            root,
            search,
            selection,
            favorites,
            history: RefCell::new(History::new(initial)),
            job: RefCell::new(None),
            location_changed: Box::new(location_changed),
            entries,
            filtered,
            filter,
            hidden,
            views,
            path,
            crumbs,
            address,
            back,
            forward,
            star,
            spinner,
            status,
            available: Cell::new(false),
            error: RefCell::new(None),
        });
        let weak = Rc::downgrade(&browser);
        browser.search.connect_changed(move |search| {
            query.replace(glib::casefold(search.text()));
            if let Some(browser) = weak.upgrade() {
                browser.filter.changed(gtk::FilterChange::Different);
                browser.update_status();
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.address.connect_activate(move |address| {
            if let Some(browser) = weak.upgrade() {
                if let Some(location) = Location::from_address(&address.text(), &browser.location())
                {
                    browser.visit(location);
                }
            }
        });
        let escape = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(&browser);
        escape.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(browser) = weak.upgrade() {
                    browser.path.set_visible_child_name("crumbs");
                    edit_focus(&browser.crumbs);
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        browser.address.add_controller(escape);

        let click = |button: &gtk::Button, action: fn(&Rc<Self>)| {
            let weak = Rc::downgrade(&browser);
            button.connect_clicked(move |_| {
                if let Some(browser) = weak.upgrade() {
                    action(&browser);
                }
            });
        };
        click(&browser.back, |browser| browser.step(-1));
        click(&browser.forward, |browser| browser.step(1));
        click(&refresh, Self::refresh);
        click(&edit, |browser| browser.edit_address());
        click(&browser.star, |browser| browser.toggle_favorite());
        let weak = Rc::downgrade(&browser);
        browser.selection.connect_selected_notify(move |_| {
            if let Some(browser) = weak.upgrade() {
                browser.update_star();
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.selection.connect_items_changed(move |_, _, _, _| {
            if let Some(browser) = weak.upgrade() {
                browser.update_status();
            }
        });
        let weak = Rc::downgrade(&browser);
        list.connect_activate(move |_, position| {
            if let Some(browser) = weak.upgrade() {
                browser.activate_entry(position);
            }
        });
        let weak = Rc::downgrade(&browser);
        grid.connect_activate(move |_, position| {
            if let Some(browser) = weak.upgrade() {
                browser.activate_entry(position);
            }
        });
        browser
    }

    pub fn location(&self) -> Location {
        self.history.borrow().current().clone()
    }

    pub fn visit(self: &Rc<Self>, location: Location) {
        if self.location() != location {
            self.history.borrow_mut().visit(location);
            self.search.set_text("");
        }
        self.refresh();
    }

    pub fn step(self: &Rc<Self>, offset: isize) {
        if self.history.borrow_mut().step(offset) {
            self.search.set_text("");
            self.refresh();
        }
    }

    pub fn set_view(&self, list: bool) {
        self.views
            .set_visible_child_name(if list { "list" } else { "grid" });
    }

    pub fn set_hidden(&self, hidden: bool) {
        if self.hidden.replace(hidden) != hidden {
            self.filter.changed(gtk::FilterChange::Different);
        }
    }

    pub fn edit_address(&self) {
        let address = match self.location() {
            Location::Folder(file) => file
                .path()
                .and_then(|path| path.into_os_string().into_string().ok())
                .map_or_else(|| file.uri().to_string(), |path| path),
            Location::Favorites => String::new(),
        };
        self.address.set_text(&address);
        self.path.set_visible_child_name("address");
        self.address.grab_focus();
        self.address.select_region(0, -1);
    }

    pub fn refresh(self: &Rc<Self>) {
        self.cancel();
        self.available.set(false);
        self.error.take();
        let location = self.location();
        self.spinner
            .set_visible(matches!(location, Location::Folder(_)));
        self.spinner.set_spinning(self.spinner.is_visible());
        self.entries.remove_all();
        self.selection.unselect_all();
        self.update_path();
        (self.location_changed)(&location);
        match location {
            Location::Favorites => {
                self.filtered.set_model(Some(&self.favorites.entries));
                if let Some(error) = self.favorites.error() {
                    self.show_error(format!("Could not read Favorites. {error}"));
                }
            }
            Location::Folder(folder) => {
                self.filtered.set_model(Some(&self.entries));
                let cancel = gio::Cancellable::new();
                self.job.replace(Some(cancel.clone()));
                let weak = Rc::downgrade(self);
                let recent = folder.uri_scheme().as_deref() == Some("recent");
                let callback_cancel = cancel.clone();
                folder.enumerate_children_async(
                    ATTRIBUTES,
                    gio::FileQueryInfoFlags::NONE,
                    glib::Priority::DEFAULT,
                    Some(&cancel),
                    move |result| {
                        let Some(browser) =
                            weak.upgrade().filter(|_| !callback_cancel.is_cancelled())
                        else {
                            if let Ok(enumerator) = result {
                                close(&enumerator);
                            }
                            return;
                        };
                        match result {
                            Ok(enumerator) => {
                                browser.available.set(true);
                                browser.update_star();
                                browser.load_batch(enumerator, callback_cancel, recent);
                            }
                            Err(error) => {
                                browser.finish(Some(format!("Could not open folder. {error}")))
                            }
                        }
                    },
                );
            }
        }
        self.update_star();
        self.update_status();
    }

    fn load_batch(
        self: &Rc<Self>,
        enumerator: gio::FileEnumerator,
        cancel: gio::Cancellable,
        recent: bool,
    ) {
        let weak = Rc::downgrade(self);
        let source = enumerator.clone();
        let callback_cancel = cancel.clone();
        enumerator.next_files_async(256, glib::Priority::DEFAULT, Some(&cancel), move |result| {
            let Some(browser) = weak.upgrade().filter(|_| !callback_cancel.is_cancelled()) else {
                close(&source);
                return;
            };
            match result {
                Ok(files) if !files.is_empty() => {
                    let batch: Vec<_> = files
                        .iter()
                        .map(|info| {
                            glib::BoxedAnyObject::new(Entry::from_info(&source, info, recent))
                        })
                        .collect();
                    browser.entries.splice(browser.entries.n_items(), 0, &batch);
                    browser.load_batch(source, callback_cancel, recent);
                }
                result => {
                    close(&source);
                    browser.finish(
                        result
                            .err()
                            .map(|error| format!("Could not finish reading folder. {error}")),
                    );
                }
            }
        });
    }

    fn cancel(&self) {
        if let Some(job) = self.job.take() {
            job.cancel();
        }
    }

    fn finish(&self, error: Option<String>) {
        self.job.take();
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.error.replace(error);
        self.update_status();
    }

    fn show_error(&self, text: String) {
        self.error.replace(Some(text));
        self.update_status();
    }

    fn update_status(&self) {
        let count = self.selection.n_items();
        let text = if let Some(error) = self.error.borrow().as_ref() {
            error.clone()
        } else if self.spinner.is_spinning() && count == 0 {
            "Loading…".into()
        } else if count == 0 && !self.search.text().is_empty() {
            "No matching items".into()
        } else if count == 0 && self.location() == Location::Favorites {
            "No favorite folders yet".into()
        } else {
            format!("{count} {}", if count == 1 { "item" } else { "items" })
        };
        self.status.set_label(&text);
    }

    fn update_path(self: &Rc<Self>) {
        let history = self.history.borrow();
        self.back.set_sensitive(history.can_step(-1));
        self.forward.set_sensitive(history.can_step(1));
        let location = history.current().clone();
        drop(history);
        self.path.set_visible_child_name("crumbs");
        while let Some(child) = self.crumbs.first_child() {
            self.crumbs.remove(&child);
        }
        let Location::Folder(file) = location else {
            self.crumbs.append(&gtk::Label::new(Some("Favorites")));
            return;
        };
        let mut ancestors = vec![file];
        while let Some(parent) = ancestors.last().and_then(|file| file.parent()) {
            ancestors.push(parent);
        }
        ancestors.reverse();
        let omitted = ancestors.len().saturating_sub(3);
        if omitted > 0 {
            let menu = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .tooltip_text("Parent folders")
                .build();
            let popover = gtk::Popover::new();
            let parents = gtk::Box::new(gtk::Orientation::Vertical, 0);
            for ancestor in &ancestors[..omitted] {
                parents.append(&self.crumb(ancestor, Some(&popover)));
            }
            popover.set_child(Some(&parents));
            menu.set_popover(Some(&popover));
            self.crumbs.append(&menu);
        }
        for (index, ancestor) in ancestors[omitted..].iter().enumerate() {
            if index > 0 {
                self.crumbs
                    .append(&gtk::Image::from_icon_name("go-next-symbolic"));
            }
            let button = self.crumb(ancestor, None);
            if index + omitted + 1 == ancestors.len() {
                button.add_css_class("heading");
            }
            self.crumbs.append(&button);
        }
    }

    fn crumb(self: &Rc<Self>, folder: &gio::File, popover: Option<&gtk::Popover>) -> gtk::Button {
        let label = gtk::Label::builder()
            .label(folder_label(folder))
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(12)
            .build();
        let button = gtk::Button::builder()
            .child(&label)
            .tooltip_text(folder.parse_name())
            .build();
        button.add_css_class("flat");
        button.set_widget_name("files-crumb");
        let weak = Rc::downgrade(self);
        let folder = folder.clone();
        let popover = popover.map(ObjectExt::downgrade);
        button.connect_clicked(move |_| {
            if let Some(popover) = popover.as_ref().and_then(glib::WeakRef::upgrade) {
                popover.popdown();
            }
            if let Some(browser) = weak.upgrade() {
                browser.visit(Location::Folder(folder.clone()));
                edit_focus(&browser.crumbs);
            }
        });
        button
    }

    fn favorite_target(&self) -> Option<gio::File> {
        match self.location() {
            Location::Folder(file) if self.available.get() => {
                let virtual_folder =
                    matches!(file.uri_scheme().as_deref(), Some("recent" | "trash"));
                (!virtual_folder).then_some(file)
            }
            Location::Favorites => self
                .selection
                .selected_item()
                .map(|item| entry(&item).file.clone()),
            _ => None,
        }
    }

    pub fn update_star(&self) {
        let target = self.favorite_target();
        let saved = target
            .as_ref()
            .is_some_and(|target| self.favorites.contains(target));
        let label = if saved {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        };
        self.star.set_icon_name(if saved {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        });
        self.star.set_tooltip_text(Some(label));
        self.star
            .update_property(&[gtk::accessible::Property::Label(label)]);
        self.star.set_sensitive(target.is_some());
    }

    fn toggle_favorite(&self) {
        if let Some(target) = self.favorite_target() {
            match self.favorites.toggle(&target) {
                Ok(()) => {
                    self.error.take();
                    self.update_star();
                    self.update_status();
                }
                Err(error) => self.show_error(format!("Could not update Favorites. {error}")),
            }
        }
    }

    fn activate_entry(self: &Rc<Self>, position: u32) {
        let Some(item) = self.selection.item(position) else {
            return;
        };
        let item = entry(&item);
        if item.directory {
            self.visit(Location::Folder(item.file.clone()));
        } else {
            let weak = Rc::downgrade(self);
            let location = self.location();
            let uri = item.file.uri();
            let recent_uri = uri.clone();
            let context = self.root.display().app_launch_context();
            gio::AppInfo::launch_default_for_uri_async(
                &uri,
                Some(&context),
                gio::Cancellable::NONE,
                move |result| match result {
                    Ok(()) => {
                        gtk::RecentManager::default().add_item(&recent_uri);
                    }
                    Err(error) => {
                        if let Some(browser) = weak
                            .upgrade()
                            .filter(|browser| browser.location() == location)
                        {
                            browser.show_error(format!("Could not open file. {error}"));
                        }
                    }
                },
            );
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn close(enumerator: &gio::FileEnumerator) {
    enumerator.close_async(glib::Priority::DEFAULT, gio::Cancellable::NONE, |_| {});
}

fn entry(object: &glib::Object) -> std::cell::Ref<'_, Entry> {
    object
        .downcast_ref::<glib::BoxedAnyObject>()
        .expect("file entry")
        .borrow()
}

fn edit_focus(crumbs: &gtk::Box) {
    if let Some(child) = crumbs.last_child() {
        child.grab_focus();
    }
}

pub fn tool(icon: &str, title: &str, name: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(title));
    button.set_widget_name(name);
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    button
}

fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(child)
        .build()
}

fn factory(icons: &gtk::Adjustment, grid: bool) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let icons = icons.clone();
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let orientation = if grid {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        };
        let tile = gtk::Box::new(orientation, 8);
        tile.add_css_class(if grid { "files-tile" } else { "files-row" });
        let image = gtk::Image::new();
        icons
            .bind_property("value", &image, "pixel-size")
            .transform_to(move |_, value: f64| {
                Some(if grid { value as i32 } else { value as i32 / 2 })
            })
            .sync_create()
            .build();
        let title = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(if grid { 15 } else { 45 })
            .xalign(if grid { 0.5 } else { 0.0 })
            .hexpand(true)
            .build();
        tile.append(&image);
        tile.append(&title);
        if !grid {
            let size = gtk::Label::new(None);
            size.add_css_class("dim-label");
            tile.append(&size);
        }
        item.set_child(Some(&tile));
    });
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let Some(object) = item.item() else { return };
        let entry = entry(&object);
        let tile = item.child().and_downcast::<gtk::Box>().expect("file row");
        let image = tile
            .first_child()
            .and_downcast::<gtk::Image>()
            .expect("file icon");
        let title = image
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .expect("file name");
        image.set_from_gicon(&entry.icon);
        title.set_label(&entry.label);
        tile.set_tooltip_text(Some(&entry.label));
        if let Some(size) = title.next_sibling().and_downcast::<gtk::Label>() {
            let value = entry
                .size
                .map_or_else(String::new, |size| glib::format_size(size).to_string());
            size.set_label(&value);
        }
    });
    factory
}
