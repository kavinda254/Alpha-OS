use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use alpha_design as ui;
use futures_channel::oneshot;
use gtk::{gio, glib};

use crate::dashboard::{self as widgets, UNAVAILABLE};
use crate::power::Power;
use crate::resources::watts;
use crate::{services, startup::Startup};

pub fn task<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    let (send, receive) = oneshot::channel();
    if let Err(error) = std::thread::Builder::new()
        .name("alpha-monitor-desktop".into())
        .spawn(move || {
            let _ = send.send(work());
        })
    {
        done(Err(error.to_string()));
        return;
    }
    glib::MainContext::default().spawn_local(async move {
        done(
            receive
                .await
                .unwrap_or_else(|_| Err("The desktop request did not complete".into())),
        );
    });
}

struct ListPage {
    page: gtk::ScrolledWindow,
    list: gtk::ListBox,
    status: gtk::Label,
    toolbar: gtk::Box,
    reload: gtk::Button,
}

#[derive(Clone)]
struct View {
    list: glib::WeakRef<gtk::ListBox>,
    status: glib::WeakRef<gtk::Label>,
    window: glib::WeakRef<adw::ApplicationWindow>,
}

impl ListPage {
    fn new(title: &str, placeholder: &str, id: &str) -> Self {
        let page = widgets::page();
        page.append(&widgets::label(title, "title-1"));
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let search = ui::search_field(placeholder);
        page.append(&search);
        let reload = ui::button("Refresh", false);
        toolbar.append(&reload);
        page.append(&toolbar);
        let status = widgets::label("Loading…", "dim-label");
        status.set_widget_name(&format!("monitor-{id}-status"));
        page.append(&status);
        let list = gtk::ListBox::new();
        list.set_widget_name(&format!("monitor-{id}-list"));
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let weak_search = search.downgrade();
        list.set_filter_func(move |row| {
            let query = weak_search
                .upgrade()
                .map_or_else(String::new, |search| search.text().to_lowercase());
            row.downcast_ref::<adw::ActionRow>().is_some_and(|row| {
                row.title().to_lowercase().contains(&query)
                    || row
                        .subtitle()
                        .is_some_and(|subtitle| subtitle.to_lowercase().contains(&query))
            })
        });
        let weak_list = list.downgrade();
        search.connect_search_changed(move |_| {
            if let Some(list) = weak_list.upgrade() {
                list.invalidate_filter();
            }
        });
        page.append(&list);
        let scroll = widgets::scrolled(&page);
        scroll.set_widget_name(&format!("monitor-{id}-page"));
        Self {
            page: scroll,
            list,
            status,
            toolbar,
            reload,
        }
    }

    fn view(&self, window: &adw::ApplicationWindow) -> View {
        View {
            list: self.list.downgrade(),
            status: self.status.downgrade(),
            window: window.downgrade(),
        }
    }
}

impl View {
    fn status(&self, message: &str) {
        if let Some(status) = self.status.upgrade() {
            status.set_label(message);
        }
    }

    fn clear(&self) -> Option<gtk::ListBox> {
        let list = self.list.upgrade()?;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        Some(list)
    }
}

pub fn startup_page(window: &adw::ApplicationWindow) -> gtk::ScrolledWindow {
    let page = ListPage::new(
        "Startup applications",
        "Search startup applications",
        "startup",
    );
    let state = Startup::desktop();
    let view = page.view(window);
    let add = ui::button("Add Application", true);
    add.set_widget_name("monitor-startup-add");
    page.toolbar.append(&add);
    let load = {
        let state = state.clone();
        let view = view.clone();
        move || refresh_startup(&state, &view)
    };
    let refresh = load.clone();
    page.reload.connect_clicked(move |_| refresh());
    page.page.connect_map(move |_| load());
    add.connect_clicked(move |_| choose_application(&state, &view));
    page.page
}

