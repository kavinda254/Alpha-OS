use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::locations::{folder_label, History, Location};
use crate::model::{Entry, Favorites, ATTRIBUTES};
use crate::{file_actions, operations::Item};
use crate::{
    preferences::{Preferences, COLORS},
    thumbnails::Thumbnails,
};

pub enum DropItems {
    Files(Vec<gio::File>),
    Shelf(crate::shelf::Payload),
}

pub type DropFiles = Rc<dyn Fn(DropItems, gio::File) -> bool>;

pub struct Browser {
    pub root: gtk::Box,
    pub search: gtk::SearchEntry,
    pub selection: gtk::MultiSelection,
    favorites: Rc<Favorites>,
    history: RefCell<History>,
    job: RefCell<Option<gio::Cancellable>>,
    location_changed: Box<dyn Fn(&Location)>,
    entries: gio::ListStore,
    filtered: gtk::FilterListModel,
    filter: gtk::CustomFilter,
    hidden: Rc<Cell<bool>>,
    criteria: Rc<RefCell<crate::search::Criteria>>,
    search_options: gtk::MenuButton,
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
    detached: Cell<bool>,
    error: RefCell<Option<String>>,
    context_menu: gtk::PopoverMenu,
    restore_selection: RefCell<HashSet<glib::GString>>,
}

