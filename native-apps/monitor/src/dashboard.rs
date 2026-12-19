use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use alpha_design::{self as ui, AppWindow, Status};
use gtk::{cairo, gdk};

use crate::metrics::Sample;
use crate::telemetry::Section;
use crate::telemetry_view::Details;

const SPAN: Duration = Duration::from_secs(60);
const MAX_SAMPLES: usize = 64;
pub const UNAVAILABLE: &str = "Unavailable";

pub type History = Rc<RefCell<VecDeque<Sample>>>;

#[derive(Clone, Copy)]
enum Metric {
    Cpu,
    Ram,
    Disk,
    Network,
}

impl Metric {
    fn page(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Cpu => ("cpu", "CPU", "utilities-system-monitor-symbolic"),
            Self::Ram => ("ram", "Memory", "media-flash-symbolic"),
            Self::Disk => ("disk", "Storage", "drive-harddisk-symbolic"),
            Self::Network => ("network", "Network", "network-wired-symbolic"),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Cpu => "CPU usage",
            Self::Ram => "RAM usage",
            Self::Disk => "Disk activity",
            Self::Network => "Network activity",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Cpu => "Time spent working across all logical CPUs. The chart ranges from 0 to 100%.",
            Self::Ram => "Used memory is total RAM minus the kernel’s estimate of available memory. The chart ranges from 0 to 100%.",
            Self::Disk => "Read and write throughput across hardware-backed block devices. The chart scale follows recent activity.",
            Self::Network => "Receive and send throughput across non-loopback interfaces. The chart scale follows recent activity.",
        }
    }

    fn is_rate(self) -> bool {
        matches!(self, Self::Disk | Self::Network)
    }

    fn values(self, sample: &Sample) -> [Option<f64>; 2] {
        match self {
            Self::Cpu => [sample.cpu, None],
            Self::Ram => [sample.ram.map(|ram| ram.percent()), None],
            Self::Disk => sample.disk.map_or([None; 2], |rates| rates.map(Some)),
            Self::Network => sample.network.map_or([None; 2], |rates| rates.map(Some)),
        }
    }

    fn scale(self, history: &VecDeque<Sample>) -> f64 {
        history_scale(history, self.is_rate(), |sample| self.values(sample))
    }
}

pub struct Dashboard {
    uptime: gtk::Label,
    processes: gtk::Label,
    status: gtk::Label,
    history: History,
    cards: Vec<MetricCard>,
    details: Details,
}

impl Dashboard {
    pub fn new(shell: &AppWindow) -> Self {
        let history = Rc::new(RefCell::new(VecDeque::with_capacity(MAX_SAMPLES)));
        let overview = page();
        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let title = label("Overview", "title-1");
        title.set_hexpand(true);
        heading.append(&title);
        let status = ui::status_badge("Sampling…", Status::Neutral);
        status.set_valign(gtk::Align::Center);
        heading.append(&status);
        overview.append(&heading);

        let summary = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        summary.set_homogeneous(true);
        let (uptime_card, uptime) = summary_card("System uptime", "monitor-uptime");
        let (process_card, processes) = summary_card("Processes", "monitor-processes");
        processes.set_tooltip_text(Some(
            "Processes currently visible to this app, including sleeping processes",
        ));
        summary.append(&uptime_card);
        summary.append(&process_card);
        overview.append(&summary);
        shell.stack_on_compact(&summary);

        let mut cards = Vec::with_capacity(8);
        for pair in [[Metric::Cpu, Metric::Ram], [Metric::Disk, Metric::Network]] {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
            row.set_homogeneous(true);
            for metric in pair {
                let (widget, card) = MetricCard::new(metric, &history, false);
                row.append(&widget);
                cards.push(card);
            }
            overview.append(&row);
            shell.stack_on_compact(&row);
        }
        shell.add_page(
            "overview",
            "Overview",
            "view-grid-symbolic",
            &scrolled(&overview),
        );

        let details = Details::new(&history);
        for (metric, section) in [
            (Metric::Cpu, Section::Cpu),
            (Metric::Ram, Section::Memory),
            (Metric::Disk, Section::Storage),
            (Metric::Network, Section::Network),
        ] {
            let (id, title, icon) = metric.page();
            let detail = page();
            detail.append(&label(title, "title-1"));
            let (widget, card) = MetricCard::new(metric, &history, true);
            detail.append(&widget);
            detail.append(details.panel(section));
            cards.push(card);
            shell.add_page(id, title, icon, &scrolled(&detail));
        }
        let gpu = page();
        gpu.append(&label("GPU", "title-1"));
        gpu.append(details.panel(Section::Gpu));
        shell.add_page("gpu", "GPU", "video-display-symbolic", &scrolled(&gpu));
        Self {
            uptime,
            processes,
            status,
            history,
            cards,
            details,
        }
    }

