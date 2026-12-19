mod dashboard;
mod hardware_bus;
mod metrics;
mod power;
mod preferences;
mod process_control;
mod process_dialogs;
mod process_rows;
mod process_view;
mod processes;
mod resources;
mod services;
mod startup;
mod system_pages;
mod telemetry;
mod telemetry_view;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use adw::prelude::*;
use alpha_design::{self as ui, AppWindow};
use futures_channel::oneshot;
use gtk::{gdk, gio, glib};

use dashboard::Dashboard;
use metrics::{Sample, Sampler};
use process_view::ProcessViews;
use processes::{Process, ProcessSampler};

#[cfg(test)]
const FOREGROUND: Duration = Duration::from_secs(1);
const BACKGROUND: Duration = Duration::from_secs(5);

const APP_ID: &str = "org.alpha.Monitor.Native";
const WINDOW_NAME: &str = "monitor-main";

fn main() -> glib::ExitCode {
    if !process_control::unprivileged() {
        eprintln!("Run ALPHA Monitor as your regular desktop user.");
        return glib::ExitCode::FAILURE;
    }
    // Monitor's small Cairo graphs do not benefit from a software GPU renderer.
    // Preserve a renderer explicitly chosen by the desktop session or caller.
    if std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "cairo");
        if gtk::minor_version() >= 16 {
            if std::env::var_os("GDK_DISABLE").is_none() {
                std::env::set_var("GDK_DISABLE", "gl,vulkan");
            }
        } else if std::env::var_os("GDK_DEBUG").is_none() {
            std::env::set_var("GDK_DEBUG", "gl-disable,vulkan-disable");
        }
    }
    let app = adw::Application::new(Some(APP_ID), gio::ApplicationFlags::HANDLES_COMMAND_LINE);
    app.add_main_option(
        "compact",
        glib::Char::from(b'c'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Open the compact resource monitor",
        None,
    );
    app.connect_startup(|app| {
        ui::install_styles(&gdk::Display::default().expect("GTK display"));
        let main = gio::SimpleAction::new("open-main", None);
        let weak = app.downgrade();
        main.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.activate();
            }
        });
        app.add_action(&main);
        app.set_accels_for_action("app.open-main", &[preferences::ACCEL]);
    });

    let current = RefCell::new((
        glib::WeakRef::<adw::ApplicationWindow>::new(),
        std::rc::Weak::<Polling>::new(),
    ));
    let open = Rc::new(move |app: &adw::Application, compact: bool| {
        let existing = {
            let current = current.borrow();
            current.0.upgrade().zip(current.1.upgrade())
        };
        let (window, polling) = existing.unwrap_or_else(|| {
            let (shell, polling) = build(app);
            current.replace((shell.window.downgrade(), Rc::downgrade(&polling)));
            (shell.window, polling)
        });
        if compact {
            polling.open_compact(&window);
        } else {
            window.present();
        }
    });
    let activate = Rc::clone(&open);
    app.connect_activate(move |app| activate(app, false));
    app.connect_command_line(move |app, command| {
        open(app, command.options_dict().contains("compact"));
        glib::ExitCode::SUCCESS.into()
    });
    app.run()
}

