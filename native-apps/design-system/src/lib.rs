//! Shared GTK4 and Libadwaita components for ALPHA native applications.

use adw::prelude::*;
use gtk::{gdk, glib};

#[derive(Clone, Copy)]
pub enum Accent {
    Royal,
    Electric,
    Cyan,
}

impl Accent {
    fn class(self) -> &'static str {
        match self {
            Self::Royal => "alpha-royal",
            Self::Electric => "alpha-electric",
            Self::Cyan => "alpha-cyan",
        }
    }
}

/// Install once on application startup for each display in use.
pub fn install_styles(display: &gdk::Display) {
    let css = gtk::CssProvider::new();
    css.load_from_string(include_str!("alpha.css"));
    gtk::style_context_add_provider_for_display(
        display,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Choose the application-wide color scheme, including the system default.
pub fn set_theme(display: &gdk::Display, scheme: adw::ColorScheme) {
    adw::StyleManager::for_display(display).set_color_scheme(scheme);
}

/// Force reduced motion, or restore the desktop's animation preference.
pub fn set_reduced_motion(display: &gdk::Display, reduce: bool) {
    let settings = gtk::Settings::for_display(display);
    if reduce {
        settings.set_gtk_enable_animations(false);
    } else {
        settings.reset_property("gtk-enable-animations");
    }
}

pub struct AppWindow {
    pub window: adw::ApplicationWindow,
    pub header: adw::HeaderBar,
    split: adw::OverlaySplitView,
    compact: adw::Breakpoint,
    sidebar: gtk::ListBox,
    pages: gtk::Stack,
}

impl AppWindow {
    pub fn new(app: &adw::Application, title: &str) -> Self {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(title)
            .default_width(1040)
            .default_height(720)
            .width_request(360)
            .height_request(360)
            .build();
        window.add_css_class("alpha-window");
        let manager = adw::StyleManager::for_display(&WidgetExt::display(&window));
        sync_dark(&manager, &window);
        let weak_window = window.downgrade();
        let dark_handler = manager.connect_dark_notify(move |manager| {
            if let Some(window) = weak_window.upgrade() {
                sync_dark(manager, &window);
            }
        });
        let handler = std::cell::Cell::new(Some(dark_handler));
        window.connect_destroy(move |_| {
            if let Some(handler) = handler.take() {
                manager.disconnect(handler);
            }
        });

        let sidebar = gtk::ListBox::new();
        sidebar.add_css_class("alpha-navigation");
        sidebar.set_selection_mode(gtk::SelectionMode::Browse);
        let sidebar_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&sidebar)
            .vexpand(true)
            .build();
        let sidebar_header = adw::HeaderBar::new();
        sidebar_header.set_show_start_title_buttons(false);
        sidebar_header.set_show_end_title_buttons(false);
        let brand = gtk::Label::new(Some("ALPHA"));
        brand.add_css_class("alpha-wordmark");
        sidebar_header.set_title_widget(Some(&brand));
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_css_class("alpha-sidebar");
        sidebar_view.add_top_bar(&sidebar_header);
        sidebar_view.set_content(Some(&sidebar_scroll));

        let header = header_bar(title);
        let pages = gtk::Stack::new();
        pages.set_hhomogeneous(false);
        pages.set_vhomogeneous(false);
        pages.set_transition_type(gtk::StackTransitionType::Crossfade);
        pages.set_transition_duration(140);
        let main = adw::ToolbarView::new();
        main.add_top_bar(&header);
        main.set_content(Some(&pages));

        let split = adw::OverlaySplitView::builder()
            .content(&main)
            .sidebar(&sidebar_view)
            .min_sidebar_width(190.0)
            .max_sidebar_width(220.0)
            .build();
        let toggle = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text("Toggle navigation")
            .build();
        toggle.set_widget_name("navigation-toggle");
        toggle.update_property(&[gtk::accessible::Property::Label("Toggle navigation")]);
        split
            .bind_property("show-sidebar", &toggle, "active")
            .bidirectional()
            .sync_create()
            .build();
        header.pack_start(&toggle);
        window.set_content(Some(&split));
        let compact = adw::Breakpoint::new(
            adw::BreakpointCondition::parse("max-width: 800sp")
                .expect("valid breakpoint condition"),
        );
        compact.add_setter(&split, "collapsed", &true.to_value());
        window.add_breakpoint(compact.clone());

        let weak_split = split.downgrade();
        let weak_pages = pages.downgrade();
        sidebar.connect_row_activated(move |sidebar, row| {
            sidebar.select_row(Some(row));
            if let Some(pages) = weak_pages.upgrade() {
                if let Some(page) = pages.child_by_name(&row.widget_name()) {
                    pages.set_visible_child(&page);
                }
            }
            if let Some(split) = weak_split.upgrade() {
                if split.is_collapsed() {
                    split.set_show_sidebar(false);
                }
            }
        });

        set_accent(&window, Accent::Electric);
        Self {
            window,
            header,
            split,
            compact,
            sidebar,
            pages,
        }
    }

    /// Add a page with a stable, unique name used by the navigation sidebar.
    pub fn add_page(
        &self,
        name: &str,
        title: &str,
        icon: &str,
        child: &impl IsA<gtk::Widget>,
    ) -> gtk::ListBoxRow {
        self.pages.add_named(child, Some(name));
        self.add_navigation_item(name, title, icon)
    }

    /// Use a single content area with navigation controlled by the application.
    pub fn set_navigation_content(&self, child: &impl IsA<gtk::Widget>) {
        self.pages.add_child(child);
    }

    /// Access the sidebar selection and activation signals for custom navigation.
    pub fn navigation(&self) -> &gtk::ListBox {
        &self.sidebar
    }

    /// Add a sidebar location whose activation is handled by the application.
    pub fn add_navigation_item(&self, name: &str, title: &str, icon: &str) -> gtk::ListBoxRow {
        let contents = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        contents.append(&gtk::Image::from_icon_name(icon));
        let label = gtk::Label::new(Some(title));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        contents.append(&label);
        let row = gtk::ListBoxRow::builder().child(&contents).build();
        row.set_widget_name(name);
        self.sidebar.append(&row);
        if self.sidebar.selected_row().is_none() {
            self.sidebar.select_row(Some(&row));
        }
        row
    }

    /// Stack a horizontal group on smaller windows.
    pub fn stack_on_compact(&self, group: &gtk::Box) {
        self.compact
            .add_setter(group, "orientation", &gtk::Orientation::Vertical.to_value());
        self.compact
            .add_setter(group, "homogeneous", &false.to_value());
    }

    pub fn is_compact(&self) -> bool {
        self.split.is_collapsed()
    }

    pub fn visible_page(&self) -> Option<glib::GString> {
        self.pages.visible_child_name()
    }
}

pub fn set_accent(window: &adw::ApplicationWindow, accent: Accent) {
    for option in [Accent::Royal, Accent::Electric, Accent::Cyan] {
        window.remove_css_class(option.class());
    }
    window.add_css_class(accent.class());
}

fn sync_dark(manager: &adw::StyleManager, window: &adw::ApplicationWindow) {
    if manager.is_dark() {
        window.add_css_class("alpha-dark");
    } else {
        window.remove_css_class("alpha-dark");
    }
}

pub fn header_bar(title: &str) -> adw::HeaderBar {
    let header = adw::HeaderBar::new();
    header.add_css_class("alpha-header");
    header.set_title_widget(Some(&adw::WindowTitle::new(title, "")));
    header
}

pub fn card(title: &str) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
    card.add_css_class("alpha-card");
    let heading = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .wrap(true)
        .build();
    heading.add_css_class("title-3");
    card.append(&heading);
    card
}

