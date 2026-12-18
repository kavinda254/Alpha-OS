use std::io;
use std::rc::Rc;

use adw::prelude::*;
use futures_channel::oneshot;
use gtk::{gio, glib};

use crate::process_control;
use crate::process_rows::Row;
use crate::processes::Process;

pub fn cpu(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{value:.1}%"))
}

pub fn memory(value: Option<u64>) -> String {
    let Some(bytes) = value else {
        return "—".into();
    };
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1024.0 {
        format!("{:.2} GiB", mib / 1024.0)
    } else {
        format!("{mib:.1} MiB")
    }
}

pub fn properties(parent: &adw::ApplicationWindow, row: &Row) {
    let Some(process) = &row.process else { return };
    let stat = &process.stat;
    let details = gtk::ListBox::new();
    details.add_css_class("boxed-list");
    details.set_selection_mode(gtk::SelectionMode::None);
    let exe = process
        .exe
        .as_deref()
        .map_or_else(|| "Unavailable".into(), |path| path.to_string_lossy());
    for (title, value) in [
        ("Name", row.name.clone()),
        ("PID", stat.id.pid.to_string()),
        ("Parent PID", stat.parent.to_string()),
        (
            "User ID",
            process
                .uid
                .map_or_else(|| "Unavailable".into(), |uid| uid.to_string()),
        ),
        ("Status", row.status.into()),
        ("CPU usage", cpu(process.cpu)),
        ("Resident memory", memory(process.ram)),
        ("Nice value", stat.nice.to_string()),
        ("Runtime", row.runtime_label().into()),
        ("Executable", exe.into_owned()),
    ] {
        let label = gtk::Label::builder()
            .label(&value)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.0)
            .build();
        let row = adw::ActionRow::builder().title(title).build();
        row.add_suffix(&label);
        details.append(&row);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_width(340)
        .max_content_height(430)
        .propagate_natural_height(true)
        .child(&details)
        .build();
    let dialog = adw::MessageDialog::new(Some(parent), Some("Process properties"), None);
    dialog.set_extra_child(Some(&scroll));
    dialog.add_response("close", "Close");
    dialog.set_default_response(Some("close"));
    dialog.present();
}

fn perform<T: Send + 'static>(
    parent: &adw::ApplicationWindow,
    task: impl FnOnce() -> io::Result<T> + Send + 'static,
    done: impl FnOnce(&adw::ApplicationWindow, T) + 'static,
) {
    let (send, receive) = oneshot::channel();
    let worker = std::thread::Builder::new()
        .name("alpha-monitor-process-action".into())
        .spawn(move || {
            let _ = send.send(task());
        });
    if let Err(error) = worker {
        message(parent, "Process action failed", &error.to_string());
        return;
    }
    let parent = parent.downgrade();
    glib::MainContext::default().spawn_local(async move {
        if let (Ok(result), Some(parent)) = (receive.await, parent.upgrade()) {
            if !parent.is_visible() {
                return;
            }
            match result {
                Ok(value) => done(&parent, value),
                Err(error) => message(&parent, "Process action failed", &error.to_string()),
            }
        }
    });
}

fn message(parent: &adw::ApplicationWindow, title: &str, body: &str) {
    let dialog = adw::MessageDialog::new(Some(parent), Some(title), Some(body));
    dialog.add_response("close", "Close");
    dialog.set_default_response(Some("close"));
    dialog.present();
}

pub fn open_location(parent: &adw::ApplicationWindow, process: &Process) {
    let id = process.stat.id;
    perform(
        parent,
        move || process_control::executable_location(id),
        |parent, path| {
            let uri = gio::File::for_path(path).uri();
            let context = gtk::prelude::WidgetExt::display(parent).app_launch_context();
            let parent = parent.downgrade();
            gio::AppInfo::launch_default_for_uri_async(
                &uri,
                Some(&context),
                gio::Cancellable::NONE,
                move |result| {
                    if let (Err(error), Some(parent)) = (result, parent.upgrade()) {
                        message(
                            &parent,
                            "Could not open executable location",
                            &error.to_string(),
                        );
                    }
                },
            );
        },
    );
}

pub fn end_task(parent: &adw::ApplicationWindow, process: &Process, update: Rc<dyn Fn()>) {
    let id = process.stat.id;
    let body = format!(
        "Send a termination request to {} (PID {})? Unsaved changes may be lost.",
        process.stat.name, id.pid
    );
    let dialog = adw::MessageDialog::new(Some(parent), Some("End task?"), Some(&body));
    dialog.add_responses(&[("cancel", "Cancel"), ("end", "End Task")]);
    dialog.set_response_appearance("end", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let parent = parent.downgrade();
    dialog.connect_response(Some("end"), move |_, _| {
        if let Some(parent) = parent.upgrade() {
            let update = Rc::clone(&update);
            perform(
                &parent,
                move || process_control::end_task(id),
                move |_, ()| update(),
            );
        }
    });
    dialog.present();
}

pub fn priority(parent: &adw::ApplicationWindow, process: &Process, update: Rc<dyn Fn()>) {
    let id = process.stat.id;
    let body = format!(
        "{} (PID {})\nLower nice values give the process leader higher scheduling priority.",
        process.stat.name, id.pid
    );
    let dialog =
        adw::MessageDialog::new(Some(parent), Some("Change process priority"), Some(&body));
    let nice = gtk::SpinButton::with_range(-20.0, 19.0, 1.0);
    nice.set_value(f64::from(process.stat.nice));
    nice.set_numeric(true);
    nice.update_property(&[gtk::accessible::Property::Label("Nice value")]);
    dialog.set_extra_child(Some(&nice));
    dialog.add_responses(&[("cancel", "Cancel"), ("apply", "Apply")]);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let parent = parent.downgrade();
    dialog.connect_response(Some("apply"), move |_, _| {
        if let Some(parent) = parent.upgrade() {
            nice.update();
            let value = nice.value_as_int();
            let update = Rc::clone(&update);
            perform(
                &parent,
                move || process_control::set_nice(id, value),
                move |_, ()| update(),
            );
        }
    });
    dialog.present();
}