fn refresh_startup(state: &Startup, view: &View) {
    let state = state.clone();
    let work = state.clone();
    let view = view.clone();
    view.status("Reading startup entries…");
    task(
        move || work.list(),
        move |result| {
            let Some(list) = view.clear() else { return };
            let entries = match result {
                Ok(entries) => entries,
                Err(error) => {
                    view.status(&format!("Startup entries unavailable. {error}"));
                    return;
                }
            };
            view.status(if entries.is_empty() {
                "No startup entries"
            } else {
                "Startup changes apply at your next sign-in"
            });
            for entry in entries {
                let status = if !entry.eligible {
                    "Unavailable for this desktop"
                } else if entry.enabled {
                    "Enabled"
                } else {
                    "Disabled"
                };
                let row = adw::ActionRow::builder()
                    .title(&entry.name)
                    .use_markup(false)
                    .title_lines(1)
                    .subtitle(format!("{status} · {}", entry.id))
                    .build();
                let toggle = ui::button(if entry.enabled { "Disable" } else { "Enable" }, false);
                toggle.set_valign(gtk::Align::Center);
                toggle.set_sensitive(entry.enabled || entry.eligible);
                let set_state = state.clone();
                let set_view = view.clone();
                let id = entry.id.clone();
                let enabled = entry.enabled;
                toggle.connect_clicked(move |button| {
                    button.set_sensitive(false);
                    let work = set_state.clone();
                    let id = id.clone();
                    let (state, view) = (set_state.clone(), set_view.clone());
                    let weak = button.downgrade();
                    task(
                        move || work.set_enabled(&id, !enabled),
                        move |result| {
                            if let Some(button) = weak.upgrade() {
                                button.set_sensitive(true);
                            }
                            match result {
                                Ok(()) => refresh_startup(&state, &view),
                                Err(error) => {
                                    view.status(&format!("Could not change startup entry. {error}"))
                                }
                            }
                        },
                    );
                });
                row.add_suffix(&toggle);
                if entry.managed {
                    let remove = gtk::Button::from_icon_name("user-trash-symbolic");
                    remove.set_tooltip_text(Some("Remove startup entry"));
                    remove.set_valign(gtk::Align::Center);
                    remove.update_property(&[gtk::accessible::Property::Label(
                        "Remove startup entry",
                    )]);
                    let (view, state) = (view.clone(), state.clone());
                    remove.connect_clicked(move |_| {
                        let Some(window) = view.window.upgrade() else {
                            return;
                        };
                        let dialog = adw::MessageDialog::new(
                            Some(&window),
                            Some("Remove startup entry?"),
                            Some(&entry.name),
                        );
                        dialog.set_body_use_markup(false);
                        dialog.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
                        dialog.set_close_response("cancel");
                        dialog.set_default_response(Some("cancel"));
                        dialog.set_response_appearance(
                            "remove",
                            adw::ResponseAppearance::Destructive,
                        );
                        let (view, state, id) = (view.clone(), state.clone(), entry.id.clone());
                        dialog.connect_response(Some("remove"), move |_, _| {
                            let (view, work, state, id) =
                                (view.clone(), state.clone(), state.clone(), id.clone());
                            task(
                                move || work.remove(&id),
                                move |result| match result {
                                    Ok(()) => refresh_startup(&state, &view),
                                    Err(error) => view.status(&format!(
                                        "Could not remove startup entry. {error}"
                                    )),
                                },
                            );
                        });
                        dialog.present();
                    });
                    row.add_suffix(&remove);
                }
                list.append(&row);
            }
        },
    );
}

