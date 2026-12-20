mod browser;
mod desktop;
mod file_actions;
mod locations;
mod model;
mod operations;
mod peek;
mod preferences;
mod scan_ui;
mod scans;
mod search;
mod share;
mod shelf;
mod sidebar;
mod terminal;
#[cfg(test)]
mod tests;
mod thumbnails;
mod transfers;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use alpha_design as ui;
use gtk::{gdk, gio, glib};

use browser::{tool, Browser};
use locations::{Location, Place};
use model::Favorites;
use preferences::{Preferences, TabState};

const APP_ID: &str = "org.alpha.Files.Native";
const ICON_SIZES: [f64; 4] = [32.0, 48.0, 64.0, 96.0];

fn main() -> glib::ExitCode {
    let app = adw::Application::new(
        Some(APP_ID),
        gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::HANDLES_COMMAND_LINE,
    );
    app.add_main_option(
        "select",
        glib::Char::from(b's'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Show the parent folder and select the supplied file",
        None,
    );
    let state = Rc::new(RefCell::new(std::rc::Weak::<Files>::new()));
    app.connect_startup(|_| initialize());
    let activated = state.clone();
    app.connect_activate(move |app| {
        running_files(app, &activated);
    });
    let opened = state.clone();
    app.connect_open(move |app, paths, _| {
        let files = running_files(app, &opened);
        for path in paths {
            files.show_location(path.clone(), None);
        }
    });
    app.connect_command_line(move |app, command| {
        let select = command.options_dict().contains("select");
        let paths = command.arguments();
        if paths.len() < 2 {
            app.activate();
            return 0;
        }
        let files = running_files(app, &state);
        for arg in &paths[1..] {
            let file = command.create_file_for_arg(arg);
            if select {
                if let Some(parent) = file.parent() {
                    files.show_location(parent, Some(&file));
                }
            } else {
                files.show_location(file, None);
            }
        }
        0
    });
    app.run()
}

fn running_files(app: &adw::Application, state: &RefCell<std::rc::Weak<Files>>) -> Rc<Files> {
    if let Some(files) = state
        .borrow()
        .upgrade()
        .filter(|files| files.file_ui.parent().is_some())
    {
        if let Some(window) = files.file_ui.parent() {
            window.present();
        }
        return files;
    }
    let (window, files) = build(app);
    state.replace(Rc::downgrade(&files));
    window.present();
    files
}

fn initialize() {
    glib::set_application_name("ALPHA Files");
    let display = gdk::Display::default().expect("GTK display");
    ui::install_styles(&display);
    let css = gtk::CssProvider::new();
    css.load_from_string(include_str!("files.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

struct Files {
    tabs: adw::TabView,
    pages: RefCell<HashMap<adw::TabPage, Rc<Tab>>>,
    sidebar: sidebar::Sidebar,
    places: Vec<Place>,
    favorites: Rc<Favorites>,
    view: gtk::DropDown,
    hidden: gtk::CheckButton,
    icons: gtk::Adjustment,
    file_ui: file_actions::FileUi,
    shelf: RefCell<Option<Rc<shelf::Shelf>>>,
    preferences: Rc<Preferences>,
    thumbnails: Rc<thumbnails::Thumbnails>,
    session_timer: RefCell<Option<glib::SourceId>>,
}

struct Tab {
    split: gtk::Paned,
    left: Rc<Browser>,
    right: RefCell<Option<Rc<Browser>>>,
    right_active: Cell<bool>,
    loaded: Cell<bool>,
}

impl Tab {
    fn active(&self) -> Rc<Browser> {
        if self.right_active.get() {
            if let Some(right) = self.right.borrow().as_ref() {
                return Rc::clone(right);
            }
        }
        Rc::clone(&self.left)
    }

    fn set_active(&self, right: bool) {
        let other = self.right.borrow();
        self.right_active.set(right && other.is_some());
        style_pane(&self.left, other.is_some() && !right);
        if let Some(other) = other.as_ref() {
            style_pane(other, right);
        }
    }

    fn load(&self) {
        if !self.loaded.replace(true) {
            self.left.refresh();
            if let Some(right) = self.right.borrow().clone() {
                right.refresh();
            }
        }
    }
}

impl Files {
    fn open_shelf(&self, add_selection: bool) {
        let Some(parent) = self.file_ui.parent() else {
            return;
        };
        let shelf = self
            .shelf
            .borrow_mut()
            .get_or_insert_with(|| shelf::Shelf::new(&parent))
            .clone();
        if add_selection {
            if let Some(browser) = self.active() {
                shelf.add(
                    browser
                        .selected()
                        .into_iter()
                        .map(|item| item.file)
                        .collect(),
                );
            }
        }
        shelf.show();
    }

    fn active(&self) -> Option<Rc<Browser>> {
        self.current_tab().map(|(_, tab)| tab.active())
    }

    fn current_tab(&self) -> Option<(adw::TabPage, Rc<Tab>)> {
        let page = self.tabs.selected_page()?;
        let tab = self.pages.borrow().get(&page)?.clone();
        Some((page, tab))
    }

    fn browsers(&self, loaded_only: bool) -> Vec<Rc<Browser>> {
        self.pages
            .borrow()
            .values()
            .filter(|tab| !loaded_only || tab.loaded.get())
            .flat_map(|tab| {
                [Some(Rc::clone(&tab.left)), tab.right.borrow().clone()]
                    .into_iter()
                    .flatten()
            })
            .collect()
    }

    fn browser(
        self: &Rc<Self>,
        location: Location,
        page: &adw::TabPage,
        right: bool,
    ) -> Rc<Browser> {
        let weak = Rc::downgrade(self);
        let page_ref = page.downgrade();
        let drop_target = Rc::downgrade(self);
        let browser = Browser::new(
            location,
            Rc::clone(&self.favorites),
            Rc::clone(&self.preferences),
            Rc::clone(&self.thumbnails),
            &self.icons,
            Rc::new(move |sources, folder| {
                drop_target
                    .upgrade()
                    .is_some_and(|files| file_actions::drop_files(&files, sources, folder))
            }),
            move |location| {
                if let (Some(page), Some(files)) = (page_ref.upgrade(), weak.upgrade()) {
                    if !right {
                        page.set_title(&location.label());
                    }
                    if page.is_selected() {
                        files.update_active();
                    }
                    files.queue_session();
                }
            },
        );
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        let page_ref = page.downgrade();
        focus.connect_enter(move |_| {
            if let (Some(page), Some(files)) = (page_ref.upgrade(), weak.upgrade()) {
                if page.is_selected() {
                    files.focus_pane(right, false);
                }
            }
        });
        browser.root.add_controller(focus);
        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        let page_ref = page.downgrade();
        click.connect_pressed(move |_, _, _, _| {
            if let (Some(page), Some(files)) = (page_ref.upgrade(), weak.upgrade()) {
                if page.is_selected() {
                    files.focus_pane(right, false);
                }
            }
        });
        browser.root.add_controller(click);
        let weak = Rc::downgrade(self);
        browser.selection.connect_selection_changed(move |_, _, _| {
            if let Some(files) = weak.upgrade() {
                file_actions::update(&files);
            }
        });
        let weak = Rc::downgrade(self);
        browser.selection.connect_items_changed(move |_, _, _, _| {
            if let Some(files) = weak.upgrade() {
                file_actions::update(&files);
            }
        });
        browser.set_view(self.view.selected() == 1);
        browser.set_hidden(self.hidden.is_active());
        browser
    }

    fn show_location(self: &Rc<Self>, folder: gio::File, select: Option<&gio::File>) {
        let location = Location::Folder(folder);
        if self
            .active()
            .is_none_or(|browser| browser.location() != location)
        {
            self.new_tab(location);
        }
        if let (Some(browser), Some(file)) = (self.active(), select) {
            browser.select_file(file);
        }
    }

    fn new_tab(self: &Rc<Self>, location: Location) {
        self.open_tab(
            TabState {
                left: location,
                right: None,
                right_active: false,
            },
            true,
        );
    }

    fn open_tab(self: &Rc<Self>, state: TabState, select: bool) {
        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_widget_name("files-panes");
        split.set_wide_handle(true);
        let page = self.tabs.append(&split);
        let left = self.browser(state.left, &page, false);
        split.set_start_child(Some(&left.root));
        let tab = Rc::new(Tab {
            split,
            left,
            right: RefCell::new(None),
            right_active: Cell::new(false),
            loaded: Cell::new(false),
        });
        self.pages
            .borrow_mut()
            .insert(page.clone(), Rc::clone(&tab));
        if let Some(location) = state.right {
            self.add_right(&page, &tab, location);
            tab.set_active(state.right_active);
        }
        page.set_title(&tab.left.location().label());
        if select {
            self.tabs.set_selected_page(&page);
            tab.load();
        }
    }

    fn add_right(self: &Rc<Self>, page: &adw::TabPage, tab: &Tab, location: Location) {
        let right = self.browser(location, page, true);
        tab.right.replace(Some(Rc::clone(&right)));
        tab.split.set_end_child(Some(&right.root));
        let width = tab.split.width();
        if width > 0 {
            tab.split.set_position(width / 2);
        }
        if tab.loaded.get() {
            right.refresh();
        }
    }

    fn toggle_split(self: &Rc<Self>) {
        let Some((page, tab)) = self.current_tab() else {
            return;
        };
        if tab.right.borrow().is_some() {
            tab.set_active(false);
            tab.split.set_end_child(gtk::Widget::NONE);
            tab.right.take();
            tab.set_active(false);
            tab.left.focus_view();
        } else {
            self.add_right(&page, &tab, tab.left.location());
            tab.set_active(false);
        }
        self.update_active();
        self.queue_session();
    }

    fn focus_pane(self: &Rc<Self>, right: bool, grab_focus: bool) {
        let Some((_, tab)) = self.current_tab() else {
            return;
        };
        if tab.right_active.get() != right && (!right || tab.right.borrow().is_some()) {
            tab.set_active(right);
            self.update_active();
            self.queue_session();
        }
        if grab_focus {
            tab.active().focus_view();
        }
    }

    fn update_active(&self) {
        if let Some(browser) = self.active() {
            self.sidebar.select(&browser.location());
        }
        file_actions::update(self);
    }

    fn queue_session(self: &Rc<Self>) {
        if self.session_timer.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.session_timer
            .replace(Some(glib::timeout_add_local_once(
                std::time::Duration::from_millis(250),
                move || {
                    if let Some(files) = weak.upgrade() {
                        files.session_timer.take();
                        files.save_session();
                    }
                },
            )));
    }

    fn save_session(&self) {
        let pages = self.pages.borrow();
        let mut selected = 0;
        let mut session = Vec::new();
        for index in 0..self.tabs.n_pages() {
            let page = self.tabs.nth_page(index);
            if let Some(tab) = pages.get(&page) {
                if page.is_selected() {
                    selected = session.len();
                }
                session.push(TabState {
                    left: tab.left.location(),
                    right: tab.right.borrow().as_ref().map(|pane| pane.location()),
                    right_active: tab.right_active.get(),
                });
            }
        }
        if let Err(error) = self.preferences.save_session(&session, selected) {
            self.file_ui
                .message(&format!("Could not save tabs. {error}"));
        }
    }
}

fn style_pane(browser: &Browser, active: bool) {
    if active {
        browser.root.add_css_class("files-active-pane");
    } else {
        browser.root.remove_css_class("files-active-pane");
    }
}

fn build(app: &adw::Application) -> (adw::ApplicationWindow, Rc<Files>) {
    let shell = ui::AppWindow::new(app, "ALPHA Files");
    shell.window.set_widget_name("alpha-files");
    shell.window.set_icon_name(Some(APP_ID));
    desktop::sync_accent(&shell.window);
    let places = locations::sidebar();
    let sidebar = shell.navigation();
    sidebar.set_selection_mode(gtk::SelectionMode::Single);

    let tabs = adw::TabView::new();
    tabs.set_widget_name("files-tabs");
    tabs.set_vexpand(true);
    let bar = adw::TabBar::new();
    bar.set_view(Some(&tabs));
    bar.set_autohide(false);
    let new_tab = tool("tab-new-symbolic", "New tab", "files-new-tab");
    bar.set_end_action_widget(Some(&new_tab));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&bar);
    content.append(&tabs);
    shell.set_navigation_content(&content);
    let file_ui = file_actions::FileUi::new(&shell.window, &content);
    shell.header.pack_end(file_ui.transfers.button());
    let open_shelf = tool(
        "edit-paste-symbolic",
        "ALPHA Drop (Ctrl+Shift+D)",
        "files-open-drop",
    );
    open_shelf.set_action_name(Some("win.drop-shelf"));
    shell.header.pack_end(&open_shelf);
    let file_menu = gtk::MenuButton::builder()
        .icon_name("document-new-symbolic")
        .tooltip_text("File actions")
        .menu_model(&file_actions::menu())
        .build();
    file_menu.set_widget_name("files-actions");
    shell.header.pack_end(&file_menu);
    let dual = tool(
        "view-dual-symbolic",
        "Toggle split view (F3)",
        "files-dual-pane",
    );
    shell.header.pack_start(&dual);

    let options = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("View options")
        .build();
    options.set_widget_name("files-options");
    let popover = gtk::Popover::new();
    let settings = gtk::Box::new(gtk::Orientation::Vertical, 8);
    settings.add_css_class("files-settings");
    let view = choice(&settings, "Layout", "files-layout", &["Grid", "List"]);
    let size = choice(
        &settings,
        "Icon size",
        "files-icon-size",
        &["Small", "Medium", "Large", "Extra large"],
    );
    size.set_selected(1);
    let hidden = gtk::CheckButton::with_label("Show hidden files");
    hidden.set_widget_name("files-hidden");
    settings.append(&hidden);
    let theme = choice(
        &settings,
        "Appearance",
        "files-theme",
        &["System", "Light", "Dark"],
    );
    if let Some(control) = file_actions::island_setting() {
        settings.append(&control);
    }
    let themes = ui::button("ALPHA Themes…", false);
    themes.set_action_name(Some("win.file-alpha-themes"));
    settings.append(&themes);
    let customize = ui::button("Customize Sidebar…", false);
    settings.append(&customize);
    let connect = ui::button("Connect to Server…", false);
    settings.append(&connect);
    popover.set_child(Some(&settings));
    options.set_popover(Some(&popover));
    shell.header.pack_end(&options);

    let files = Rc::new(Files {
        tabs,
        pages: RefCell::new(HashMap::new()),
        sidebar: sidebar::Sidebar::new(sidebar),
        places,
        favorites: Rc::new(Favorites::open(
            glib::user_config_dir().join("alpha-files/favorites"),
        )),
        view,
        hidden,
        icons: gtk::Adjustment::new(ICON_SIZES[1], ICON_SIZES[0], ICON_SIZES[3], 16.0, 16.0, 0.0),
        file_ui,
        shelf: RefCell::new(None),
        preferences: Rc::new(Preferences::new(
            glib::user_config_dir().join("alpha-files"),
        )),
        thumbnails: Rc::new(thumbnails::Thumbnails::default()),
        session_timer: RefCell::new(None),
    });

    sidebar::Sidebar::bind(&files, sidebar);
    let weak = Rc::downgrade(&files);
    dual.connect_clicked(move |_| {
        if let Some(files) = weak.upgrade() {
            files.toggle_split();
        }
    });
    let weak = Rc::downgrade(&files);
    let options_ref = popover.downgrade();
    customize.connect_clicked(move |_| {
        if let Some(options) = options_ref.upgrade() {
            options.popdown();
        }
        if let Some(files) = weak.upgrade() {
            sidebar::customize(&files);
        }
    });
    let weak = Rc::downgrade(&files);
    let options_ref = popover.downgrade();
    connect.connect_clicked(move |_| {
        if let Some(options) = options_ref.upgrade() {
            options.popdown();
        }
        if let Some(files) = weak.upgrade() {
            sidebar::connect_server(&files);
        }
    });
    let weak = Rc::downgrade(&files);
    files.tabs.connect_selected_page_notify(move |_| {
        if let Some(files) = weak.upgrade() {
            if let Some((_, tab)) = files.current_tab() {
                tab.load();
            }
            files.update_active();
            files.queue_session();
        }
    });
    let weak = Rc::downgrade(&files);
    files.tabs.connect_page_detached(move |_, page, _| {
        if let Some(files) = weak.upgrade() {
            files.pages.borrow_mut().remove(page);
            files.queue_session();
        }
    });
    let weak = Rc::downgrade(&files);
    files.tabs.connect_page_reordered(move |_, _, _| {
        if let Some(files) = weak.upgrade() {
            files.queue_session();
        }
    });
    let window = shell.window.downgrade();
    files.tabs.connect_close_page(move |tabs, page| {
        if tabs.n_pages() == 1 {
            tabs.close_page_finish(page, false);
            let window = window.clone();
            glib::idle_add_local_once(move || {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            });
            return true;
        }
        false
    });

    let pinned = Rc::clone(&files);
    let weak = Rc::downgrade(&files);
    shell.window.connect_close_request(move |_| {
        if let Some(files) = weak.upgrade() {
            files.save_session();
        }
        glib::Propagation::Proceed
    });
    shell.window.connect_destroy(move |_| {
        if let Some(timer) = pinned.session_timer.take() {
            timer.remove();
        }
        pinned.pages.borrow_mut().clear();
    });
    let weak = Rc::downgrade(&files);
    new_tab.connect_clicked(move |_| {
        if let Some(files) = weak.upgrade() {
            new_current_tab(&files);
        }
    });
    let weak = Rc::downgrade(&files);
    files.view.connect_selected_notify(move |view| {
        if let Some(files) = weak.upgrade() {
            for browser in files.browsers(false) {
                browser.set_view(view.selected() == 1);
            }
        }
    });
    let weak = Rc::downgrade(&files);
    files.hidden.connect_toggled(move |hidden| {
        if let Some(files) = weak.upgrade() {
            for browser in files.browsers(false) {
                browser.set_hidden(hidden.is_active());
            }
        }
    });
    let weak = Rc::downgrade(&files);
    files
        .favorites
        .entries
        .connect_items_changed(move |_, _, _, _| {
            if let Some(files) = weak.upgrade() {
                sidebar::rebuild(&files);
                for browser in files.browsers(false) {
                    browser.update_star();
                }
            }
        });
    let icons = files.icons.clone();
    size.connect_selected_notify(move |size| {
        if let Some(value) = ICON_SIZES.get(size.selected() as usize) {
            icons.set_value(*value);
        }
    });
    theme.connect_selected_notify(move |theme| {
        let scheme = match theme.selected() {
            1 => adw::ColorScheme::ForceLight,
            2 => adw::ColorScheme::ForceDark,
            _ => adw::ColorScheme::Default,
        };
        ui::set_theme(&theme.display(), scheme);
    });
    shortcuts(&shell.window, &files);
    file_actions::bind(&shell.window, &files);
    let (session, selected) = files.preferences.session();
    if session.is_empty() {
        files.new_tab(Location::home());
    } else {
        for tab in session {
            files.open_tab(tab, false);
        }
        let index = selected.min(files.tabs.n_pages() as usize - 1) as i32;
        files.tabs.set_selected_page(&files.tabs.nth_page(index));
        if let Some((_, tab)) = files.current_tab() {
            tab.load();
            gtk::prelude::GtkWindowExt::set_focus(&shell.window, Some(&tab.active().search));
        }
    }
    (shell.window, files)
}

fn new_current_tab(files: &Rc<Files>) {
    files.new_tab(
        files
            .active()
            .map_or_else(Location::home, |browser| browser.location()),
    );
}

fn choice(parent: &gtk::Box, title: &str, name: &str, values: &[&str]) -> gtk::DropDown {
    let label = gtk::Label::builder().label(title).xalign(0.0).build();
    let choice = gtk::DropDown::from_strings(values);
    choice.set_widget_name(name);
    choice.update_property(&[gtk::accessible::Property::Label(title)]);
    parent.append(&label);
    parent.append(&choice);
    choice
}

fn shortcuts(window: &adw::ApplicationWindow, files: &Rc<Files>) {
    let keys = gtk::ShortcutController::new();
    keys.set_scope(gtk::ShortcutScope::Global);
    let action = |name: &str, key: &str, callback: fn(&Rc<Files>)| {
        let weak = Rc::downgrade(files);
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| {
            if let Some(files) = weak.upgrade() {
                callback(&files);
            }
        });
        window.add_action(&action);
        if let Some(trigger) = gtk::ShortcutTrigger::parse_string(key) {
            let weak = window.downgrade();
            let name = format!("win.{name}");
            let shortcut = gtk::CallbackAction::new(move |widget, _| {
                if weak
                    .upgrade()
                    .is_some_and(|window| !terminal::has_focus(&window))
                    && WidgetExt::activate_action(widget, &name, None).is_ok()
                {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            keys.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(shortcut)));
        }
    };
    action("new-tab", "<Control>t", new_current_tab);
    action("split", "F3", |files| files.toggle_split());
    action("drop-shelf", "<Control><Shift>d", |files| {
        files.open_shelf(false)
    });
    action("switch-pane", "", switch_pane);
    // Pane shortcuts work from either toolbar or view. GTK also uses F6 for focus traversal.
    let pane_shortcut = gtk::EventControllerKey::new();
    pane_shortcut.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = window.downgrade();
    pane_shortcut.connect_key_pressed(move |_, key, _, state| {
        if state.intersects(gtk::accelerator_get_default_mod_mask())
            || weak
                .upgrade()
                .is_some_and(|window| terminal::has_focus(&window))
        {
            return glib::Propagation::Proceed;
        }
        let name = match key {
            gdk::Key::F5 => "file-copy-other",
            gdk::Key::F6 => "switch-pane",
            _ => return glib::Propagation::Proceed,
        };
        if let Some(action) = weak.upgrade().and_then(|window| window.lookup_action(name)) {
            action.activate(None);
        }
        glib::Propagation::Stop
    });
    window.add_controller(pane_shortcut);
    action("bookmark", "<Control>d", |files| {
        if let Some(browser) = files.active() {
            browser.toggle_favorite();
        }
    });
    action("connect-server", "<Control>k", sidebar::connect_server);
    action("sidebar-settings", "<Control><Shift>b", sidebar::customize);
    action("close-tab", "<Control>w", |files| {
        if let Some(page) = files.tabs.selected_page() {
            files.tabs.close_page(&page);
        }
    });
    action("address", "<Control>l", |files| {
        if let Some(browser) = files.active() {
            browser.edit_address();
        }
    });
    action("search", "<Control>f", |files| {
        if let Some(browser) = files.active() {
            browser.search.grab_focus();
        }
    });
    action("refresh", "<Control>r", |files| {
        if let Some(browser) = files.active() {
            browser.retry();
        }
    });
    action("hidden", "<Control>h", |files| {
        files.hidden.set_active(!files.hidden.is_active())
    });
    action("back", "<Alt>Left", |files| {
        if let Some(browser) = files.active() {
            browser.step(-1);
        }
    });
    action("forward", "<Alt>Right", |files| {
        if let Some(browser) = files.active() {
            browser.step(1);
        }
    });
    window.add_controller(keys);
}

fn switch_pane(files: &Rc<Files>) {
    if let Some((_, tab)) = files.current_tab() {
        files.focus_pane(!tab.right_active.get(), true);
    }
}