    pub fn active_detail(&self) -> Option<Section> {
        self.details.active()
    }

    pub fn update(&self, mut sample: Sample, visible: bool) {
        let detail = sample.detail.take();
        let mut history = self.history.borrow_mut();
        while history.len() >= MAX_SAMPLES
            || history
                .front()
                .is_some_and(|old| sample.at.duration_since(old.at) > SPAN)
        {
            history.pop_front();
        }
        history.push_back(sample);
        let sample = history.back().expect("sample just added");
        self.uptime.set_label(
            &sample
                .uptime
                .map_or_else(|| UNAVAILABLE.into(), format_uptime),
        );
        self.processes.set_label(
            &sample
                .processes
                .map_or_else(|| UNAVAILABLE.into(), |count| count.to_string()),
        );
        if sample.uptime.is_some()
            || sample.processes.is_some()
            || sample.ram.is_some()
            || sample.cpu.is_some()
            || sample.disk.is_some()
            || sample.network.is_some()
        {
            if self.status.label() != "Live" {
                ui::update_badge(&self.status, "Live", Status::Active);
            }
        } else {
            ui::update_badge(&self.status, UNAVAILABLE, Status::Warning);
        }
        for card in &self.cards {
            card.update(&history, sample, visible);
        }
        drop(history);
        if visible {
            if let Some(detail) = detail {
                self.details.update(detail, &self.history);
            }
        }
    }

    #[cfg(test)]
    pub fn sample_times(&self) -> Vec<std::time::Instant> {
        self.history
            .borrow()
            .iter()
            .map(|sample| sample.at)
            .collect()
    }
}

struct MetricCard {
    metric: Metric,
    value: gtk::Label,
    secondary: gtk::Label,
    scale_label: gtk::Label,
    graph: gtk::DrawingArea,
}

impl MetricCard {
    fn new(metric: Metric, history: &History, detail: bool) -> (gtk::Box, Self) {
        let card = ui::card(metric.title());
        let value = label("Sampling…", "title-2");
        let secondary = label("", "dim-label");
        card.append(&value);
        card.append(&secondary);
        let graph = graph(metric, history, if detail { 175 } else { 66 });
        card.append(&graph);
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let period = label("Last 60 seconds", "dim-label");
        period.set_hexpand(true);
        footer.append(&period);
        let scale_label = label("", "dim-label");
        footer.append(&scale_label);
        card.append(&footer);
        if detail {
            card.append(&label(metric.description(), "dim-label"));
        }
        if !detail {
            value.set_widget_name(&format!("monitor-{}-value", metric.page().0));
            graph.set_widget_name(&format!("monitor-{}-graph", metric.page().0));
        }
        (
            card,
            Self {
                metric,
                value,
                secondary,
                scale_label,
                graph,
            },
        )
    }

    fn update(&self, history: &VecDeque<Sample>, sample: &Sample, visible: bool) {
        let (value, secondary) = match self.metric {
            Metric::Cpu => (percent(sample.cpu), "All logical CPUs".into()),
            Metric::Ram => (
                percent(sample.ram.map(|ram| ram.percent())),
                sample.ram.map_or_else(
                    || "Used / total RAM".into(),
                    |ram| {
                        format!(
                            "{} / {} used",
                            bytes(ram.used as f64),
                            bytes(ram.total as f64)
                        )
                    },
                ),
            ),
            Metric::Disk => throughput(sample.disk, "Read", "Write"),
            Metric::Network => throughput(sample.network, "Receive", "Send"),
        };
        self.value.set_label(&value);
        self.secondary.set_label(&secondary);
        let upper = self.metric.scale(history);
        if self.metric.is_rate() {
            self.scale_label.set_label(&format!("0–{}", rate(upper)));
        } else {
            self.scale_label.set_label("0–100%");
        }
        if visible && self.graph.is_mapped() {
            self.graph.queue_draw();
        }
    }
}

fn graph(metric: Metric, history: &History, height: i32) -> gtk::DrawingArea {
    history_graph(
        history,
        height,
        metric.title(),
        metric.is_rate(),
        move |sample| metric.values(sample),
    )
}

pub fn history_scale(
    history: &VecDeque<Sample>,
    is_rate: bool,
    values: impl Fn(&Sample) -> [Option<f64>; 2],
) -> f64 {
    if !is_rate {
        return 100.0;
    }
    let peak = history
        .iter()
        .flat_map(values)
        .flatten()
        .fold(1024.0, f64::max);
    2_f64.powf(peak.log2().ceil())
}

