use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gio, glib};

use crate::operations::{
    streaming::{self, Control, Progress},
    Conflict, Item, Report, Transfer,
};

const PARALLEL: usize = 2;
const HISTORY: usize = 12;
const UPDATE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Queued,
    Active,
    Finished,
}

pub struct Request {
    pub items: Vec<Item>,
    pub destination: gio::File,
    pub kind: Transfer,
    pub conflict: Conflict,
}

type Finished = Box<dyn FnOnce(&Report)>;

struct Job {
    control: Arc<Control>,
    phase: Cell<Phase>,
    pending: RefCell<Option<(Request, Finished)>>,
    destination_id: RefCell<Option<Result<glib::GString, String>>>,
    row: Row,
}

pub struct Manager {
    menu: gtk::MenuButton,
    badge: gtk::Label,
    rows: gtk::Box,
    empty: gtk::Label,
    clear: gtk::Button,
    jobs: RefCell<Vec<Rc<Job>>>,
    timer: RefCell<Option<glib::SourceId>>,
    changed: RefCell<Option<Box<dyn Fn()>>>,
}

impl Manager {
    pub fn new() -> Rc<Self> {
        let menu = gtk::MenuButton::builder().tooltip_text("Transfers").build();
        menu.set_widget_name("files-transfers");
        menu.update_property(&[gtk::accessible::Property::Label("Transfers")]);
        let icon = gtk::Image::from_icon_name("folder-download-symbolic");
        let badge = gtk::Label::new(None);
        badge.add_css_class("numeric");
        badge.set_visible(false);
        let icon_and_count = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        icon_and_count.append(&icon);
        icon_and_count.append(&badge);
        menu.set_child(Some(&icon_and_count));

        let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
        panel.add_css_class("files-transfer-panel");
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let title = gtk::Label::builder()
            .label("Transfers")
            .xalign(0.0)
            .hexpand(true)
            .build();
        title.add_css_class("title-3");
        header.append(&title);
        let clear = gtk::Button::with_label("Clear Finished");
        clear.add_css_class("flat");
        clear.set_visible(false);
        header.append(&clear);
        panel.append(&header);

        let empty = gtk::Label::builder()
            .label("No transfers")
            .xalign(0.0)
            .build();
        empty.add_css_class("dim-label");
        panel.append(&empty);
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_width(300)
            .max_content_height(410)
            .propagate_natural_height(true)
            .child(&rows)
            .build();
        panel.append(&scroll);
        let popover = gtk::Popover::builder().child(&panel).build();
        menu.set_popover(Some(&popover));

        let manager = Rc::new(Self {
            menu,
            badge,
            rows,
            empty,
            clear,
            jobs: RefCell::new(Vec::new()),
            timer: RefCell::new(None),
            changed: RefCell::new(None),
        });
        let weak = Rc::downgrade(&manager);
        manager.clear.connect_clicked(move |_| {
            if let Some(manager) = weak.upgrade() {
                manager.prune(0);
                manager.refresh();
            }
        });
        manager
    }

    pub fn button(&self) -> &gtk::MenuButton {
        &self.menu
    }

    pub fn show(&self) {
        self.menu.popup();
    }

    pub fn connect_changed(&self, changed: impl Fn() + 'static) {
        self.changed.replace(Some(Box::new(changed)));
    }

    pub fn counts(&self) -> (u32, u32) {
        self.jobs
            .borrow()
            .iter()
            .fold((0, 0), |(active, queued), job| match job.phase.get() {
                Phase::Queued => (active, queued + 1),
                Phase::Active => (active + 1, queued),
                Phase::Finished => (active, queued),
            })
    }

    pub fn busy(&self) -> bool {
        self.counts() != (0, 0)
    }

