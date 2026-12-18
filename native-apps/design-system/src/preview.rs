use std::time::Duration;

use adw::prelude::*;
use alpha_design::{self as ui, Accent, AppWindow, Status};
use gtk::{gdk, gio, glib};

fn main() -> glib::ExitCode {
    let app = adw::Application::new(
        Some("org.alpha.DesignPreview"),
        gio::ApplicationFlags::empty(),
    );
    app.connect_startup(|_| ui::install_styles(&gdk::Display::default().expect("GTK display")));
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            build(app).window.present();
        }
    });
    app.run()
}

fn build(app: &adw::Application) -> AppWindow {
    let shell = AppWindow::new(app, "ALPHA Design System");
    let content = page();
    let intro = gtk::Box::new(gtk::Orientation::Vertical, 8);
    intro.add_css_class("alpha-intro");
    intro.append(&label("Native app components", "title-1"));
    intro.append(&label(
        "Search the catalog, run a progress demo, or adjust appearance from the sidebar.",
        "dim-label",
    ));
    content.append(&intro);

    let columns = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    columns.set_homogeneous(true);
    columns.set_widget_name("component-columns");
    columns.append(&catalog());
    columns.append(&progress_demo());
    content.append(&columns);
    shell.stack_on_compact(&columns);
    shell.add_page(
        "components",
        "Components",
        "view-grid-symbolic",
        &scrolled(&content),
    );
    shell.add_page(
        "appearance",
        "Appearance",
        "preferences-desktop-appearance-symbolic",
        &scrolled(&appearance(&shell)),
    );
    shell
}

fn page() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(16)
        .margin_start(20)
        .margin_end(20)
        .margin_top(20)
        .margin_bottom(20)
        .build()
}

fn scrolled(content: &gtk::Box) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder()
        .maximum_size(980)
        .child(content)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .build()
}

fn label(text: &str, style: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .build();
    label.add_css_class(style);
    label
}

fn catalog() -> gtk::Box {
    let card = ui::card("Component catalog");
    let search = ui::search_field("Search components");
    search.set_widget_name("catalog-search");
    card.append(&search);

    let entries = [
        ("Application window", "Layout", Status::Neutral),
        ("Navigation sidebar", "Adaptive", Status::Active),
        ("Header bar", "Layout", Status::Neutral),
        ("Search field", "Input", Status::Active),
        ("Status badge", "Feedback", Status::Success),
    ];
    let rows: Vec<_> = entries
        .into_iter()
        .map(|(name, category, status)| {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let name_label = label(name, "body");
            name_label.set_hexpand(true);
            row.append(&name_label);
            row.append(&ui::status_badge(category, status));
            card.append(&row);
            (name.to_lowercase(), row)
        })
        .collect();
    let result = label("5 components", "dim-label");
    result.set_widget_name("catalog-results");
    card.append(&result);
    search.connect_search_changed(move |search| {
        let query = search.text().trim().to_lowercase();
        let mut count = 0;
        for (name, row) in &rows {
            let matches = name.contains(&query);
            row.set_visible(matches);
            count += usize::from(matches);
        }
        result.set_label(&match count {
            0 => "No matching components".into(),
            1 => "1 component".into(),
            count => format!("{count} components"),
        });
    });
    card
}

fn progress_demo() -> gtk::Box {
    let card = ui::card("Progress and status");
    let state = ui::status_badge("Ready", Status::Neutral);
    state.set_widget_name("progress-status");
    state.set_halign(gtk::Align::Start);
    card.append(&state);
    let progress = ui::progress_indicator("Demo progress");
    progress.set_widget_name("demo-progress");
    card.append(&progress);

    let start = ui::button("_Run demo", true);
    start.set_widget_name("run-demo");
    start.set_halign(gtk::Align::Start);
    card.append(&start);
    let weak_progress = progress.downgrade();
    let weak_state = state.downgrade();
    start.connect_clicked(move |start| {
        let (Some(progress), Some(state)) = (weak_progress.upgrade(), weak_state.upgrade()) else {
            return;
        };
        start.set_sensitive(false);
        progress.set_fraction(0.0);
        ui::update_badge(&state, "Running", Status::Active);
        let weak_start = start.downgrade();
        let weak_progress = progress.downgrade();
        let weak_state = state.downgrade();
        let mut step = 0;
        glib::timeout_add_local(Duration::from_millis(90), move || {
            let (Some(start), Some(progress), Some(state)) = (
                weak_start.upgrade(),
                weak_progress.upgrade(),
                weak_state.upgrade(),
            ) else {
                return glib::ControlFlow::Break;
            };
            step += 1;
            progress.set_fraction(f64::from(step) / 10.0);
            if step < 10 {
                return glib::ControlFlow::Continue;
            }
            ui::update_badge(&state, "Complete", Status::Success);
            start.set_sensitive(true);
            glib::ControlFlow::Break
        });
    });

    let details = ui::switch_row("Show details");
    details.set_widget_name("details-switch");
    let settings = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    settings.append(&details);
    card.append(&settings);
    let reveal = ui::revealer(&label(
        "The demo advances for one second without reading or writing any files.",
        "dim-label",
    ));
    reveal.set_widget_name("demo-details");
    details
        .bind_property("active", &reveal, "reveal-child")
        .sync_create()
        .build();
    card.append(&reveal);
    card
}

