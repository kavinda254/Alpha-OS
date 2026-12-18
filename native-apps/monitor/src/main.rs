mod dashboard;
mod metrics;
mod process_control;
mod process_dialogs;
mod process_rows;
mod process_view;
mod processes;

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

const FOREGROUND: Duration = Duration::from_secs(1);
const BACKGROUND: Duration = Duration::from_secs(5);

fn main() -> glib::ExitCode {
    if !process_control::unprivileged() {
        eprintln!("Run ALPHA Monitor as your regular desktop user.");
        return glib::ExitCode::FAILURE;
    }
    let app = adw::Application::new(
        Some("org.alpha.Monitor.Native"),
        gio::ApplicationFlags::empty(),
    );
    app.connect_startup(|_| ui::install_styles(&gdk::Display::default().expect("GTK display")));
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            build(app).0.window.present();
        }
    });
    app.run()
}

fn build(app: &adw::Application) -> (AppWindow, Rc<Polling>) {
    let shell = AppWindow::new(app, "ALPHA Monitor");
    let polling = Polling::new(Dashboard::new(&shell), ProcessViews::new(&shell));
    let weak = Rc::downgrade(&polling);
    polling.processes.on_refresh(Rc::new(move || {
        if let Some(polling) = weak.upgrade() {
            polling.refresh();
        }
    }));
    let weak = Rc::downgrade(&polling);
    shell.window.connect_realize(move |window| {
        if let Some(toplevel) = window.surface().and_downcast::<gdk::Toplevel>() {
            let (polling, window) = (weak.clone(), window.downgrade());
            toplevel.connect_state_notify(move |toplevel| {
                if let (Some(polling), Some(window)) = (polling.upgrade(), window.upgrade()) {
                    polling.set_interval(interval(window.is_mapped(), toplevel.state()));
                }
            });
        }
    });
    let weak = Rc::downgrade(&polling);
    shell.window.connect_map(move |window| {
        if let Some(polling) = weak.upgrade() {
            let state = window
                .surface()
                .and_downcast::<gdk::Toplevel>()
                .map_or(gdk::ToplevelState::empty(), |surface| surface.state());
            polling.set_interval(interval(true, state));
        }
    });
    let weak = Rc::downgrade(&polling);
    shell.window.connect_unmap(move |_| {
        if let Some(polling) = weak.upgrade() {
            polling.set_interval(BACKGROUND);
        }
    });
    let active_polling = Rc::clone(&polling);
    shell.window.connect_destroy(move |_| active_polling.stop());
    (shell, polling)
}

fn interval(mapped: bool, state: gdk::ToplevelState) -> Duration {
    if mapped && !state.contains(gdk::ToplevelState::MINIMIZED) {
        FOREGROUND
    } else {
        BACKGROUND
    }
}

struct Polling {
    dashboard: Dashboard,
    processes: ProcessViews,
    worker: RefCell<Option<Sender<Request>>>,
    timer: RefCell<Option<glib::SourceId>>,
    interval: Cell<Option<Duration>>,
    pending: Cell<bool>,
}

struct Request {
    inventory: bool,
    reply: oneshot::Sender<Reading>,
}

struct Reading {
    metrics: Sample,
    processes: Option<std::io::Result<Vec<Process>>>,
}

impl Polling {
    fn new(dashboard: Dashboard, views: ProcessViews) -> Rc<Self> {
        let (worker, requests) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("alpha-monitor-sampler".into())
            .spawn(move || {
                let mut sampler = Sampler::default();
                let mut processes = ProcessSampler::default();
                for request in requests {
                    let metrics = sampler.sample();
                    let inventory = if request.inventory {
                        Some(processes.sample())
                    } else {
                        processes.reset();
                        None
                    };
                    let _ = request.reply.send(Reading {
                        metrics,
                        processes: inventory,
                    });
                }
            })
            .expect("start Linux sampler");
        Rc::new(Self {
            dashboard,
            processes: views,
            worker: RefCell::new(Some(worker)),
            timer: RefCell::new(None),
            interval: Cell::new(None),
            pending: Cell::new(false),
        })
    }

    fn set_interval(self: &Rc<Self>, interval: Duration) {
        if self.worker.borrow().is_none() || self.interval.replace(Some(interval)) == Some(interval)
        {
            return;
        }
        self.remove_timer();
        if interval == FOREGROUND {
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
                inventory: self.processes.active(),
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
                        let visible = polling.interval.get() == Some(FOREGROUND);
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