    pub fn enqueue(self: &Rc<Self>, request: Request, finished: impl FnOnce(&Report) + 'static) {
        let row = Row::new(&request);
        let destination = request.destination.clone();
        let job = Rc::new(Job {
            control: Control::new(),
            phase: Cell::new(Phase::Queued),
            pending: RefCell::new(Some((request, Box::new(finished)))),
            destination_id: RefCell::new(None),
            row,
        });
        let control = Arc::clone(&job.control);
        job.row
            .pause
            .connect_clicked(move |_| control.toggle_pause());
        let control = Arc::clone(&job.control);
        job.row
            .skip
            .connect_clicked(move |_| control.resolve(Conflict::Skip));
        let control = Arc::clone(&job.control);
        job.row
            .keep
            .connect_clicked(move |_| control.resolve(Conflict::KeepBoth));
        let weak = Rc::downgrade(self);
        let next = Rc::downgrade(&job);
        job.row.cancel.connect_clicked(move |_| {
            if let (Some(manager), Some(job)) = (weak.upgrade(), next.upgrade()) {
                manager.cancel(&job);
                manager.pump();
            }
        });
        self.rows.append(&job.row.root);
        let next = Rc::downgrade(&job);
        let control = Arc::clone(&job.control);
        self.jobs.borrow_mut().push(job);
        self.pump();
        let weak = Rc::downgrade(self);
        destination.query_info_async(
            "id::file,standard::type",
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
            Some(control.cancellable()),
            move |result| {
                let identity = result.map_err(|error| error.to_string()).and_then(|info| {
                    if info.file_type() != gio::FileType::Directory {
                        return Err("Choose a destination folder.".into());
                    }
                    info.attribute_string("id::file")
                        .ok_or("Could not identify the destination folder.".into())
                });
                if let (Some(manager), Some(job)) = (weak.upgrade(), next.upgrade()) {
                    if job.phase.get() == Phase::Queued {
                        job.destination_id.replace(Some(identity));
                        manager.pump();
                    }
                }
            },
        );
    }

    pub fn cancel_all(&self) {
        let jobs = self.jobs.borrow().clone();
        for job in jobs {
            self.cancel(&job);
        }
        self.refresh();
    }

    fn cancel(&self, job: &Job) {
        match job.phase.get() {
            Phase::Queued => {
                if let Some((_, callback)) = job.pending.take() {
                    let report = Report {
                        cancelled: true,
                        ..Report::default()
                    };
                    job.row.finish(&job.control.progress(), &report);
                    job.phase.set(Phase::Finished);
                    job.control.cancel();
                    callback(&report);
                }
            }
            Phase::Active => job.control.cancel(),
            Phase::Finished => {}
        }
    }

    fn pump(self: &Rc<Self>) {
        loop {
            if self.counts().0 as usize >= PARALLEL {
                break;
            }
            let job = self
                .jobs
                .borrow()
                .iter()
                .find(|job| job.phase.get() == Phase::Queued)
                .cloned();
            let Some(job) = job else { break };
            let Some(identity) = job.destination_id.take() else {
                break;
            };
            let (request, done) = job.pending.take().expect("queued transfer");
            let identity = match identity {
                Ok(identity) => identity,
                Err(err) => {
                    let mut report = Report::default();
                    report.record(request.destination.parse_name(), Err(err));
                    job.row.finish(&job.control.progress(), &report);
                    job.phase.set(Phase::Finished);
                    self.prune(HISTORY);
                    done(&report);
                    continue;
                }
            };
            job.phase.set(Phase::Active);
            let weak = Rc::downgrade(self);
            let control = Arc::clone(&job.control);
            glib::MainContext::default().spawn_local(async move {
                let result = gio::spawn_blocking(move || {
                    streaming::run_at(
                        &request.items,
                        &request.destination,
                        request.kind,
                        request.conflict,
                        &control,
                        Some(identity.as_str()),
                    )
                })
                .await;
                let report = result.unwrap_or_else(|_| {
                    let mut report = Report::default();
                    report.record("Transfer", Err("The worker stopped unexpectedly.".into()));
                    report
                });
                job.row.finish(&job.control.progress(), &report);
                job.phase.set(Phase::Finished);
                if let Some(manager) = weak.upgrade() {
                    manager.prune(HISTORY);
                    manager.pump();
                    done(&report);
                }
            });
        }
        self.refresh();
        if self.busy() && self.timer.borrow().is_none() {
            let weak: Weak<Self> = Rc::downgrade(self);
            let timer = glib::timeout_add_local(UPDATE, move || {
                let Some(manager) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                manager.draw_rows();
                if manager.busy() {
                    glib::ControlFlow::Continue
                } else {
                    manager.timer.take();
                    glib::ControlFlow::Break
                }
            });
            self.timer.replace(Some(timer));
        }
    }