fn choose_application(state: &Startup, view: &View) {
    let (state, view) = (state.clone(), view.clone());
    task(
        || {
            let mut apps = gio::AppInfo::all()
                .into_iter()
                .filter(|app| app.should_show())
                .filter_map(|app| {
                    let app = app.downcast::<gio::DesktopAppInfo>().ok()?;
                    Some((
                        app.display_name().to_string(),
                        app.id()?.to_string(),
                        app.filename()?,
                    ))
                })
                .collect::<Vec<_>>();
            apps.sort_by_cached_key(|(name, id, _)| (name.to_lowercase(), id.clone()));
            Ok(apps)
        },
        move |result| {
            let (Ok(apps), Some(window)) = (result, view.window.upgrade()) else {
                return;
            };
            if apps.is_empty() {
                view.status("No installed desktop applications found");
                return;
            }
            let names: Vec<_> = apps.iter().map(|(name, _, _)| name.as_str()).collect();
            let choice = gtk::DropDown::from_strings(&names);
            choice.set_enable_search(true);
            let dialog =
                adw::MessageDialog::new(Some(&window), Some("Add startup application"), None);
            dialog.set_extra_child(Some(&choice));
            dialog.add_responses(&[("cancel", "Cancel"), ("add", "Add")]);
            dialog.set_close_response("cancel");
            dialog.set_default_response(Some("add"));
            dialog.connect_response(Some("add"), move |_, _| {
                let Some((_, id, path)) = apps.get(choice.selected() as usize) else {
                    return;
                };
                let (id, path, state, work, view) = (
                    id.clone(),
                    path.clone(),
                    state.clone(),
                    state.clone(),
                    view.clone(),
                );
                task(
                    move || work.add(&id, &path),
                    move |result| match result {
                        Ok(()) => refresh_startup(&state, &view),
                        Err(error) => view.status(&format!("Could not add startup entry. {error}")),
                    },
                );
            });
            dialog.present();
        },
    );
}

pub fn services_page(window: &adw::ApplicationWindow) -> gtk::ScrolledWindow {
    let page = ListPage::new("Services", "Search systemd services", "services");
    let scope = gtk::DropDown::from_strings(&["System services", "User services"]);
    scope.set_widget_name("monitor-service-scope");
    page.toolbar.prepend(&scope);
    let view = page.view(window);
    let generation = Rc::new(Cell::new(0_u64));
    let reload = {
        let scope = scope.downgrade();
        move || {
            let Some(scope) = scope.upgrade() else { return };
            let session = scope.selected() == 1;
            let id = generation.get() + 1;
            generation.set(id);
            let (view, generation) = (view.clone(), Rc::clone(&generation));
            view.clear();
            view.status("Reading systemd…");
            task(
                move || services::list(session),
                move |result| {
                    if generation.get() != id {
                        return;
                    }
                    let Some(list) = view.clear() else { return };
                    let collection = match result {
                        Ok(collection) => collection,
                        Err(error) => {
                            view.status(&format!("Service inspection unavailable. {error}"));
                            return;
                        }
                    };
                    let suffix = if collection.unit_files_available {
                        ""
                    } else {
                        " · Installed unit file states unavailable"
                    };
                    view.status(&format!("{} services{suffix}", collection.entries.len()));
                    for entry in collection.entries {
                        let row = adw::ActionRow::builder()
                            .title(&entry.name)
                            .use_markup(false)
                            .subtitle(format!(
                                "{} · {}",
                                entry.active.as_deref().unwrap_or("Not loaded"),
                                entry.description.as_deref().unwrap_or("No description")
                            ))
                            .activatable(true)
                            .subtitle_lines(2)
                            .build();
                        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                        let window = view.window.clone();
                        row.connect_activated(move |_| {
                            if let Some(window) = window.upgrade() {
                                show_service(&window, session, &entry);
                            }
                        });
                        list.append(&row);
                    }
                },
            );
        }
    };
    let refresh = reload.clone();
    page.reload.connect_clicked(move |_| refresh());
    let refresh = reload.clone();
    scope.connect_selected_notify(move |_| refresh());
    page.page.connect_map(move |_| reload());
    page.page
}