pub fn button(label: &str, primary: bool) -> gtk::Button {
    let button = gtk::Button::with_mnemonic(label);
    button.add_css_class("alpha-button");
    if primary {
        button.add_css_class("suggested-action");
    }
    button
}

pub fn switch_row(title: &str) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).build();
    row.add_css_class("alpha-switch");
    row
}

pub fn search_field(placeholder: &str) -> gtk::SearchEntry {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(placeholder)
        .build();
    search.update_property(&[gtk::accessible::Property::Label(placeholder)]);
    search.add_css_class("alpha-search");
    search
}

pub fn progress_indicator(label: &str) -> gtk::ProgressBar {
    let progress = gtk::ProgressBar::builder().show_text(true).build();
    progress.update_property(&[gtk::accessible::Property::Label(label)]);
    progress.add_css_class("alpha-progress");
    progress
}

#[derive(Clone, Copy)]
pub enum Status {
    Neutral,
    Active,
    Success,
    Warning,
    Error,
}

pub fn status_badge(label: &str, status: Status) -> gtk::Label {
    let badge = gtk::Label::new(Some(label));
    badge.add_css_class("alpha-badge");
    update_badge(&badge, label, status);
    badge
}

pub fn update_badge(badge: &gtk::Label, label: &str, status: Status) {
    for class in [
        "alpha-neutral",
        "alpha-active",
        "alpha-success",
        "alpha-warning",
        "alpha-error",
    ] {
        badge.remove_css_class(class);
    }
    let class = match status {
        Status::Neutral => "alpha-neutral",
        Status::Active => "alpha-active",
        Status::Success => "alpha-success",
        Status::Warning => "alpha-warning",
        Status::Error => "alpha-error",
    };
    badge.add_css_class(class);
    badge.set_label(label);
}

/// Reveal optional content using GTK's built-in animation preference.
pub fn revealer(child: &impl IsA<gtk::Widget>) -> gtk::Revealer {
    gtk::Revealer::builder()
        .child(child)
        .transition_type(gtk::RevealerTransitionType::SlideDown)
        .transition_duration(150)
        .build()
}