    fn draw_rows(&self) {
        let mut needs_decision = false;
        for job in self
            .jobs
            .borrow()
            .iter()
            .filter(|job| job.phase.get() == Phase::Active)
        {
            let progress = job.control.progress();
            needs_decision |= progress.conflict.is_some();
            job.row.draw(&progress, job.control.cancelled());
        }
        if needs_decision {
            self.menu.add_css_class("suggested-action");
            self.menu
                .set_tooltip_text(Some("Transfers need a conflict decision"));
        } else {
            self.menu.remove_css_class("suggested-action");
            self.menu.set_tooltip_text(Some("Transfers"));
        }
    }

    fn prune(&self, keep: usize) {
        let mut jobs = self.jobs.borrow_mut();
        let mut expired = jobs
            .iter()
            .filter(|job| job.phase.get() == Phase::Finished)
            .count()
            .saturating_sub(keep);
        jobs.retain(|job| {
            if expired > 0 && job.phase.get() == Phase::Finished {
                self.rows.remove(&job.row.root);
                expired -= 1;
                false
            } else {
                true
            }
        });
    }

    fn refresh(&self) {
        let (active, queued) = self.counts();
        let busy = active + queued;
        self.badge.set_label(&busy.to_string());
        self.badge.set_visible(busy > 0);
        {
            let jobs = self.jobs.borrow();
            self.empty.set_visible(jobs.is_empty());
            self.clear
                .set_visible(jobs.iter().any(|job| job.phase.get() == Phase::Finished));
        }
        self.draw_rows();
        if let Some(changed) = self.changed.borrow().as_ref() {
            changed();
        }
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        for job in self.jobs.get_mut() {
            job.control.cancel();
        }
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
}

struct Row {
    root: gtk::Box,
    state: gtk::Label,
    current: gtk::Label,
    stats: gtk::Label,
    progress: gtk::ProgressBar,
    details: gtk::Label,
    pause: gtk::Button,
    cancel: gtk::Button,
    decision: gtk::Box,
    skip: gtk::Button,
    keep: gtk::Button,
    sample: Cell<(Instant, u64)>,
    speed: Cell<f64>,
}

impl Row {
    fn new(request: &Request) -> Self {
        let operation = if request.kind == Transfer::Copy {
            "Copy to"
        } else {
            "Move to"
        };
        let destination = crate::locations::folder_label(&request.destination);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_widget_name("files-transfer-row");
        root.add_css_class("files-transfer-row");
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let title = gtk::Label::builder()
            .label(format!("{operation} {destination}"))
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        title.set_tooltip_text(Some(&request.destination.parse_name()));
        title.add_css_class("heading");
        header.append(&title);
        let pause = gtk::Button::with_label("Pause");
        pause.set_widget_name("files-transfer-pause");
        pause.set_visible(false);
        header.append(&pause);
        let cancel = gtk::Button::with_label("Cancel");
        cancel.set_widget_name("files-transfer-cancel");
        header.append(&cancel);
        root.append(&header);

        let state = label("Queued");
        state.set_widget_name("files-transfer-state");
        root.append(&state);
        let current = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        current.set_visible(false);
        current.set_widget_name("files-transfer-current");
        root.append(&current);
        let progress = gtk::ProgressBar::new();
        progress.set_widget_name("files-transfer-progress");
        progress.set_pulse_step(0.05);
        progress.update_property(&[gtk::accessible::Property::Label("Transfer progress")]);
        progress.set_visible(false);
        root.append(&progress);
        let stats = label("");
        stats.set_widget_name("files-transfer-stats");
        stats.add_css_class("dim-label");
        stats.set_visible(false);
        root.append(&stats);

        let details = label("");
        details.set_widget_name("files-transfer-details");
        details.add_css_class("dim-label");
        details.set_selectable(true);
        details.set_visible(false);
        root.append(&details);
        let decision = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let skip = gtk::Button::with_label("Skip");
        skip.set_widget_name("files-transfer-skip");
        let keep = gtk::Button::with_label("Keep Both");
        keep.set_widget_name("files-transfer-keep");
        keep.add_css_class("suggested-action");
        decision.append(&skip);
        decision.append(&keep);
        decision.set_visible(false);
        root.append(&decision);
        Self {
            root,
            state,
            current,
            stats,
            progress,
            details,
            pause,
            cancel,
            decision,
            skip,
            keep,
            sample: Cell::new((Instant::now(), 0)),
            speed: Cell::new(0.0),
        }
    }