fn appearance(shell: &AppWindow) -> gtk::Box {
    let page = page();
    let card = ui::card("Appearance");
    let settings = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let schemes = [
        adw::ColorScheme::Default,
        adw::ColorScheme::ForceLight,
        adw::ColorScheme::ForceDark,
    ];
    let theme = adw::ComboRow::builder()
        .title("Theme")
        .model(&gtk::StringList::new(&["System", "Light", "Dark"]))
        .build();
    theme.set_widget_name("theme-choice");
    let display = WidgetExt::display(&shell.window);
    let theme_display = display.clone();
    theme.connect_selected_notify(move |row| {
        if let Some(scheme) = schemes.get(row.selected() as usize) {
            ui::set_theme(&theme_display, *scheme);
        }
    });
    settings.append(&theme);

    let accents = [Accent::Royal, Accent::Electric, Accent::Cyan];
    let accent = adw::ComboRow::builder()
        .title("Accent")
        .model(&gtk::StringList::new(&[
            "Royal Blue",
            "Electric Blue",
            "Cyan",
        ]))
        .selected(1)
        .build();
    accent.set_widget_name("accent-choice");
    let weak_window = shell.window.downgrade();
    accent.connect_selected_notify(move |row| {
        if let (Some(window), Some(accent)) =
            (weak_window.upgrade(), accents.get(row.selected() as usize))
        {
            ui::set_accent(&window, *accent);
        }
    });
    settings.append(&accent);

    let motion = ui::switch_row("Reduce motion");
    motion.set_subtitle(
        "Turn off animations for this preview. When off, follow the desktop setting.",
    );
    motion.set_widget_name("motion-switch");
    motion.connect_active_notify(move |row| ui::set_reduced_motion(&display, row.is_active()));
    settings.append(&motion);
    card.append(&settings);
    page.append(&card);
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn find<T: IsA<gtk::Widget>>(root: &gtk::Widget, name: &str) -> T {
        fn walk(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
            if root.widget_name() == name {
                return Some(root.clone());
            }
            let mut child = root.first_child();
            while let Some(widget) = child {
                if let Some(found) = walk(&widget, name) {
                    return Some(found);
                }
                child = widget.next_sibling();
            }
            None
        }
        walk(root, name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .downcast::<T>()
            .expect("widget type")
    }

    fn until(description: &str, condition: impl Fn() -> bool) {
        let context = glib::MainContext::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {description}"
            );
            while context.pending() {
                context.iteration(false);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn standalone_preview_interactions() {
        adw::init().expect("GTK and Libadwaita initialize");
        let display = gdk::Display::default().expect("test display");
        ui::install_styles(&display);
        let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        let shell = build(&app);
        let root = shell.window.upcast_ref();
        shell.window.present();
        until("wide layout", || shell.window.width() >= 1000);
        let columns: gtk::Box = find(root, "component-columns");
        assert!(!shell.is_compact());
        assert_eq!(columns.orientation(), gtk::Orientation::Horizontal);
        assert_eq!(shell.visible_page().as_deref(), Some("components"));

        let search: gtk::SearchEntry = find(root, "catalog-search");
        let results: gtk::Label = find(root, "catalog-results");
        for (query, expected) in [
            (" STATUS ", "1 component"),
            ("missing", "No matching components"),
            ("", "5 components"),
        ] {
            search.set_text(query);
            until(expected, || results.label() == expected);
        }
        let start: gtk::Button = find(root, "run-demo");
        let progress: gtk::ProgressBar = find(root, "demo-progress");
        let badge: gtk::Label = find(root, "progress-status");
        start.emit_clicked();
        assert!(!start.is_sensitive());
        assert_eq!(badge.label(), "Running");
        until("demo completion", || start.is_sensitive());
        assert_eq!(progress.fraction(), 1.0);
        assert_eq!(badge.label(), "Complete");

        let appearance: gtk::ListBoxRow = find(root, "appearance");
        assert!(appearance.activate());
        assert_eq!(shell.visible_page().as_deref(), Some("appearance"));
        let theme: adw::ComboRow = find(root, "theme-choice");
        theme.set_selected(2);
        assert!(shell.window.has_css_class("alpha-dark"));
        theme.set_selected(1);
        assert!(!shell.window.has_css_class("alpha-dark"));
        theme.set_selected(0);
        assert_eq!(
            adw::StyleManager::for_display(&display).color_scheme(),
            adw::ColorScheme::Default
        );
        let accent: adw::ComboRow = find(root, "accent-choice");
        for (index, class) in [(0, "alpha-royal"), (1, "alpha-electric"), (2, "alpha-cyan")] {
            accent.set_selected(index);
            assert!(shell.window.has_css_class(class));
        }
        assert!(!shell.window.has_css_class("alpha-electric"));
        let motion: adw::SwitchRow = find(root, "motion-switch");
        let settings = gtk::Settings::for_display(&display);
        let desktop_motion = settings.is_gtk_enable_animations();
        motion.set_active(true);
        assert!(!settings.is_gtk_enable_animations());

        let components: gtk::ListBoxRow = find(root, "components");
        assert!(components.activate());
        let details: adw::SwitchRow = find(root, "details-switch");
        let reveal: gtk::Revealer = find(root, "demo-details");
        details.set_active(true);
        assert!(reveal.is_child_revealed());
        motion.set_active(false);
        assert_eq!(settings.is_gtk_enable_animations(), desktop_motion);
        details.set_active(false);
        until("details close", || !reveal.is_child_revealed());

        shell.window.set_default_size(420, 640);
        until("compact layout", || {
            shell.is_compact() && columns.orientation() == gtk::Orientation::Vertical
        });
        let navigation: gtk::ToggleButton = find(root, "navigation-toggle");
        assert!(!navigation.is_active());
        navigation.set_active(true);
        assert!(appearance.activate());
        assert!(!navigation.is_active());
        assert_eq!(shell.visible_page().as_deref(), Some("appearance"));
        shell.window.close();
    }
}
