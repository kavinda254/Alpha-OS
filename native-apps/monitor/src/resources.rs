use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use alpha_design as ui;
use gtk::{gio, glib};

use crate::dashboard::{self as widgets, UNAVAILABLE};
use crate::metrics::Sample;
use crate::power::Power;

const SPANS: [u64; 3] = [60, 300, 900];
const MAX_POINTS: usize = 920;

#[derive(Clone)]
pub struct Point {
    pub at: Instant,
    epoch: u64,
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
    disk: Option<[f64; 2]>,
    network: Option<[f64; 2]>,
    uptime: Option<u64>,
}

type History = Rc<RefCell<VecDeque<Point>>>;

pub struct Resources {
    pub page: gtk::ScrolledWindow,
    history: History,
    charts: Vec<(gtk::DrawingArea, gtk::Label, Channel)>,
    range: Rc<Cell<Duration>>,
}

#[derive(Clone, Copy)]
enum Channel {
    Cpu,
    Memory,
    Disk,
    Network,
}

impl Channel {
    fn values(self, point: &Point) -> [Option<f64>; 2] {
        match self {
            Self::Cpu => [point.cpu, None],
            Self::Memory => [point.ram, None],
            Self::Disk => point.disk.map_or([None; 2], |rates| rates.map(Some)),
            Self::Network => point.network.map_or([None; 2], |rates| rates.map(Some)),
        }
    }

    fn rate(self) -> bool {
        matches!(self, Self::Disk | Self::Network)
    }

    fn scale(self, points: &VecDeque<Point>, span: Duration) -> f64 {
        if !self.rate() {
            return 100.0;
        }
        let Some(last) = points.back() else {
            return 1024.0;
        };
        let peak = points
            .iter()
            .rev()
            .take_while(|point| last.at.duration_since(point.at) <= span)
            .flat_map(|point| self.values(point))
            .flatten()
            .fold(1024.0, f64::max);
        2_f64.powf(peak.log2().ceil())
    }
}

impl Resources {
    pub fn new() -> Self {
        let history: History = Rc::new(RefCell::new(VecDeque::new()));
        let range = Rc::new(Cell::new(Duration::from_secs(SPANS[1])));
        let page = widgets::page();
        let range_menu =
            gtk::DropDown::from_strings(&["Last minute", "Last 5 minutes", "Last 15 minutes"]);
        range_menu.set_selected(1);
        range_menu.set_widget_name("monitor-history-range");
        range_menu.update_property(&[gtk::accessible::Property::Label("History range")]);
        page.append(&widgets::label("Resource history", "title-1"));
        page.append(&range_menu);
        let mut charts = Vec::new();
        for (channel, name) in [
            (Channel::Cpu, "CPU"),
            (Channel::Memory, "RAM"),
            (Channel::Disk, "Disk read and write"),
            (Channel::Network, "Download and upload"),
        ] {
            let card = ui::card(name);
            let graph = gtk::DrawingArea::builder()
                .content_height(100)
                .hexpand(true)
                .build();
            graph.update_property(&[gtk::accessible::Property::Label(&format!("{name} history"))]);
            let points = Rc::clone(&history);
            let span = Rc::clone(&range);
            graph.set_draw_func(move |area, context, width, height| {
                let points = points.borrow();
                let Some(last) = points.back() else { return };
                let span = span.get();
                widgets::plot_history(
                    area,
                    context,
                    (width, height),
                    last.at,
                    span,
                    channel.scale(&points, span),
                    channel.rate(),
                    points.iter().map(|point| (point.at, channel.values(point))),
                );
            });
            let caption = widgets::label("", "dim-label");
            card.append(&graph);
            card.append(&caption);
            page.append(&card);
            charts.push((graph, caption, channel));
        }
        let graphs: Vec<_> = charts
            .iter()
            .map(|(graph, label, channel)| (graph.downgrade(), label.downgrade(), *channel))
            .collect();
        let span = Rc::clone(&range);
        let points = Rc::clone(&history);
        range_menu.connect_selected_notify(move |menu| {
            if let Some(seconds) = SPANS.get(menu.selected() as usize) {
                span.set(Duration::from_secs(*seconds));
                for (graph, caption, channel) in &graphs {
                    if let (Some(graph), Some(caption)) = (graph.upgrade(), caption.upgrade()) {
                        update_chart(&graph, &caption, *channel, &points.borrow(), span.get());
                    }
                }
            }
        });
        Self {
            page: widgets::scrolled(&page),
            history,
            charts,
            range,
        }
    }

    pub fn record(&self, sample: &Sample) {
        let mut points = self.history.borrow_mut();
        if points
            .back()
            .is_some_and(|last| sample.at.duration_since(last.at) < Duration::from_millis(800))
        {
            return;
        }
        while points.len() >= MAX_POINTS
            || points
                .front()
                .is_some_and(|old| sample.at.duration_since(old.at) > Duration::from_secs(SPANS[2]))
        {
            points.pop_front();
        }
        points.push_back(Point {
            at: sample.at,
            epoch: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_secs()),
            cpu: sample.cpu,
            ram: sample.ram.map(|ram| ram.percent()),
            disk: sample.disk,
            network: sample.network,
            uptime: sample.uptime,
        });
        if self.page.is_mapped() {
            for (graph, caption, channel) in &self.charts {
                update_chart(graph, caption, *channel, &points, self.range.get());
            }
        }
    }

    pub fn report(&self, refresh: Duration, power: Option<&Power>) -> String {
        render_report(&self.history.borrow(), refresh, power)
    }
}