fn build(app: &adw::Application) -> (AppWindow, Rc<Polling>) {
    let shell = AppWindow::new(app, "ALPHA Monitor");
    shell.window.set_widget_name(WINDOW_NAME);
    shell.window.set_icon_name(Some(APP_ID));
    let dashboard = Dashboard::new(&shell);
    let views = ProcessViews::new(&shell);
    let power = system_pages::PowerPage::new();
    let resources = resources::Resources::new();
    shell.add_page("power", "Power", "battery-symbolic", &power.page);
    shell.add_page(
        "startup",
        "Startup",
        "system-run-symbolic",
        &system_pages::startup_page(&shell.window),
    );
    shell.add_page(
        "services",
        "Services",
        "preferences-system-symbolic",
        &system_pages::services_page(&shell.window),
    );
    shell.add_page(
        "history",
        "History",
        "document-open-recent-symbolic",
        &resources.page,
    );
    let toast = adw::ToastOverlay::new();
    if let Some(content) = shell.window.content() {
        shell.window.set_content(gtk::Widget::NONE);
        toast.set_child(Some(&content));
        shell.window.set_content(Some(&toast));
    }
    let polling = Polling::new(dashboard, views, power, resources);
    setup_menu(&shell, &polling, &toast);
    let weak = Rc::downgrade(&polling);
    polling.processes.on_refresh(Rc::new(move || {
        if let Some(polling) = weak.upgrade() {
            polling.refresh();
        }
    }));
    let weak = Rc::downgrade(&polling);
    polling.power.page.connect_map(move |_| {
        if let Some(polling) = weak.upgrade() {
            polling.refresh();
        }
    });
    let weak = Rc::downgrade(&polling);
    watch_visibility(&shell.window, move |visible| {
        if let Some(polling) = weak.upgrade() {
            polling.main_visible.set(visible);
            polling.adjust_interval();
            if visible {
                polling.refresh();
            }
        }
    });
    let weak = Rc::downgrade(&polling);
    shell.window.connect_close_request(move |window| {
        if weak
            .upgrade()
            .is_some_and(|polling| polling.compact.borrow().is_some())
        {
            window.set_visible(false);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    let active_polling = Rc::clone(&polling);
    shell.window.connect_destroy(move |_| {
        active_polling.stop();
        let compact = active_polling.compact.borrow_mut().take();
        if let Some(compact) = compact {
            if let Some(window) = compact.window.upgrade() {
                window.close();
            }
        }
    });
    (shell, polling)
}

fn watch_visibility(window: &adw::ApplicationWindow, callback: impl Fn(bool) + 'static) {
    let callback = Rc::new(callback);
    let state_changed = Rc::clone(&callback);
    window.connect_realize(move |window| {
        if let Some(toplevel) = window.surface().and_downcast::<gdk::Toplevel>() {
            let window = window.downgrade();
            let changed = Rc::clone(&state_changed);
            toplevel.connect_state_notify(move |toplevel| {
                if let Some(window) = window.upgrade() {
                    changed(
                        window.is_mapped()
                            && !toplevel.state().contains(gdk::ToplevelState::MINIMIZED),
                    );
                }
            });
        }
    });
    let mapped = Rc::clone(&callback);
    window.connect_map(move |window| {
        let minimized = window
            .surface()
            .and_downcast::<gdk::Toplevel>()
            .is_some_and(|surface| surface.state().contains(gdk::ToplevelState::MINIMIZED));
        mapped(!minimized);
    });
    window.connect_unmap(move |_| callback(false));
}

fn setup_menu(shell: &AppWindow, polling: &Rc<Polling>, toast: &adw::ToastOverlay) {
    let options = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    let menu = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Monitor options")
        .build();
    menu.set_widget_name("monitor-options");
    let popover = gtk::Popover::new();
    popover.set_child(Some(&options));
    menu.set_popover(Some(&popover));
    shell.header.pack_end(&menu);

    let compact = ui::button("Open Compact Monitor", false);
    compact.set_widget_name("monitor-open-compact");
    let main = shell.window.downgrade();
    let weak = Rc::downgrade(polling);
    compact.connect_clicked(move |_| {
        if let (Some(main), Some(polling)) = (main.upgrade(), weak.upgrade()) {
            polling.open_compact(&main);
        }
    });
    options.append(&compact);

    let label = widgets_label("Refresh interval");
    options.append(&label);
    let rate = gtk::DropDown::from_strings(&["1 second", "2 seconds", "5 seconds"]);
    rate.set_widget_name("monitor-refresh-rate");
    rate.update_property(&[gtk::accessible::Property::Label("Refresh interval")]);
    let index = preferences::PERIODS
        .iter()
        .position(|&seconds| seconds == polling.refresh_rate.get().as_secs())
        .unwrap_or(0);
    rate.set_selected(index as u32);
    let weak = Rc::downgrade(polling);
    let notice = toast.downgrade();
    rate.connect_selected_notify(move |selection| {
        if let (Some(polling), Some(&seconds)) = (
            weak.upgrade(),
            preferences::PERIODS.get(selection.selected() as usize),
        ) {
            if let Err(error) = preferences::save_rate(seconds) {
                if let Some(notice) = notice.upgrade() {
                    notice.add_toast(adw::Toast::new(&format!(
                        "Could not save refresh interval. {error}"
                    )));
                }
            }
            polling.refresh_rate.set(Duration::from_secs(seconds));
            polling.adjust_interval();
        }
    });
    options.append(&rate);

    let export = ui::button("Export Diagnostic Report", false);
    let weak = Rc::downgrade(polling);
    let parent = shell.window.downgrade();
    let notice = toast.downgrade();
    export.connect_clicked(move |_| {
        if let (Some(window), Some(polling), Some(notice)) =
            (parent.upgrade(), weak.upgrade(), notice.upgrade())
        {
            let report = polling.history.report(
                polling.refresh_rate.get(),
                polling.last_power.borrow().as_ref(),
            );
            resources::export(&window, report, notice);
        }
    });
    options.append(&export);
    let shortcut = ui::button("Enable Ctrl+Shift+Esc Globally", false);
    let notice = toast.downgrade();
    shortcut.connect_clicked(move |_| {
        let result = std::env::current_exe()
            .map_err(|error| error.to_string())
            .and_then(|path| preferences::install_shortcut(&path));
        let message = result.map_or_else(
            |error| error,
            |()| "Ctrl+Shift+Esc is enabled in GNOME".into(),
        );
        if let Some(notice) = notice.upgrade() {
            notice.add_toast(adw::Toast::new(&message));
        }
    });
    options.append(&shortcut);
    if let Some(settings) = preferences::settings("org.alpha.desktop") {
        if settings
            .settings_schema()
            .is_some_and(|schema| schema.has_key("monitor-in-island"))
        {
            let island = gtk::CheckButton::with_label("Show Monitor in ALPHA Island");
            settings
                .bind("monitor-in-island", &island, "active")
                .build();
            options.append(&island);
        }
    }
}

fn widgets_label(text: &str) -> gtk::Label {
    dashboard::label(text, "dim-label")
}

struct Compact {
    window: glib::WeakRef<adw::ApplicationWindow>,
    readings: gtk::Label,
}

struct Polling {
    dashboard: Dashboard,
    processes: ProcessViews,
    power: system_pages::PowerPage,
    history: resources::Resources,
    last_power: RefCell<Option<power::Power>>,
    compact: RefCell<Option<Compact>>,
    main_visible: Cell<bool>,
    compact_visible: Cell<bool>,
    refresh_rate: Cell<Duration>,
    worker: RefCell<Option<Sender<Request>>>,
    timer: RefCell<Option<glib::SourceId>>,
    interval: Cell<Option<Duration>>,
    pending: Cell<bool>,
}

struct Request {
    inventory: bool,
    detail: Option<telemetry::Section>,
    power: bool,
    reply: oneshot::Sender<Reading>,
}

struct Reading {
    metrics: Sample,
    processes: Option<std::io::Result<Vec<Process>>>,
    power: Option<power::Power>,
}

impl Polling {
    fn new(
        dashboard: Dashboard,
        views: ProcessViews,
        power: system_pages::PowerPage,
        history: resources::Resources,
    ) -> Rc<Self> {
        let (worker, requests) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("alpha-monitor-sampler".into())
            .spawn(move || {
                let mut sampler = Sampler::default();
                let mut processes = ProcessSampler::default();
                let mut power = power::PowerSampler::default();
                for request in requests {
                    let metrics = sampler.sample(request.detail);
                    let inventory = if request.inventory {
                        Some(processes.sample())
                    } else {
                        processes.reset();
                        None
                    };
                    let _ = request.reply.send(Reading {
                        metrics,
                        processes: inventory,
                        power: request.power.then(|| power.sample()),
                    });
                }
            })
            .expect("start Linux sampler");
        Rc::new(Self {
            dashboard,
            processes: views,
            power,
            history,
            last_power: RefCell::new(None),
            compact: RefCell::new(None),
            main_visible: Cell::new(false),
            compact_visible: Cell::new(false),
            refresh_rate: Cell::new(preferences::refresh_rate()),
            worker: RefCell::new(Some(worker)),
            timer: RefCell::new(None),
            interval: Cell::new(None),
            pending: Cell::new(false),
        })
    }

    fn adjust_interval(self: &Rc<Self>) {
        let refresh = self.refresh_rate.get();
        let interval = if self.main_visible.get() || self.compact_visible.get() {
            refresh
        } else {
            (refresh * 5).max(BACKGROUND)
        };
        self.set_interval(interval);
    }

    fn open_compact(self: &Rc<Self>, main: &adw::ApplicationWindow) {
        let previous = self
            .compact
            .borrow()
            .as_ref()
            .and_then(|compact| compact.window.upgrade());
        if let Some(window) = previous {
            window.present();
            return;
        }
        let Some(application) = main.application() else {
            return;
        };
        let window = adw::ApplicationWindow::builder()
            .application(&application)
            .title("ALPHA Monitor · Compact")
            .icon_name(APP_ID)
            .default_width(300)
            .default_height(182)
            .resizable(true)
            .build();
        window.set_widget_name("monitor-compact");
        window.add_css_class("alpha-window");
        let manager = adw::StyleManager::for_display(&gtk::prelude::WidgetExt::display(&window));
        if manager.is_dark() {
            window.add_css_class("alpha-dark");
        }
        let styled = window.downgrade();
        let handler = manager.connect_dark_notify(move |manager| {
            if let Some(window) = styled.upgrade() {
                if manager.is_dark() {
                    window.add_css_class("alpha-dark");
                } else {
                    window.remove_css_class("alpha-dark");
                }
            }
        });
        let handler = Cell::new(Some(handler));
        window.connect_destroy(move |_| {
            if let Some(handler) = handler.take() {
                manager.disconnect(handler);
            }
        });
        let layout = adw::ToolbarView::new();
        let header = ui::header_bar("ALPHA Monitor · Compact");
        let open = gtk::Button::from_icon_name("view-restore-symbolic");
        open.set_tooltip_text(Some("Open full ALPHA Monitor"));
        open.update_property(&[gtk::accessible::Property::Label("Open full ALPHA Monitor")]);
        let parent = main.downgrade();
        open.connect_clicked(move |_| {
            if let Some(main) = parent.upgrade() {
                main.present();
            }
        });
        header.pack_start(&open);
        layout.add_top_bar(&header);
        let content = dashboard::page();
        let readings = widgets_label("Reading resources…");
        readings.set_widget_name("monitor-compact-readings");
        content.append(&readings);
        layout.set_content(Some(&content));
        window.set_content(Some(&layout));
        self.compact.replace(Some(Compact {
            window: window.downgrade(),
            readings,
        }));
        let weak = Rc::downgrade(self);
        watch_visibility(&window, move |visible| {
            if let Some(polling) = weak.upgrade() {
                polling.compact_visible.set(visible);
                polling.adjust_interval();
                if visible {
                    polling.refresh();
                }
            }
        });
        let weak = Rc::downgrade(self);
        let parent = main.downgrade();
        window.connect_destroy(move |_| {
            if let Some(polling) = weak.upgrade() {
                polling.compact.borrow_mut().take();
                polling.compact_visible.set(false);
                polling.adjust_interval();
                if polling.worker.borrow().is_some() {
                    if let Some(main) = parent.upgrade() {
                        if !main.is_visible() {
                            main.destroy();
                        }
                    }
                }
            }
        });
        window.present();
    }

    fn set_interval(self: &Rc<Self>, interval: Duration) {
        if self.worker.borrow().is_none() || self.interval.replace(Some(interval)) == Some(interval)
        {
            return;
        }
        self.remove_timer();
        if self.main_visible.get() || self.compact_visible.get() {
            self.refresh();
        }
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local(interval, move || {
            let Some(polling) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            polling.refresh();
            glib::ControlFlow::Continue
        });
        self.timer.replace(Some(timer));
    }

    fn refresh(self: &Rc<Self>) {
        if self.pending.get() {
            return;
        }
        let (reply, result) = oneshot::channel();
        let worker = self.worker.borrow();
        let Some(worker) = worker.as_ref() else {
            return;
        };
        if worker
            .send(Request {
                inventory: self.main_visible.get() && self.processes.active(),
                detail: self
                    .main_visible
                    .get()
                    .then(|| self.dashboard.active_detail())
                    .flatten(),
                power: self.main_visible.get() && self.power.page.is_mapped(),
                reply,
            })
            .is_err()
        {
            return;
        }
        self.pending.set(true);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = result.await;
            if let Some(polling) = weak.upgrade() {
                polling.pending.set(false);
                if let Ok(reading) = result {
                    if polling.worker.borrow().is_some() {
                        let visible = polling.main_visible.get();
                        polling.history.record(&reading.metrics);
                        if let Some(compact) = polling.compact.borrow().as_ref() {
                            let sample = &reading.metrics;
                            let speed = |values: Option<[f64; 2]>| {
                                values.map_or_else(
                                    || dashboard::UNAVAILABLE.into(),
                                    |[a, b]| {
                                        format!("{} / {}", dashboard::rate(a), dashboard::rate(b))
                                    },
                                )
                            };
                            compact.readings.set_label(&format!(
                                "CPU {} · RAM {}\nDisk R/W {}\nNetwork ↓/↑ {}",
                                dashboard::percent(sample.cpu),
                                dashboard::percent(sample.ram.map(|ram| ram.percent())),
                                speed(sample.disk),
                                speed(sample.network),
                            ));
                        }
                        if let Some(power) = reading.power {
                            polling.power.update(&power);
                            polling.last_power.replace(Some(power));
                        }
                        polling.dashboard.update(reading.metrics, visible);
                        if let Some(processes) = reading.processes {
                            if visible {
                                polling.processes.update(processes);
                            }
                        }
                    }
                }
            }
        });
    }

    fn remove_timer(&self) {
        if let Some(source) = self.timer.take() {
            source.remove();
        }
    }

    fn stop(&self) {
        self.remove_timer();
        self.worker.take();
    }
}

impl Drop for Polling {
    fn drop(&mut self) {
        self.remove_timer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    pub(super) fn find<T: IsA<gtk::Widget>>(root: &gtk::Widget, name: &str) -> T {
        fn walk(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
            if root.widget_name() == name {
                return Some(root.clone());
            }
            let mut next = root.first_child();
            while let Some(child) = next {
                if let Some(found) = walk(&child, name) {
                    return Some(found);
                }
                next = child.next_sibling();
            }
            None
        }
        walk(root, name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .downcast::<T>()
            .expect("widget type")
    }

    pub(super) fn until(description: &str, limit: Duration, mut condition: impl FnMut() -> bool) {
        let context = glib::MainContext::default();
        let deadline = Instant::now() + limit;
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
    #[ignore = "requires Xvfb or another GTK display with a window manager"]
    fn phase_six_tools_and_compact_monitor() {
        let config = std::env::var_os("XDG_CONFIG_HOME").expect("use a temporary XDG_CONFIG_HOME");
        assert!(std::path::Path::new(&config).starts_with(std::env::temp_dir()));
        assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("memory"));
        adw::init().unwrap();
        ui::install_styles(&gdk::Display::default().unwrap());
        let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        let (shell, polling) = build(&app);
        shell.window.present();
        let root = shell.window.upcast_ref();
        let wait = Duration::from_secs(6);
        assert!(find::<gtk::ListBoxRow>(root, "power").activate());
        let power: gtk::Label = find(root, "monitor-power-readings");
        until("battery and package power readings", wait, || {
            power.label() != "Reading power telemetry…"
        });
        assert!(power.label().contains("Battery") || power.label().contains("battery"));
        if std::env::var_os("ALPHA_MONITOR_TEST_BUS").is_some() {
            assert!(polling
                .last_power
                .borrow()
                .as_ref()
                .is_some_and(|power| power.profile.as_deref() == Some("Balanced")));
        }
        if let Some(marker) = std::env::var_os("ALPHA_MONITOR_BOOST_TEST_OUT") {
            let button: gtk::Button = find(root, "monitor-open-boost");
            assert!(button.is_sensitive());
            button.emit_by_name::<()>("clicked", &[]);
            until("ALPHA Boost launcher called", wait, || {
                std::path::Path::new(&marker).is_file()
            });
        }

        assert!(find::<gtk::ListBoxRow>(root, "startup").activate());
        let startup: gtk::Label = find(root, "monitor-startup-status");
        until("startup entries loaded", wait, || {
            startup.label() != "Reading startup entries…"
        });
        let list: gtk::ListBox = find(root, "monitor-startup-list");
        if std::env::var_os("ALPHA_MONITOR_STARTUP_TEST").is_some() {
            let row = list
                .first_child()
                .and_downcast::<adw::ActionRow>()
                .expect("startup fixture row");
            assert!(row
                .subtitle()
                .is_some_and(|value| value.contains("Enabled")));
            fn disable_button(widget: &gtk::Widget) -> Option<gtk::Button> {
                if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                    if button.label().as_deref() == Some("Disable") {
                        return Some(button.clone());
                    }
                }
                let mut child = widget.first_child();
                while let Some(widget) = child {
                    if let Some(button) = disable_button(&widget) {
                        return Some(button);
                    }
                    child = widget.next_sibling();
                }
                None
            }
            disable_button(row.upcast_ref())
                .unwrap()
                .emit_by_name::<()>("clicked", &[]);
            until("startup override saved", wait, || {
                list.first_child()
                    .and_downcast::<adw::ActionRow>()
                    .and_then(|row| row.subtitle())
                    .is_some_and(|value| value.contains("Disabled"))
            });
        }
        assert!(find::<gtk::ListBoxRow>(root, "services").activate());
        let status: gtk::Label = find(root, "monitor-services-status");
        until("system service inspection replied", wait, || {
            status.label() != "Reading systemd…"
        });
        assert!(status.label().contains("services") || status.label().contains("unavailable"));
        if std::env::var_os("ALPHA_MONITOR_TEST_BUS").is_some() {
            assert_eq!(status.label(), "2 services");
            let list: gtk::ListBox = find(root, "monitor-services-list");
            let row = list
                .row_at_index(0)
                .unwrap()
                .downcast::<adw::ActionRow>()
                .unwrap();
            assert_eq!(row.title(), "alpha-fixture.service");
            row.emit_by_name::<()>("activated", &[]);
            let dialog = gtk::Window::list_toplevels()
                .into_iter()
                .find_map(|window| window.downcast::<adw::MessageDialog>().ok())
                .unwrap();
            until("systemd service properties", wait, || {
                dialog.body().contains("Main PID: 123") && dialog.body().contains("Result: success")
            });
            dialog.response("close");
            let scope: gtk::DropDown = find(root, "monitor-service-scope");
            scope.set_selected(1);
            until("user service list", wait, || status.label() == "2 services");
        }

        assert!(find::<gtk::ListBoxRow>(root, "history").activate());
        let history: gtk::DropDown = find(root, "monitor-history-range");
        history.set_selected(2);
        let report = polling
            .history
            .report(Duration::from_secs(1), polling.last_power.borrow().as_ref());
        assert!(report.contains("Unix time,CPU %,RAM %"));
        assert!(report.lines().count() > 8);

        let menu: gtk::MenuButton = find(root, "monitor-options");
        menu.popup();
        let rate: gtk::DropDown = find(root, "monitor-refresh-rate");
        rate.set_selected(1);
        assert_eq!(polling.refresh_rate.get(), Duration::from_secs(2));
        assert_eq!(preferences::refresh_rate(), Duration::from_secs(2));
        let compact: gtk::Button = find(root, "monitor-open-compact");
        compact.emit_by_name::<()>("clicked", &[]);
        let window = polling
            .compact
            .borrow()
            .as_ref()
            .unwrap()
            .window
            .upgrade()
            .unwrap();
        until("compact monitor live readings", wait, || {
            find::<gtk::Label>(window.upcast_ref(), "monitor-compact-readings")
                .label()
                .contains("Disk")
        });
        menu.popdown();
        shell.window.minimize();
        until("compact window keeps visible refresh", wait, || {
            !polling.main_visible.get() && polling.compact_visible.get()
        });
        assert_eq!(polling.interval.get(), Some(Duration::from_secs(2)));
        shell.window.close();
        assert!(!shell.window.is_visible());
        assert!(window.is_visible());
        shell.window.present();
        shell.window.minimize();
        until("main window minimizes again", wait, || {
            !polling.main_visible.get()
        });
        window.destroy();
        until(
            "background rate restored when compact monitor closes",
            wait,
            || polling.interval.get() == Some(Duration::from_secs(10)),
        );
        if preferences::settings("org.gnome.settings-daemon.plugins.media-keys").is_some() {
            let executable = std::env::current_exe().unwrap();
            preferences::install_shortcut(&executable).unwrap();
            preferences::install_shortcut(&executable).unwrap();
            let settings =
                preferences::settings("org.gnome.settings-daemon.plugins.media-keys").unwrap();
            assert_eq!(
                settings
                    .strv("custom-keybindings")
                    .iter()
                    .filter(|path| path.ends_with("/alpha-monitor/"))
                    .count(),
                1
            );
        }
        preferences::save_rate(1).unwrap();
        shell.window.destroy();
    }

    #[test]
    #[ignore = "requires Xvfb or another GTK display with a window manager"]
    fn performance_dashboard_live_hardware_pages() {
        use std::collections::HashMap;

        fn fields(widget: &gtk::Widget) -> HashMap<String, String> {
            fn walk(widget: &gtk::Widget, report: &mut HashMap<String, String>) {
                if let Some(row) = widget.downcast_ref::<adw::ActionRow>() {
                    fn value(widget: &gtk::Widget) -> Option<String> {
                        if widget.widget_name() == "monitor-telemetry-value" {
                            return widget
                                .downcast_ref::<gtk::Label>()
                                .map(|label| label.label().to_string());
                        }
                        let mut next = widget.first_child();
                        while let Some(child) = next {
                            if let Some(text) = value(&child) {
                                return Some(text);
                            }
                            next = child.next_sibling();
                        }
                        None
                    }
                    if let Some(text) = value(widget) {
                        report.insert(row.title().to_string(), text);
                    }
                }
                let mut next = widget.first_child();
                while let Some(child) = next {
                    walk(&child, report);
                    next = child.next_sibling();
                }
            }
            let mut report = HashMap::new();
            walk(widget, &mut report);
            report
        }

        adw::init().unwrap();
        ui::install_styles(&gdk::Display::default().unwrap());
        let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        let (shell, polling) = build(&app);
        shell.window.present();
        let root = shell.window.upcast_ref();
        let wait = Duration::from_secs(6);
        until("performance dashboard starts sampling", wait, || {
            polling.dashboard.sample_times().len() >= 2
        });

        let show = |page: &str, detail: &str| {
            if shell.is_compact() {
                find::<gtk::ToggleButton>(root, "navigation-toggle").set_active(true);
            }
            assert!(find::<gtk::ListBoxRow>(root, page).activate());
            let pane: gtk::Box = find(root, &format!("monitor-{detail}-detail"));
            until(detail, wait, || !fields(pane.upcast_ref()).is_empty());
            assert!(pane.is_mapped());
            pane
        };

        let cpu = show("cpu", "cpu");
        let reported = fields(cpu.upcast_ref());
        assert!(reported.contains_key("Model"));
        assert!(reported.contains_key("Reported clock"));
        assert!(reported.contains_key("CPU temperature"));
        let cpu_selector: gtk::DropDown = find(root, "monitor-core-selector");
        until("per-core history choices", wait, || {
            cpu_selector
                .model()
                .is_some_and(|model| model.n_items() > 0)
        });
        let core_model = cpu_selector.model().unwrap();
        assert!(find::<gtk::FlowBox>(root, "monitor-logical-cpus")
            .first_child()
            .is_some());
        let cpu_chart: gtk::DrawingArea = find(root, "monitor-core-history");
        assert!(cpu_chart.is_mapped());
        cpu_selector.set_selected(core_model.n_items() - 1);

        shell.window.set_default_size(440, 700);
        until("performance pages in compact layout", wait, || {
            shell.is_compact()
        });
        let memory = show("ram", "memory");
        let reported = fields(memory.upcast_ref());
        assert_ne!(reported["Total RAM"], "Unavailable");
        assert_ne!(reported["Available RAM"], "Unavailable");
        assert_ne!(reported["Page cache"], "Unavailable");
        assert!(reported.contains_key("Swap used / total"));
        assert!(reported.contains_key("Some tasks stalled"));
        assert!(reported.contains_key("All non-idle tasks stalled"));

        let gpu = show("gpu", "gpu");
        let reported = fields(gpu.upcast_ref());
        assert!(reported.contains_key("Kernel driver") || reported.contains_key("Status"));
        if reported.contains_key("Kernel driver") {
            assert!(reported.contains_key("GPU model"));
            assert!(reported.contains_key("GPU temperature"));
            assert!(reported.contains_key("Video memory total"));
        }

        let storage = show("disk", "storage");
        let reported = fields(storage.upcast_ref());
        assert!(reported.contains_key("Device type") || reported.contains_key("Status"));
        if reported.contains_key("Device type") {
            assert!(reported.contains_key("Capacity"));
            assert!(reported.contains_key("Drive health"));
            assert!(reported.contains_key("Read") && reported.contains_key("Write"));
        }

        let network = show("network", "network");
        let reported = fields(network.upcast_ref());
        assert!(reported.contains_key("Interface type") || reported.contains_key("Status"));
        if reported.contains_key("Interface type") {
            assert!(reported.contains_key("Download") && reported.contains_key("Upload"));
            let selector: gtk::DropDown = find(root, "monitor-interface-selector");
            until("live network history choices", wait, || {
                selector.model().is_some_and(|model| model.n_items() > 0)
            });
            assert!(find::<gtk::DrawingArea>(root, "monitor-interface-history").is_mapped());
        }
        shell.window.close();
    }

    #[test]
    #[ignore = "requires Xvfb or another GTK display with a window manager"]
    fn live_monitor_navigation_and_controls() {
        adw::init().expect("GTK and Libadwaita initialize");
        ui::install_styles(&gdk::Display::default().expect("test display"));
        let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        let (shell, polling) = build(&app);
        shell.window.present();
        let wait = Duration::from_secs(3);
        until("live CPU and RAM graphs", wait, || {
            polling.dashboard.sample_times().len() >= 2
        });
        let root = shell.window.upcast_ref();
        assert_eq!(shell.visible_page().as_deref(), Some("overview"));
        assert!(!shell.is_compact());
        for metric in ["cpu", "ram", "disk", "network"] {
            let area: gtk::DrawingArea = find(root, &format!("monitor-{metric}-graph"));
            assert!(area.is_mapped());
            assert!(area.width() > 50);
            let value: gtk::Label = find(root, &format!("monitor-{metric}-value"));
            let value = value.label();
            match metric {
                "cpu" | "ram" => {
                    assert!((0.0..=100.0)
                        .contains(&value.trim_end_matches('%').parse::<f64>().unwrap()))
                }
                _ => assert!(value.ends_with("/s") || value == "Unavailable"),
            }
        }
        let processes: gtk::Label = find(root, "monitor-processes");
        assert!(processes.label().parse::<usize>().unwrap() > 0);
        let uptime: gtk::Label = find(root, "monitor-uptime");
        assert!(uptime.label().contains(':'));
        let disk: gtk::ListBoxRow = find(root, "disk");
        assert!(disk.activate());
        assert_eq!(shell.visible_page().as_deref(), Some("disk"));
        shell.window.set_default_size(440, 700);
        until("compact sidebar", wait, || shell.is_compact());
        let navigation: gtk::ToggleButton = find(root, "navigation-toggle");
        navigation.set_active(true);
        let overview: gtk::ListBoxRow = find(root, "overview");
        assert!(overview.activate());
        assert!(!navigation.is_active());
        assert_eq!(shell.visible_page().as_deref(), Some("overview"));

        shell.window.minimize();
        until("minimized background interval", wait, || {
            polling.interval.get() == Some(BACKGROUND)
        });
        until("foreground measurement to finish", wait, || {
            !polling.pending.get()
        });
        let before = polling.dashboard.sample_times();
        let minimized_at = Instant::now();
        until("background sample", BACKGROUND + wait, || {
            polling.dashboard.sample_times().len() > before.len()
        });
        assert!(minimized_at.elapsed() >= BACKGROUND - Duration::from_millis(500));
        let samples = polling.dashboard.sample_times().len();
        shell.window.present();
        until("restored foreground interval", wait, || {
            polling.interval.get() == Some(FOREGROUND)
        });
        until("immediate sample after restore", wait, || {
            polling.dashboard.sample_times().len() > samples
        });
        polling.processes.test_live_views(root, &shell.window);
        shell.window.close();
    }
}