    fn draw(&self, data: &Progress, cancelling: bool) {
        let blocked = cancelling || data.paused || data.conflict.is_some();
        let status = if cancelling {
            "Cancelling…".into()
        } else if let Some(name) = &data.conflict {
            format!("“{name}” already exists")
        } else if data.paused {
            "Paused".into()
        } else if data.total.is_some() {
            "Transferring".into()
        } else {
            "Calculating size…".into()
        };
        self.state.set_label(&status);
        self.current
            .set_visible(!data.current.is_empty() && data.conflict.is_none());
        self.current.set_label(&data.current);
        self.current.set_tooltip_text(Some(&data.current));
        self.pause
            .set_visible(!cancelling && data.conflict.is_none());
        self.pause
            .set_label(if data.paused { "Resume" } else { "Pause" });
        self.cancel.set_sensitive(!cancelling);
        self.decision
            .set_visible(!cancelling && data.conflict.is_some());
        let animated = self.root.settings().is_gtk_enable_animations();
        self.progress.set_visible(true);
        let speed = self.rate(data.written, blocked);
        if let Some(total) = data.total {
            let completed = data.completed;
            let fraction = fraction(data);
            let shown = self.progress.fraction();
            let next = if animated && !blocked && fraction > shown {
                shown + (fraction - shown) * 0.55
            } else {
                fraction
            };
            self.progress.set_fraction(next);
            let left = total.bytes.saturating_sub(completed.bytes);
            let mut stats = format!(
                "{:.0}% · {}/{} files · {} remaining",
                (fraction * 100.0).floor(),
                completed.files.min(total.files),
                total.files,
                glib::format_size(left),
            );
            if speed > 0.0 && left > 0 {
                stats.push_str(&format!(
                    "\n{}/s · {} left",
                    glib::format_size(speed as u64),
                    estimate(left as f64 / speed)
                ));
            }
            self.stats.set_label(&stats);
            self.stats.set_visible(true);
        } else if animated && !blocked {
            self.progress.pulse();
        }
    }

    fn rate(&self, written: u64, blocked: bool) -> f64 {
        let now = Instant::now();
        let (time, previous) = self.sample.get();
        let elapsed = now.duration_since(time);
        if blocked {
            self.sample.set((now, written));
            self.speed.set(0.0);
        } else if elapsed >= Duration::from_millis(450) {
            let rate = written.saturating_sub(previous) as f64 / elapsed.as_secs_f64();
            self.speed.set(if self.speed.get() == 0.0 || rate == 0.0 {
                rate
            } else {
                self.speed.get() * 0.60 + rate * 0.40
            });
            self.sample.set((now, written));
        }
        self.speed.get()
    }

    fn finish(&self, data: &Progress, report: &Report) {
        self.pause.set_visible(false);
        self.cancel.set_visible(false);
        self.decision.set_visible(false);
        self.current.set_visible(!data.current.is_empty());
        self.current.set_label(&data.current);
        self.current.set_tooltip_text(Some(&data.current));
        let status = if report.cancelled {
            "Cancelled"
        } else if report.failed > 0 {
            "Finished with errors"
        } else {
            "Completed"
        };
        self.state.set_label(status);
        self.progress.set_visible(data.total.is_some());
        self.progress
            .set_fraction(if report.cancelled || report.failed > 0 {
                fraction(data)
            } else {
                1.0
            });
        self.stats.set_visible(true);
        let mut text = format!("{} completed", report.done);
        if report.skipped > 0 {
            text.push_str(&format!(" · {} skipped", report.skipped));
        }
        if report.failed > 0 {
            text.push_str(&format!(" · {} failed", report.failed));
        }
        if data.written > 0 {
            text.push_str(&format!(" · {} written", glib::format_size(data.written)));
        }
        self.stats.set_label(&text);
        self.details.set_visible(!report.details.is_empty());
        self.details.set_label(&report.details.join("\n"));
    }
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}

fn fraction(data: &Progress) -> f64 {
    data.total.map_or(0.0, |total| {
        if total.bytes > 0 {
            (data.completed.bytes as f64 / total.bytes as f64).min(1.0)
        } else if total.files > 0 {
            (data.completed.files as f64 / total.files as f64).min(1.0)
        } else {
            0.0
        }
    })
}

fn estimate(seconds: f64) -> String {
    let seconds = seconds.ceil() as u64;
    if seconds < 60 {
        format!("{seconds} s")
    } else if seconds < 3600 {
        format!("{} min {:02} s", seconds / 60, seconds % 60)
    } else {
        format!("{} h {:02} min", seconds / 3600, seconds / 60 % 60)
    }
}