fn update_chart(
    graph: &gtk::DrawingArea,
    label: &gtk::Label,
    channel: Channel,
    points: &VecDeque<Point>,
    span: Duration,
) {
    let scale = channel.scale(points, span);
    let caption = if channel.rate() {
        format!(
            "0–{} · First series solid · Second series dashed",
            widgets::rate(scale)
        )
    } else {
        "0–100%".into()
    };
    label.set_label(&caption);
    graph.queue_draw();
}

fn render_report(points: &VecDeque<Point>, refresh: Duration, power: Option<&Power>) -> String {
    let mut report = format!(
        "ALPHA Monitor diagnostic report\nVersion: {}\nRefresh interval: {} s\n",
        env!("CARGO_PKG_VERSION"),
        refresh.as_secs()
    );
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let _ = writeln!(
        report,
        "Kernel release: {}",
        if kernel.trim().is_empty() {
            UNAVAILABLE
        } else {
            kernel.trim()
        }
    );
    let uptime = points.back().and_then(|point| point.uptime);
    let _ = writeln!(
        report,
        "System uptime (s): {}",
        uptime.map_or_else(|| UNAVAILABLE.into(), |seconds| seconds.to_string())
    );
    if let Some(power) = power {
        let _ = writeln!(
            report,
            "Last recorded Boost profile: {}",
            power.profile.as_deref().unwrap_or(UNAVAILABLE)
        );
        let count = power.batteries.as_ref().map(|batteries| batteries.len());
        let _ = writeln!(
            report,
            "Battery count: {}",
            count.map_or_else(|| UNAVAILABLE.into(), |count| count.to_string())
        );
        for (index, battery) in power.batteries.iter().flatten().enumerate() {
            let _ = writeln!(
                report,
                "Battery {} health: {} · Power: {}",
                index + 1,
                widgets::percent(battery.health),
                watts(battery.watts)
            );
        }
        for (index, (_, package)) in power.packages.iter().enumerate() {
            let _ = writeln!(
                report,
                "CPU package {} average power: {}",
                index + 1,
                watts(*package)
            );
        }
    } else {
        let _ = writeln!(
            report,
            "Power snapshot: Unavailable until the Power page is sampled"
        );
    }
    let _ = writeln!(
        report,
        "\nResource history (session only, up to 15 minutes; missing values are blank)"
    );
    let _ = writeln!(
        report,
        "Unix time,CPU %,RAM %,Disk read B/s,Disk write B/s,Download B/s,Upload B/s"
    );
    for point in points {
        let values = [
            point.cpu,
            point.ram,
            point.disk.map(|rate| rate[0]),
            point.disk.map(|rate| rate[1]),
            point.network.map(|rate| rate[0]),
            point.network.map(|rate| rate[1]),
        ];
        let _ = write!(report, "{}", point.epoch);
        for value in values {
            let cell = value.map_or_else(String::new, |value| format!("{value:.2}"));
            let _ = write!(report, ",{cell}");
        }
        report.push('\n');
    }
    report
}

pub fn watts(value: Option<f64>) -> String {
    value.map_or_else(|| UNAVAILABLE.into(), |value| format!("{value:.2} W"))
}

pub fn export(window: &adw::ApplicationWindow, report: String, status: adw::ToastOverlay) {
    let dialog = gtk::FileDialog::builder()
        .title("Export diagnostic report")
        .initial_name("alpha-monitor-report.txt")
        .build();
    dialog.save(Some(window), gio::Cancellable::NONE, move |result| {
        let file = match result {
            Ok(file) => file,
            Err(error)
                if error.matches(gtk::DialogError::Dismissed)
                    || error.matches(gtk::DialogError::Cancelled) =>
            {
                return
            }
            Err(error) => {
                status.add_toast(adw::Toast::new(&format!(
                    "Could not open save dialog. {error}"
                )));
                return;
            }
        };
        save_report(&file, report, move |result| {
            let message = match result {
                Ok(()) => "Diagnostic report saved".into(),
                Err(error) => format!("Could not save report. {error}"),
            };
            status.add_toast(adw::Toast::new(&message));
        });
    });
}

fn save_report(
    file: &gio::File,
    report: String,
    done: impl FnOnce(Result<(), glib::Error>) + 'static,
) {
    file.replace_contents_async(
        report.into_bytes(),
        None,
        false,
        gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
        gio::Cancellable::NONE,
        move |result| done(result.map(|_| ()).map_err(|(_, error)| error)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_formats_missing_measurements_and_omits_process_identity() {
        let point = Point {
            at: Instant::now(),
            epoch: 123,
            cpu: Some(4.0),
            ram: None,
            disk: Some([0.0, 12.0]),
            network: None,
            uptime: Some(456),
        };
        let report = render_report(&VecDeque::from([point]), Duration::from_secs(2), None);
        assert!(report.contains("Refresh interval: 2 s"));
        assert!(report.contains("System uptime (s): 456"));
        assert!(report.contains("123,4.00,,0.00,12.00,,"));
        assert!(!report.contains("/home/"));
    }

    #[test]
    fn diagnostic_export_writes_a_private_file() {
        use std::os::unix::fs::PermissionsExt;
        let directory = glib::mkdtemp(std::env::temp_dir().join("alpha-report-XXXXXX")).unwrap();
        let path = directory.join("report.txt");
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let loop_ = glib::MainLoop::new(Some(&context), false);
                let quit = loop_.clone();
                let outcome = Rc::new(RefCell::new(None));
                let result = Rc::clone(&outcome);
                save_report(
                    &gio::File::for_path(&path),
                    "test diagnostic\n".into(),
                    move |status| {
                        result.replace(Some(status));
                        quit.quit();
                    },
                );
                loop_.run();
                outcome.borrow_mut().take().unwrap().unwrap();
            })
            .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "test diagnostic\n");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
}
