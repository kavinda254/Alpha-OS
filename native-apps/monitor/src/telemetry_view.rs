use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use alpha_design as ui;

use crate::dashboard::{
    bytes, history_graph, history_scale, label, percent, rate, History, UNAVAILABLE,
};
use crate::metrics::{Rates, Sample};
use crate::telemetry::{Detail, Section};

type Fields = Vec<(&'static str, String)>;
type CardData = (String, Fields);

pub struct Details {
    cpu: Panel,
    memory: Panel,
    gpu: Panel,
    storage: Panel,
    network: Panel,
    core_chart: ChoiceChart,
    link_chart: ChoiceChart,
    core_grid: CoreGrid,
}

impl Details {
    pub fn new(history: &History) -> Self {
        let cpu = Panel::new("cpu");
        let memory = Panel::new("memory");
        let gpu = Panel::new("gpu");
        let storage = Panel::new("storage");
        let network = Panel::new("network");
        let core_chart = ChoiceChart::new(history, false);
        let link_chart = ChoiceChart::new(history, true);
        let core_grid = CoreGrid::new();
        let per_core = ui::card("Logical CPU utilization");
        per_core.append(&core_grid.container);
        cpu.root.append(&per_core);
        cpu.root.append(&core_chart.card);
        network.root.append(&link_chart.card);
        Self {
            cpu,
            memory,
            gpu,
            storage,
            network,
            core_chart,
            link_chart,
            core_grid,
        }
    }

    pub fn panel(&self, section: Section) -> &gtk::Box {
        let panel = match section {
            Section::Cpu => &self.cpu,
            Section::Memory => &self.memory,
            Section::Gpu => &self.gpu,
            Section::Storage => &self.storage,
            Section::Network => &self.network,
        };
        &panel.root
    }

    pub fn active(&self) -> Option<Section> {
        [
            Section::Cpu,
            Section::Memory,
            Section::Gpu,
            Section::Storage,
            Section::Network,
        ]
        .into_iter()
        .find(|&section| self.panel(section).is_mapped())
    }

    pub fn update(&self, detail: Detail, history: &History) {
        match detail {
            Detail::Cpu(info) => {
                let clocks = info.clocks_mhz.map_or_else(unavailable, |(low, high)| {
                    if (high - low).abs() < 1.0 {
                        format!("{high:.0} MHz")
                    } else {
                        format!("{low:.0}–{high:.0} MHz")
                    }
                });
                self.cpu.set(&[(
                    "Processor".into(),
                    vec![
                        ("Model", info.model.unwrap_or_else(unavailable)),
                        ("Reported clock", clocks),
                        ("CPU temperature", degrees(info.temperature)),
                    ],
                )]);
                let latest = history.borrow();
                let cores = &latest.back().expect("sample recorded").cores;
                self.core_grid.update(cores);
                let keys = cores.keys().map(u32::to_string).collect();
                drop(latest);
                self.core_chart.update(keys);
            }
            Detail::Memory(info) => {
                let mut cards = vec![
                    (
                        "Memory details".into(),
                        vec![
                            ("Total RAM", size(info.ram.map(|ram| ram.total))),
                            (
                                "Available RAM",
                                size(info.ram.map(|ram| ram.total - ram.used)),
                            ),
                            ("Page cache", size(info.cache)),
                            ("Swap used / total", pair(info.swap)),
                        ],
                    ),
                    (
                        "Memory pressure · last 10 seconds".into(),
                        vec![
                            ("Some tasks stalled", percent(info.pressure[0])),
                            ("All non-idle tasks stalled", percent(info.pressure[1])),
                        ],
                    ),
                ];
                match info.zram {
                    Some(devices) if !devices.is_empty() => {
                        cards.extend(devices.into_iter().map(|device| {
                            (
                                device.name,
                                vec![
                                    ("ZRAM capacity", size(device.capacity)),
                                    (
                                        "Uncompressed data",
                                        size(device.sizes.map(|stats| stats[0])),
                                    ),
                                    ("Compressed data", size(device.sizes.map(|stats| stats[1]))),
                                    ("RAM allocated", size(device.sizes.map(|stats| stats[2]))),
                                ],
                            )
                        }));
                    }
                    other => cards.push(state_card(
                        "ZRAM",
                        other.is_some(),
                        "No ZRAM devices detected",
                    )),
                }
                self.memory.set(&cards);
            }
            Detail::Gpu(gpus) => {
                self.gpu.set_list(
                    "Graphics devices",
                    "No graphics devices detected",
                    gpus,
                    |gpu| {
                        (
                            gpu.name,
                            vec![
                                ("GPU model", gpu.model.unwrap_or_else(unavailable)),
                                ("PCI vendor / device", gpu.pci.unwrap_or_else(unavailable)),
                                ("Kernel driver", gpu.driver.unwrap_or_else(unavailable)),
                                ("Driver version", gpu.version.unwrap_or_else(unavailable)),
                                ("Utilization", percent(gpu.utilization)),
                                ("GPU temperature", degrees(gpu.temperature)),
                                ("Video memory used", size(gpu.vram_used)),
                                ("Video memory total", size(gpu.vram_total)),
                            ],
                        )
                    },
                );
            }
            Detail::Storage(disks) => {
                self.storage.set_list(
                    "Storage devices",
                    "No hardware-backed block devices detected",
                    disks,
                    |disk| {
                        (
                            disk.name,
                            vec![
                                ("Model", disk.model.unwrap_or_else(unavailable)),
                                ("Device type", disk.kind.into()),
                                ("Capacity", size(disk.capacity)),
                                ("Read", speed(disk.rates, 0)),
                                ("Write", speed(disk.rates, 1)),
                                ("Drive health", disk.health.unwrap_or_else(unavailable)),
                            ],
                        )
                    },
                );
            }
            Detail::Network(links) => {
                let names = links.as_ref().map_or_else(Vec::new, |links| {
                    links.iter().map(|link| link.name.clone()).collect()
                });
                self.network.set_list(
                    "Network interfaces",
                    "No non-loopback interfaces detected",
                    links,
                    |link| {
                        let mut fields = vec![
                            ("Interface type", link.kind.into()),
                            ("Link state", link.state.unwrap_or_else(unavailable)),
                            ("Download", speed(link.rates, 0)),
                            ("Upload", speed(link.rates, 1)),
                        ];
                        if link.kind == "Wi-Fi" {
                            fields.push((
                                "Signal strength",
                                link.signal
                                    .map_or_else(unavailable, |signal| signal.to_string()),
                            ));
                        }
                        (link.name, fields)
                    },
                );
                self.link_chart.update(names);
            }
        }
    }
}

struct Panel {
    root: gtk::Box,
    content: gtk::Box,
    cards: RefCell<Vec<PropertyCard>>,
}

struct PropertyCard {
    title: String,
    fields: Vec<(&'static str, gtk::Label)>,
}

impl Panel {
    fn new(name: &str) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
        root.set_widget_name(&format!("monitor-{name}-detail"));
        let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
        content.append(&label("Reading measurements…", "dim-label"));
        root.append(&content);
        Self {
            root,
            content,
            cards: RefCell::new(Vec::new()),
        }
    }

    fn set_list<T>(
        &self,
        title: &str,
        empty: &str,
        entries: Option<Vec<T>>,
        card: impl Fn(T) -> CardData,
    ) {
        let available = entries.is_some();
        let mut cards: Vec<_> = entries.into_iter().flatten().map(card).collect();
        if cards.is_empty() {
            cards.push(state_card(title, available, empty));
        }
        self.set(&cards);
    }

    fn set(&self, data: &[CardData]) {
        let mut cards = self.cards.borrow_mut();
        if cards.len() != data.len()
            || cards.iter().zip(data).any(|(card, (title, fields))| {
                &card.title != title
                    || !card
                        .fields
                        .iter()
                        .map(|(name, _)| name)
                        .eq(fields.iter().map(|(name, _)| name))
            })
        {
            while let Some(child) = self.content.first_child() {
                self.content.remove(&child);
            }
            *cards = data
                .iter()
                .map(|(title, fields)| {
                    let card = ui::card(title);
                    let list = gtk::ListBox::new();
                    list.add_css_class("boxed-list");
                    list.set_selection_mode(gtk::SelectionMode::None);
                    let rows = fields
                        .iter()
                        .map(|(key, _)| {
                            let value = label(UNAVAILABLE, "dim-label");
                            value.set_widget_name("monitor-telemetry-value");
                            value.set_selectable(true);
                            value.set_max_width_chars(38);
                            value.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                            let row = adw::ActionRow::builder().title(*key).build();
                            row.add_suffix(&value);
                            list.append(&row);
                            (*key, value)
                        })
                        .collect();
                    card.append(&list);
                    self.content.append(&card);
                    PropertyCard {
                        title: title.clone(),
                        fields: rows,
                    }
                })
                .collect();
        }
        for (card, (_, fields)) in cards.iter().zip(data) {
            for ((_, widget), (_, value)) in card.fields.iter().zip(fields) {
                if widget.label() != *value {
                    widget.set_label(value);
                }
            }
        }
    }
}

struct CoreGrid {
    container: gtk::FlowBox,
    rows: RefCell<Vec<(u32, gtk::Label)>>,
}

impl CoreGrid {
    fn new() -> Self {
        let container = gtk::FlowBox::builder()
            .max_children_per_line(6)
            .column_spacing(8)
            .row_spacing(4)
            .selection_mode(gtk::SelectionMode::None)
            .build();
        container.set_widget_name("monitor-logical-cpus");
        Self {
            container,
            rows: RefCell::new(Vec::new()),
        }
    }

    fn update(&self, cores: &std::collections::BTreeMap<u32, Option<f64>>) {
        let mut rows = self.rows.borrow_mut();
        if !rows.iter().map(|(id, _)| id).eq(cores.keys()) || self.container.first_child().is_none()
        {
            while let Some(child) = self.container.first_child() {
                self.container.remove(&child);
            }
            *rows = cores
                .keys()
                .map(|&id| {
                    let value = label("", "dim-label");
                    self.container.insert(&value, -1);
                    (id, value)
                })
                .collect();
            if rows.is_empty() {
                self.container.insert(&label(UNAVAILABLE, "dim-label"), -1);
            }
        }
        for (id, value) in rows.iter() {
            let text = format!("CPU {id} · {}", percent(cores[id]));
            if value.label() != text {
                value.set_label(&text);
            }
        }
    }
}

struct ChoiceChart {
    card: gtk::Box,
    selector: gtk::DropDown,
    keys: Rc<RefCell<Vec<String>>>,
    update_chart: Rc<dyn Fn()>,
    network: bool,
}

impl ChoiceChart {
    fn new(history: &History, network: bool) -> Self {
        let title = if network {
            "Interface history"
        } else {
            "Logical CPU history"
        };
        let card = ui::card(title);
        let selector = gtk::DropDown::from_strings(&[]);
        selector.set_widget_name(if network {
            "monitor-interface-selector"
        } else {
            "monitor-core-selector"
        });
        selector.update_property(&[gtk::accessible::Property::Label(title)]);
        card.append(&selector);
        let keys = Rc::new(RefCell::new(Vec::<String>::new()));
        let series = {
            let selector = selector.downgrade();
            let keys = Rc::clone(&keys);
            move |sample: &Sample| {
                let Some(selector) = selector.upgrade() else {
                    return [None; 2];
                };
                let keys = keys.borrow();
                let Some(key) = keys.get(selector.selected() as usize) else {
                    return [None; 2];
                };
                if network {
                    sample
                        .links
                        .get(key)
                        .copied()
                        .flatten()
                        .map_or([None; 2], |rates| rates.map(Some))
                } else {
                    [
                        key.parse::<u32>()
                            .ok()
                            .and_then(|id| sample.cores.get(&id).copied().flatten()),
                        None,
                    ]
                }
            }
        };
        let graph = history_graph(history, 122, title, network, series.clone());
        graph.set_widget_name(if network {
            "monitor-interface-history"
        } else {
            "monitor-core-history"
        });
        card.append(&graph);
        let caption = label("", "dim-label");
        card.append(&caption);
        let update_chart: Rc<dyn Fn()> = {
            let history = Rc::clone(history);
            let graph = graph.downgrade();
            let caption = caption.downgrade();
            Rc::new(move || {
                if let (Some(graph), Some(caption)) = (graph.upgrade(), caption.upgrade()) {
                    let scale = history_scale(&history.borrow(), network, &series);
                    let text = if network {
                        format!(
                            "Last 60 seconds · 0–{} · Download solid · Upload dashed",
                            rate(scale)
                        )
                    } else {
                        "Last 60 seconds · 0–100%".into()
                    };
                    caption.set_label(&text);
                    graph.queue_draw();
                }
            })
        };
        let changed = Rc::clone(&update_chart);
        selector.connect_selected_notify(move |_| changed());
        card.set_visible(false);
        Self {
            card,
            selector,
            keys,
            update_chart,
            network,
        }
    }

    fn update(&self, keys: Vec<String>) {
        self.card.set_visible(!keys.is_empty());
        if *self.keys.borrow() != keys {
            let selected = self
                .keys
                .borrow()
                .get(self.selector.selected() as usize)
                .cloned();
            let index = selected
                .and_then(|old| keys.iter().position(|key| *key == old))
                .unwrap_or_default();
            let labels: Vec<_> = keys
                .iter()
                .map(|key| {
                    if self.network {
                        key.clone()
                    } else {
                        format!("CPU {key}")
                    }
                })
                .collect();
            let labels: Vec<_> = labels.iter().map(String::as_str).collect();
            self.keys.replace(keys);
            self.selector
                .set_model(Some(&gtk::StringList::new(&labels)));
            self.selector.set_selected(index as u32);
        }
        (self.update_chart)();
    }
}

fn unavailable() -> String {
    UNAVAILABLE.into()
}

fn size(value: Option<u64>) -> String {
    value.map_or_else(unavailable, |value| bytes(value as f64))
}

fn speed(values: Option<Rates>, lane: usize) -> String {
    values.map_or_else(unavailable, |values| rate(values[lane]))
}

fn degrees(value: Option<f64>) -> String {
    value.map_or_else(unavailable, |value| format!("{value:.1} °C"))
}

fn pair(values: Option<(u64, u64)>) -> String {
    values.map_or_else(unavailable, |(used, total)| {
        format!("{} / {}", bytes(used as f64), bytes(total as f64))
    })
}

fn state_card(title: &str, readable: bool, empty: &str) -> CardData {
    (
        title.into(),
        vec![(
            "Status",
            if readable {
                empty.into()
            } else {
                unavailable()
            },
        )],
    )
}