pub fn history_graph(
    history: &History,
    height: i32,
    title: &str,
    is_rate: bool,
    values: impl Fn(&Sample) -> [Option<f64>; 2] + 'static,
) -> gtk::DrawingArea {
    let graph = gtk::DrawingArea::builder()
        .content_height(height)
        .hexpand(true)
        .build();
    graph.update_property(&[gtk::accessible::Property::Label(&format!(
        "{title} history, last 60 seconds"
    ))]);
    let history = Rc::clone(history);
    graph.set_draw_func(move |area, context, width, height| {
        let history = history.borrow();
        let Some(last) = history.back() else { return };
        let series = history.iter().map(|point| (point.at, values(point)));
        plot_history(
            area,
            context,
            (width, height),
            last.at,
            SPAN,
            history_scale(&history, is_rate, &values),
            is_rate,
            series,
        );
    });
    graph
}

pub fn plot_history(
    area: &gtk::DrawingArea,
    context: &cairo::Context,
    dimensions: (i32, i32),
    newest: std::time::Instant,
    span: Duration,
    scale: f64,
    is_rate: bool,
    points: impl Iterator<Item = (std::time::Instant, [Option<f64>; 2])> + Clone,
) {
    let (width, height) = (f64::from(dimensions.0), f64::from(dimensions.1));
    let (left, right, top, bottom) = (2.0, width - 2.0, 2.0, height - 2.0);
    let dark = adw::StyleManager::for_display(&area.display()).is_dark();
    let foreground = if dark { 1.0 } else { 0.0 };
    context.set_source_rgba(foreground, foreground, foreground, 0.13);
    context.set_line_width(1.0);
    for y in [top, (top + bottom) / 2.0, bottom] {
        context.move_to(left, y);
        context.line_to(right, y);
    }
    let _ = context.stroke();
    let colors = if dark {
        ["#0088FF", "#29D2F5"]
    } else {
        ["#0033DD", "#00778C"]
    };
    for (lane, color) in colors.iter().enumerate().take(if is_rate { 2 } else { 1 }) {
        let color = gdk::RGBA::parse(*color).expect("valid chart color");
        context.set_source_rgb(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
        );
        context.set_line_width(2.0);
        context.set_line_cap(cairo::LineCap::Round);
        context.set_dash(if lane == 1 { &[4.0, 4.0] } else { &[] }, 0.0);
        let mut connected = false;
        for (at, values) in points.clone() {
            let age = newest.duration_since(at).as_secs_f64() / span.as_secs_f64();
            if age > 1.0 {
                continue;
            }
            if let Some(value) = values[lane] {
                let x = right - age * (right - left);
                let y = bottom - value / scale * (bottom - top);
                if connected {
                    context.line_to(x, y);
                } else {
                    context.move_to(x, y);
                    context.line_to(x + 0.01, y);
                }
                connected = true;
            } else {
                connected = false;
            }
        }
        let _ = context.stroke();
    }
    context.set_dash(&[], 0.0);
}

pub fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build();
    label.add_css_class(class);
    label
}

fn summary_card(title: &str, id: &str) -> (gtk::Box, gtk::Label) {
    let card = ui::card(title);
    let value = label("Sampling…", "title-2");
    value.set_widget_name(id);
    card.append(&value);
    (card, value)
}

pub fn page() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(14)
        .margin_start(20)
        .margin_end(20)
        .margin_top(18)
        .margin_bottom(20)
        .build()
}

pub fn scrolled(page: &gtk::Box) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(1050).child(page).build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .build()
}

pub fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| UNAVAILABLE.into(), |percent| format!("{percent:.1}%"))
}

fn throughput(values: Option<[f64; 2]>, first: &str, second: &str) -> (String, String) {
    match values {
        Some([a, b]) => (
            format!("{first} {}", rate(a)),
            format!("{second} {} · dashed line", rate(b)),
        ),
        None => (
            UNAVAILABLE.into(),
            format!("{first} and {} throughput", second.to_lowercase()),
        ),
    }
}

pub fn bytes(mut value: f64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", units[unit])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

pub fn rate(value: f64) -> String {
    format!("{}/s", bytes(value))
}

fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = seconds / 3600 % 24;
    let minutes = seconds / 60 % 60;
    let seconds = seconds % 60;
    if days == 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{days}d {hours:02}:{minutes:02}:{seconds:02}")
    }
}