impl Browser {
    pub fn new(
        initial: Location,
        favorites: Rc<Favorites>,
        preferences: Rc<Preferences>,
        thumbnails: Rc<Thumbnails>,
        icons: &gtk::Adjustment,
        drop_files: DropFiles,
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
        search.set_hexpand(true);
        let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        search_row.set_margin_start(12);
        search_row.set_margin_end(12);
        search_row.set_margin_bottom(8);
        search_row.append(&search);
        let search_options = gtk::MenuButton::builder()
            .icon_name("view-filter-symbolic")
            .tooltip_text("Smart Search filters")
            .build();
        search_options.set_widget_name("files-search-filters");
        search_row.append(&search_options);
        root.append(&search_row);

        let entries = gio::ListStore::new::<glib::BoxedAnyObject>();
        let hidden = Rc::new(Cell::new(false));
        let query = Rc::new(RefCell::new(glib::GString::from("")));
        let criteria = Rc::new(RefCell::new(crate::search::Criteria::default()));
        let filter = {
            let (hidden, query, criteria) =
                (Rc::clone(&hidden), Rc::clone(&query), Rc::clone(&criteria));
            gtk::CustomFilter::new(move |object| {
                let entry = entry(object);
                (hidden.get() || !entry.hidden)
                    && entry.search.contains(query.borrow().as_str())
                    && criteria.borrow().matches(&entry)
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
        let selection = gtk::MultiSelection::new(Some(sorted));
        let context_menu = gtk::PopoverMenu::from_model(Some(&file_actions::menu()));
        context_menu.set_has_arrow(false);
        context_menu.set_parent(&root);
        let list = gtk::ListView::new(
            Some(selection.clone()),
            Some(factory(
                icons,
                false,
                &selection,
                &context_menu,
                &drop_files,
                (&preferences, &thumbnails),
            )),
        );
        list.set_widget_name("files-list");
        list.add_css_class("files-list");
        let grid = gtk::GridView::new(
            Some(selection.clone()),
            Some(factory(
                icons,
                true,
                &selection,
                &context_menu,
                &drop_files,
                (&preferences, &thumbnails),
            )),
        );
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
            criteria,
            search_options,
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
            detached: Cell::new(false),
            error: RefCell::new(None),
            context_menu,
            restore_selection: RefCell::new(HashSet::new()),
        });
        let weak = Rc::downgrade(&browser);
        browser.search_options.set_create_popup_func(move |button| {
            if button.popover().is_none() {
                let weak = weak.clone();
                crate::search::bind(button, move |criteria| {
                    if let Some(browser) = weak.upgrade() {
                        browser.set_criteria(criteria);
                    }
                });
            }
        });
        for view in [list.upcast_ref::<gtk::Widget>(), grid.upcast_ref()] {
            file_actions::shortcuts(view);
            let weak = Rc::downgrade(&browser);
            let drop_files = Rc::clone(&drop_files);
            view.add_controller(drop_target(move |files| {
                weak.upgrade()
                    .and_then(|browser| browser.destination())
                    .is_some_and(|destination| drop_files(files, destination))
            }));
        }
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
        click(&refresh, Self::retry);
        click(&edit, |browser| browser.edit_address());
        click(&browser.star, |browser| browser.toggle_favorite());
        let weak = Rc::downgrade(&browser);
        browser.selection.connect_selection_changed(move |_, _, _| {
            if let Some(browser) = weak.upgrade() {
                browser.update_star();
                browser.update_status();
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

    pub fn destination(&self) -> Option<gio::File> {
        match self.location() {
            Location::Folder(file) if self.available.get() && file.path().is_some() => Some(file),
            _ => None,
        }
    }

    pub fn selected(&self) -> Vec<Item> {
        selected(&self.selection)
    }

    pub fn has_selected_regular_file(&self) -> bool {
        let selected = self.selection.selection();
        selected.size() == 1
            && self
                .selection
                .item(selected.minimum())
                .is_some_and(|object| entry(&object).kind == gio::FileType::Regular)
    }

    pub fn visit(self: &Rc<Self>, location: Location) {
        if self.location() != location {
            self.history.borrow_mut().visit(location);
            self.reset_search();
        }
        self.retry();
    }

    pub fn step(self: &Rc<Self>, offset: isize) {
        if self.history.borrow_mut().step(offset) {
            self.reset_search();
            self.retry();
        }
    }

    fn set_criteria(&self, criteria: crate::search::Criteria) {
        if criteria.is_active() {
            self.search_options.add_css_class("suggested-action");
        } else {
            self.search_options.remove_css_class("suggested-action");
        }
        self.criteria.replace(criteria);
        self.filter.changed(gtk::FilterChange::Different);
        self.update_status();
    }

    fn reset_search(&self) {
        self.search.set_text("");
        if let Some(popover) = self.search_options.popover() {
            popover.popdown();
            self.search_options.set_popover(None::<&gtk::Popover>);
            self.set_criteria(crate::search::Criteria::default());
        }
    }

    pub fn set_view(&self, list: bool) {
        self.views
            .set_visible_child_name(if list { "list" } else { "grid" });
    }

    pub fn focus_view(&self) {
        let focused = self
            .views
            .visible_child()
            .and_downcast::<gtk::ScrolledWindow>()
            .and_then(|view| view.child())
            .is_some_and(|view| view.grab_focus());
        if !focused {
            self.search.grab_focus();
        }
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
        self.load(false);
    }

    pub fn retry(self: &Rc<Self>) {
        self.detached.set(false);
        self.load(true);
    }

    fn load(self: &Rc<Self>, allow_mount: bool) {
        self.cancel();
        self.restore_selection.borrow_mut().clear();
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
                self.enumerate(folder, cancel, allow_mount);
            }
        }
        self.update_star();
        self.update_status();
    }

    fn enumerate(self: &Rc<Self>, folder: gio::File, cancel: gio::Cancellable, allow_mount: bool) {
        let weak = Rc::downgrade(self);
        let location = folder.clone();
        let pending = cancel.clone();
        folder.enumerate_children_async(
            ATTRIBUTES,
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
            Some(&cancel),
            move |result| {
                let Some(browser) = weak.upgrade().filter(|_| !pending.is_cancelled()) else {
                    if let Ok(enumerator) = result {
                        close(&enumerator);
                    }
                    return;
                };
                match result {
                    Ok(enumerator) => {
                        browser.available.set(true);
                        browser.update_star();
                        (browser.location_changed)(&browser.location());
                        let use_target = matches!(
                            location.uri_scheme().as_deref(),
                            Some("recent" | "network" | "dns-sd")
                        );
                        browser.load_batch(enumerator, pending, use_target);
                    }
                    Err(error)
                        if allow_mount
                            && error.matches(gio::IOErrorEnum::NotMounted)
                            && location
                                .uri_scheme()
                                .as_deref()
                                .is_some_and(crate::locations::network_scheme) =>
                    {
                        browser.mount(location, pending);
                    }
                    Err(error) => browser.finish(Some(format!("Could not open folder. {error}"))),
                }
            },
        );
    }

    fn mount(self: &Rc<Self>, folder: gio::File, cancel: gio::Cancellable) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let operation = gtk::MountOperation::new(window.as_ref());
        let weak = Rc::downgrade(self);
        let location = folder.clone();
        let pending = cancel.clone();
        folder.mount_enclosing_volume(
            gio::MountMountFlags::NONE,
            Some(&operation),
            Some(&cancel),
            move |result| {
                let Some(browser) = weak.upgrade().filter(|_| !pending.is_cancelled()) else {
                    return;
                };
                match result {
                    Err(error) if !error.matches(gio::IOErrorEnum::AlreadyMounted) => {
                        browser.finish(Some(format!("Could not connect to server. {error}")));
                    }
                    _ => browser.enumerate(location, pending, false),
                }
            },
        );
    }

    pub fn reload(self: &Rc<Self>) {
        if self.detached.get() {
            return;
        }
        let selected = self
            .selected()
            .into_iter()
            .map(|item| item.file.uri())
            .collect();
        self.refresh();
        self.restore_selection.replace(selected);
        if self.job.borrow().is_none() {
            self.reselect();
        }
    }

    pub fn select_file(&self, file: &gio::File) {
        self.reset_search();
        self.selection.unselect_all();
        self.focus_view();
        self.restore_selection.replace(HashSet::from([file.uri()]));
        if self.job.borrow().is_none() {
            self.reselect();
        }
    }

    pub fn mount_removed(&self, root: &gio::File) {
        let location = self.location();
        let Location::Folder(folder) = &location else {
            return;
        };
        if !folder.equal(root) && !folder.has_prefix(root) {
            return;
        }
        self.cancel();
        self.detached.set(true);
        self.available.set(false);
        self.entries.remove_all();
        self.restore_selection.borrow_mut().clear();
        self.finish(Some("This storage location was disconnected.".into()));
        self.update_star();
        (self.location_changed)(&location);
    }

    fn reselect(&self) {
        let selected = self.restore_selection.take();
        if selected.is_empty() {
            return;
        }
        for index in 0..self.selection.n_items() {
            if self
                .selection
                .item(index)
                .is_some_and(|object| selected.contains(&entry(&object).file.uri()))
            {
                self.selection.select_item(index, false);
            }
        }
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
        // Keep the first results and remote reads small. Bigger local batches
        // reduce repeated filter, sort, and view updates in large directories.
        let limit = if self.entries.n_items() > 0 && enumerator.container().is_native() {
            1024
        } else {
            256
        };
        enumerator.next_files_async(limit, glib::Priority::DEFAULT, Some(&cancel), move |result| {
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
        self.reselect();
        self.update_status();
    }

    fn show_error(&self, text: String) {
        self.error.replace(Some(text));
        self.update_status();
    }

    fn update_status(&self) {
        let count = self.selection.n_items();
        let selected = self.selection.selection().size();
        let text = if let Some(error) = self.error.borrow().as_ref() {
            error.clone()
        } else if self.spinner.is_spinning() && count == 0 {
            "Loading…".into()
        } else if count == 0
            && (!self.search.text().is_empty() || self.criteria.borrow().is_active())
        {
            "No matching items".into()
        } else if count == 0 && self.location() == Location::Favorites {
            "No favorite folders yet".into()
        } else if selected > 0 {
            format!("{selected} selected · {count} items")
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
                (!virtual_folder && !crate::desktop::shield_path(&file)).then_some(file)
            }
            Location::Favorites => {
                let items = self.selected();
                (items.len() == 1).then(|| items[0].file.clone())
            }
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

    pub fn toggle_favorite(&self) {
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
        } else if item
            .file
            .path()
            .or_else(|| item.file.basename())
            .is_some_and(|path| crate::desktop::reviewable(&path))
        {
            if let Err(error) = crate::desktop::review(&item.file) {
                self.show_error(error);
            }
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
                    Ok(()) if crate::preferences::persistable(&gio::File::for_uri(&recent_uri)) => {
                        gtk::RecentManager::default().add_item(&recent_uri);
                    }
                    Ok(()) => {}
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
        self.context_menu.unparent();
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

fn factory(
    icons: &gtk::Adjustment,
    grid: bool,
    selection: &gtk::MultiSelection,
    context: &gtk::PopoverMenu,
    drop_files: &DropFiles,
    visuals: (&Rc<Preferences>, &Rc<Thumbnails>),
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let icons = icons.clone();
    let selection = selection.downgrade();
    let context = context.downgrade();
    let drop_files = Rc::clone(drop_files);
    let (preferences, thumbs) = (Rc::clone(visuals.0), Rc::clone(visuals.1));
    let on_map = Rc::clone(&thumbs);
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
        image.set_widget_name("files-entry-icon");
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
        let decoration = gtk::Label::builder()
            .max_width_chars(20)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        decoration.set_widget_name("files-folder-label");
        decoration.add_css_class("dim-label");
        tile.append(&decoration);
        if !grid {
            let size = gtk::Label::new(None);
            size.add_css_class("dim-label");
            tile.append(&size);
        }
        if grid {
            let item = item.downgrade();
            let cache = Rc::clone(&on_map);
            image.connect_map(move |image| {
                if let Some(item) = item.upgrade() {
                    request_thumbnail(&cache, &item, image);
                }
            });
        }
        let gesture = gtk::GestureClick::new();
        gesture.set_button(3);
        let row = item.downgrade();
        let model = selection.clone();
        let menu = context.clone();
        gesture.connect_pressed(move |gesture, _, x, y| {
            let (Some(item), Some(selection), Some(menu)) =
                (row.upgrade(), model.upgrade(), menu.upgrade())
            else {
                return;
            };
            let widget = gesture.widget();
            let position = item.position();
            if !selection.is_selected(position) {
                selection.select_item(position, true);
            }
            if let Some(point) = menu.parent().and_then(|parent| {
                widget.compute_point(&parent, &gtk::graphene::Point::new(x as f32, y as f32))
            }) {
                menu.set_pointing_to(Some(&gdk::Rectangle::new(
                    point.x() as i32,
                    point.y() as i32,
                    1,
                    1,
                )));
                menu.popup();
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        tile.add_controller(gesture);

        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::COPY);
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let row = item.downgrade();
        let model = selection.clone();
        drag.connect_prepare(move |_, _, _| {
            let (Some(row), Some(selection)) = (row.upgrade(), model.upgrade()) else {
                return None;
            };
            let position = row.position();
            if !selection.is_selected(position) {
                selection.select_item(position, true);
            }
            let files: Vec<_> = selected(&selection)
                .into_iter()
                .map(|item| item.file)
                .collect();
            (!files.is_empty()).then(|| file_actions::provider(&files, false))
        });
        tile.add_controller(drag);

        let row = item.downgrade();
        let drop_files = Rc::clone(&drop_files);
        let target = drop_target(move |sources| {
            let Some(object) = row.upgrade().and_then(|row| row.item()) else {
                return false;
            };
            let folder = entry(&object);
            folder.directory
                && folder.file.path().is_some()
                && drop_files(sources, folder.file.clone())
        });
        let row = item.downgrade();
        target.connect_accept(move |_, drop| {
            let folder = row
                .upgrade()
                .and_then(|row| row.item())
                .is_some_and(|object| {
                    let item = entry(&object);
                    item.directory && item.file.path().is_some()
                });
            folder && !drop_action(drop).is_empty()
        });
        tile.add_controller(target);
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
        for (_, class) in &COLORS[1..] {
            image.remove_css_class(class);
        }
        title.set_label(&entry.label);
        tile.set_tooltip_text(Some(&entry.label));
        let decoration = title
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .expect("folder label");
        let (label, color) = if entry.directory {
            preferences.decoration(&entry.file)
        } else {
            (String::new(), 0)
        };
        decoration.set_visible(!label.is_empty());
        decoration.set_label(&label);
        if color > 0 {
            image.set_icon_name(Some("folder-symbolic"));
            image.add_css_class(COLORS[color].1);
        }
        if let Some(size) = decoration.next_sibling().and_downcast::<gtk::Label>() {
            let value = entry
                .size
                .map_or_else(String::new, |size| glib::format_size(size).to_string());
            size.set_label(&value);
        }
        if grid {
            request_thumbnail(&thumbs, item, &image);
        }
    });
    factory
}

fn request_thumbnail(cache: &Rc<Thumbnails>, item: &gtk::ListItem, image: &gtk::Image) {
    let Some(object) = item.item() else { return };
    let key = entry(&object).thumbnail.clone();
    if let Some(key) = key {
        cache.request(key, item, &object, image);
    }
}

fn selected(selection: &gtk::MultiSelection) -> Vec<Item> {
    let set = selection.selection();
    let Some((iter, first)) = gtk::BitsetIter::init_first(&set) else {
        return Vec::new();
    };
    std::iter::once(first)
        .chain(iter)
        .filter_map(|index| {
            let object = selection.item(index)?;
            let entry = entry(&object);
            Some(Item {
                file: entry.file.clone(),
                identity: entry.identity.clone(),
                directory: entry.directory,
            })
        })
        .collect()
}

fn drop_target(drop_files: impl Fn(DropItems) -> bool + 'static) -> gtk::DropTarget {
    let target = gtk::DropTarget::new(
        crate::shelf::Payload::static_type(),
        gdk::DragAction::COPY | gdk::DragAction::MOVE,
    );
    target.set_types(&[
        crate::shelf::Payload::static_type(),
        gdk::FileList::static_type(),
    ]);
    let motion = |target: &gtk::DropTarget, _, _| {
        target
            .current_drop()
            .map_or(gdk::DragAction::empty(), |drop| drop_action(&drop))
    };
    target.connect_enter(motion);
    target.connect_motion(motion);
    target.connect_drop(move |target, value, _, _| {
        let Some(drop) = target.current_drop() else {
            return false;
        };
        if let Ok(shelf) = value.get::<crate::shelf::Payload>() {
            let expected = if shelf.kind == crate::operations::Transfer::Move {
                gdk::DragAction::MOVE
            } else {
                gdk::DragAction::COPY
            };
            return drop.drag().is_some()
                && drop_action(&drop) == expected
                && drop_files(DropItems::Shelf(shelf));
        }
        drop_action(&drop) == gdk::DragAction::COPY
            && value
                .get::<gdk::FileList>()
                .is_ok_and(|files| drop_files(DropItems::Files(files.files())))
    });
    target
}

fn drop_action(drop: &gdk::Drop) -> gdk::DragAction {
    // Only an in-process shelf move may acknowledge MOVE to a drag source.
    if drop.drag().is_some()
        && drop
            .formats()
            .contains_type(crate::shelf::Payload::static_type())
        && drop.actions().contains(gdk::DragAction::MOVE)
    {
        gdk::DragAction::MOVE
    } else {
        drop.actions() & gdk::DragAction::COPY
    }
}