fn show_service(window: &adw::ApplicationWindow, session: bool, entry: &services::Entry) {
    let body = format!(
        "{}\nLoad: {}\nActive: {}\nSubstate: {}\nStartup state: {}\nUnit file: {}",
        entry.description.as_deref().unwrap_or(UNAVAILABLE),
        entry.load.as_deref().unwrap_or(UNAVAILABLE),
        entry.active.as_deref().unwrap_or(UNAVAILABLE),
        entry.substate.as_deref().unwrap_or(UNAVAILABLE),
        entry.file_state.as_deref().unwrap_or(UNAVAILABLE),
        entry.unit_file.as_deref().unwrap_or(UNAVAILABLE)
    );
    let dialog = adw::MessageDialog::new(Some(window), Some(&entry.name), Some(&body));
    dialog.add_response("close", "Close");
    dialog.set_default_response(Some("close"));
    if let Some(path) = entry.object_path.clone() {
        let weak = dialog.downgrade();
        task(
            move || services::properties(session, path),
            move |result| {
                if let Some(dialog) = weak.upgrade() {
                    let extra = match result {
                        Ok(props) => format!(
                            "\nMain PID: {}\nResult: {}\nLoaded fragment: {}",
                            props
                                .main_pid
                                .map_or_else(|| UNAVAILABLE.into(), |pid| pid.to_string()),
                            props.result.as_deref().unwrap_or(UNAVAILABLE),
                            props.fragment.as_deref().unwrap_or(UNAVAILABLE)
                        ),
                        Err(error) => format!("\nService properties unavailable. {error}"),
                    };
                    dialog.set_body(&format!("{body}{extra}"));
                }
            },
        );
    }
    dialog.present();
}

pub struct PowerPage {
    pub page: gtk::ScrolledWindow,
    profile: gtk::Label,
    readings: gtk::Label,
}

impl PowerPage {
    pub fn new() -> Self {
        let page = widgets::page();
        page.append(&widgets::label("Power", "title-1"));
        let boost = ui::card("ALPHA Boost");
        let profile = widgets::label(UNAVAILABLE, "dim-label");
        let button = ui::button("Open ALPHA Boost", true);
        button.set_widget_name("monitor-open-boost");
        let launcher = gio::DesktopAppInfo::new("alpha-standard-power.desktop");
        let installed = launcher.is_some();
        button.set_sensitive(installed);
        boost.append(&profile);
        boost.append(&button);
        if !installed {
            boost.append(&widgets::label(
                "ALPHA Boost is unavailable on this desktop",
                "dim-label",
            ));
        }
        let weak = profile.downgrade();
        button.connect_clicked(move |button| {
            if let Some(launcher) = launcher.as_ref() {
                let context = button.display().app_launch_context();
                if let Err(error) = launcher.launch(&[], Some(&context)) {
                    if let Some(profile) = weak.upgrade() {
                        profile.set_label(&format!("Could not open ALPHA Boost. {error}"));
                    }
                }
            }
        });
        page.append(&boost);
        let power = ui::card("Battery and power readings");
        let readings = widgets::label("Reading power telemetry…", "dim-label");
        readings.set_selectable(true);
        readings.set_widget_name("monitor-power-readings");
        power.append(&readings);
        page.append(&power);
        Self {
            page: widgets::scrolled(&page),
            profile,
            readings,
        }
    }

    pub fn update(&self, power: &Power) {
        self.profile.set_label(&format!(
            "Active profile · {}",
            power.profile.as_deref().unwrap_or(UNAVAILABLE)
        ));
        let mut lines = Vec::new();
        match &power.batteries {
            None => lines.push("Battery data · Unavailable".into()),
            Some(batteries) if batteries.is_empty() => lines.push("No battery detected".into()),
            Some(batteries) => {
                for battery in batteries {
                    let name = battery.model.as_deref().unwrap_or(&battery.name);
                    let status = battery.status.as_deref().unwrap_or(UNAVAILABLE);
                    lines.push(format!(
                        "{name} · {status}\nCharge {} · Health {} · Cycles {}\nBattery power {}",
                        widgets::percent(battery.charge),
                        widgets::percent(battery.health),
                        battery
                            .cycles
                            .map_or_else(|| UNAVAILABLE.into(), |cycles| cycles.to_string()),
                        watts(battery.watts)
                    ));
                }
            }
        }
        if power.packages.is_empty() {
            lines.push("CPU package power · Unavailable".into());
        } else {
            lines.extend(
                power
                    .packages
                    .iter()
                    .map(|(name, power)| format!("CPU {name} · {}", watts(*power))),
            );
        }
        self.readings.set_label(&lines.join("\n\n"));
    }
}
