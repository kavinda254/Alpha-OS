mod browser;
mod file_actions;
mod locations;
mod model;
mod operations;
#[cfg(test)]
mod tests;
mod transfers;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use alpha_design as ui;
use gtk::{gdk, gio, glib};

use browser::{tool, Browser};
use locations::{Location, Place};
use model::Favorites;

const APP_ID: &str = "org.alpha.Files.Native";
const ICON_SIZES: [f64; 4] = [32.0, 48.0, 64.0, 96.0];

fn main() -> glib::ExitCode {
    let app = adw::Application::new(Some(APP_ID), gio::ApplicationFlags::empty());
    app.connect_startup(|_| initialize());
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            let (window, _) = build(app);
            window.present();
        }
    });
    app.run()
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
    pages: RefCell<HashMap<adw::TabPage, Rc<Browser>>>,
    sidebar: glib::WeakRef<gtk::ListBox>,
    places: Vec<Place>,
    favorites: Rc<Favorites>,
    view: gtk::DropDown,
    hidden: gtk::CheckButton,
    icons: gtk::Adjustment,
    file_ui: file_actions::FileUi,
}

impl Files {
    fn active(&self) -> Option<Rc<Browser>> {
        self.pages
            .borrow()
            .get(&self.tabs.selected_page()?)
            .cloned()
    }

    fn new_tab(self: &Rc<Self>, location: Location) {
        let weak = Rc::downgrade(self);
        let page_ref = glib::WeakRef::<adw::TabPage>::new();
        let page_handle = Rc::new(page_ref);
        let page_for_navigation = Rc::clone(&page_handle);
        let drop_target = Rc::downgrade(self);
        let browser = Browser::new(
            location,
            Rc::clone(&self.favorites),
            &self.icons,
            Rc::new(move |sources, folder| {
                drop_target
                    .upgrade()
                    .is_some_and(|files| file_actions::drop_files(&files, sources, folder))
            }),
            move |location| {
                if let Some(page) = page_for_navigation.upgrade() {
                    page.set_title(&location.label());
                    if page.is_selected() {
                        if let Some(files) = weak.upgrade() {
                            files.sync_sidebar(location);
                            file_actions::update(&files);
                        }
                    }
                }
            },
        );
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
        let page = self.tabs.append(&browser.root);
        page_handle.set(Some(&page));
        self.pages
            .borrow_mut()
            .insert(page.clone(), Rc::clone(&browser));
        self.tabs.set_selected_page(&page);
        browser.refresh();
    }

    fn sync_sidebar(&self, location: &Location) {
        if let Some(sidebar) = self.sidebar.upgrade() {
            let row = self
                .places
                .iter()
                .position(|place| &place.location == location)
                .and_then(|index| sidebar.row_at_index(index as i32));
            sidebar.select_row(row.as_ref());
        }
    }
}

fn build(app: &adw::Application) -> (adw::ApplicationWindow, Rc<Files>) {
    let shell = ui::AppWindow::new(app, "ALPHA Files");
    shell.window.set_widget_name("alpha-files");
    let places = locations::sidebar();
    for place in &places {
        shell.add_navigation_item(&place.label.to_lowercase(), place.label, place.icon);
    }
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
    let file_menu = gtk::MenuButton::builder()
        .icon_name("document-new-symbolic")
        .tooltip_text("File actions")
        .menu_model(&file_actions::menu())
        .build();
    file_menu.set_widget_name("files-actions");
    shell.header.pack_end(&file_menu);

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
    popover.set_child(Some(&settings));
    options.set_popover(Some(&popover));
    shell.header.pack_end(&options);

    let files = Rc::new(Files {
        tabs,
        pages: RefCell::new(HashMap::new()),
        sidebar: sidebar.downgrade(),
        places,
        favorites: Rc::new(Favorites::open(
            glib::user_config_dir().join("alpha-files/favorites"),
        )),
        view,
        hidden,
        icons: gtk::Adjustment::new(ICON_SIZES[1], ICON_SIZES[0], ICON_SIZES[3], 16.0, 16.0, 0.0),
        file_ui,
    });

    let weak = Rc::downgrade(&files);
    sidebar.connect_row_activated(move |_, row| {
        if let Some(files) = weak.upgrade() {
            if let (Some(browser), Some(place)) =
                (files.active(), files.places.get(row.index() as usize))
            {
                browser.visit(place.location.clone());
            }
        }
    });
    let weak = Rc::downgrade(&files);
    files.tabs.connect_selected_page_notify(move |_| {
        if let Some(files) = weak.upgrade() {
            if let Some(browser) = files.active() {
                files.sync_sidebar(&browser.location());
            }
            file_actions::update(&files);
        }
    });
    let weak = Rc::downgrade(&files);
    files.tabs.connect_page_detached(move |_, page, _| {
        if let Some(files) = weak.upgrade() {
            files.pages.borrow_mut().remove(page);
        }
    });
    let window = shell.window.downgrade();
    files.tabs.connect_close_page(move |tabs, _| {
        if tabs.n_pages() == 1 {
            let window = window.clone();
            glib::idle_add_local_once(move || {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            });
        }
        false
    });

    let pinned = Rc::clone(&files);
    shell.window.connect_destroy(move |_| {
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
            for browser in files.pages.borrow().values() {
                browser.set_view(view.selected() == 1);
            }
        }
    });
    let weak = Rc::downgrade(&files);
    files.hidden.connect_toggled(move |hidden| {
        if let Some(files) = weak.upgrade() {
            for browser in files.pages.borrow().values() {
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
                for browser in files.pages.borrow().values() {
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
    shortcuts(app, &shell.window, &files);
    file_actions::bind(&shell.window, &files);
    files.new_tab(Location::home());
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

fn shortcuts(app: &adw::Application, window: &adw::ApplicationWindow, files: &Rc<Files>) {
    let action = |name: &str, key: &str, callback: fn(&Rc<Files>)| {
        let weak = Rc::downgrade(files);
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| {
            if let Some(files) = weak.upgrade() {
                callback(&files);
            }
        });
        window.add_action(&action);
        app.set_accels_for_action(&format!("win.{name}"), &[key]);
    };
    action("new-tab", "<Control>t", new_current_tab);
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
            browser.refresh();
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
}
