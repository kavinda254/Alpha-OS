use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::{scans, Files};

pub fn text_list(selection: impl IsA<gtk::SelectionModel>) -> gtk::ListView {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        item.set_child(Some(&label));
    });
    factory.connect_bind(|_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let label = item.child().and_downcast::<gtk::Label>().unwrap();
        let text = item.item().and_downcast::<gtk::StringObject>().unwrap();
        label.set_label(&text.string());
        label.set_tooltip_text(Some(&text.string()));
    });
    gtk::ListView::new(Some(selection), Some(factory))
}

pub fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(180)
        .vexpand(true)
        .child(child)
        .build()
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .build()
}

fn note(content: &gtk::Box, skipped: usize) {
    if skipped != 0 {
        content.append(&label(&format!(
            "Skipped {skipped} inaccessible, changed or out-of-scope entries."
        )));
    }
}

fn scan<T: Send + 'static>(
    files: &Rc<Files>,
    title: &str,
    name: &str,
    folder: gio::File,
    work: fn(&gio::File, &gio::Cancellable) -> Result<T, String>,
    display: impl FnOnce(&adw::Window, &gtk::Box, T) + 'static,
) {
    let Some(parent) = files.file_ui.parent() else {
        return;
    };
    let dialog = adw::Window::builder()
        .title(title)
        .transient_for(&parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(570)
        .default_height(420)
        .build();
    dialog.set_widget_name(name);
    let shell = gtk::Box::new(gtk::Orientation::Vertical, 0);
    shell.append(&adw::HeaderBar::new());
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    shell.append(&content);
    dialog.set_content(Some(&shell));
    let title = label(&folder.parse_name());
    title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    title.add_css_class("heading");
    content.append(&title);
    let loading = label("Scanning…");
    content.append(&loading);
    let cancel = gio::Cancellable::new();
    let close = cancel.clone();
    dialog.connect_close_request(move |_| {
        close.cancel();
        glib::Propagation::Proceed
    });
    let destroyed = cancel.clone();
    dialog.connect_destroy(move |_| destroyed.cancel());
    let weak = dialog.downgrade();
    let body = content.downgrade();
    let loading = loading.downgrade();
    dialog.present();
    glib::MainContext::default().spawn_local(async move {
        let stop = cancel.clone();
        let result = gio::spawn_blocking(move || work(&folder, &stop)).await;
        let (Some(dialog), Some(body), Some(loading)) =
            (weak.upgrade(), body.upgrade(), loading.upgrade())
        else {
            return;
        };
        if cancel.is_cancelled() || !dialog.is_visible() {
            return;
        }
        match result {
            Ok(Ok(data)) => {
                body.remove(&loading);
                display(&dialog, &body, data);
            }
            Ok(Err(error)) => loading.set_label(&error),
            Err(_) => loading.set_label("The scan did not finish."),
        }
    });
}

pub fn duplicates(files: &Rc<Files>, folder: gio::File) {
    let owner = Rc::downgrade(files);
    scan(
        files,
        "Duplicate Finder",
        "files-duplicates",
        folder,
        scans::duplicates,
        move |dialog, body, report| {
            note(body, report.skipped);
            if report.groups.is_empty() {
                body.append(&label("No duplicate files found."));
                return;
            }
            let labels: Vec<_> = report
                .groups
                .iter()
                .enumerate()
                .map(|(i, group)| {
                    format!(
                        "Group {} · {} files · {} each",
                        i + 1,
                        group.len(),
                        scans::size(scans::duplicate_size(&group[0]))
                    )
                })
                .collect();
            let labels: Vec<_> = labels.iter().map(String::as_str).collect();
            let groups = gtk::DropDown::from_strings(&labels);
            groups.set_widget_name("files-duplicate-groups");
            groups.update_property(&[gtk::accessible::Property::Label("Duplicate group")]);
            body.append(&groups);
            body.append(&label("Select the copies to move to Trash. Leave at least one file in the group unselected."));
            let rows = gtk::StringList::new(&[]);
            let selection = gtk::MultiSelection::new(Some(rows.clone()));
            let list = text_list(selection.clone());
            list.set_widget_name("files-duplicate-list");
            body.append(&scrolled(&list));
            let trash = gtk::Button::with_label("Move Selected to Trash…");
            trash.add_css_class("destructive-action");
            trash.set_halign(gtk::Align::End);
            trash.set_widget_name("files-trash-duplicates");
            trash.set_sensitive(false);
            body.append(&trash);
            let weak = trash.downgrade();
            selection.connect_selection_changed(move |selection, _, _| {
                let count = selection.selection().size();
                if let Some(trash) = weak.upgrade() {
                    trash.set_sensitive(count > 0 && count < u64::from(selection.n_items()));
                }
            });
            let data = Rc::new(report.groups);
            let fill = {
                let data = data.clone();
                let selection = selection.clone();
                let trash = trash.clone();
                move |groups: &gtk::DropDown| {
                    selection.unselect_all();
                    let entries: Vec<_> = data[groups.selected() as usize]
                        .iter()
                        .map(|file| file.path.to_string_lossy())
                        .collect();
                    let entries: Vec<_> = entries.iter().map(|entry| entry.as_ref()).collect();
                    rows.splice(0, rows.n_items(), &entries);
                    trash.set_sensitive(false);
                }
            };
            fill(&groups);
            groups.connect_selected_notify(fill);
            let dialog = dialog.downgrade();
            let groups = groups.downgrade();
            trash.connect_clicked(move |_| {
                let (Some(dialog), Some(groups)) = (dialog.upgrade(), groups.upgrade()) else {
                    return;
                };
                let group = &data[groups.selected() as usize];
                let (copies, keep): (Vec<_>, Vec<_>) = group
                    .iter()
                    .enumerate()
                    .partition(|(i, _)| selection.is_selected(*i as u32));
                let Some((_, keep)) = keep.first() else {
                    return;
                };
                if copies.is_empty() {
                    return;
                }
                let confirm = adw::MessageDialog::new(
                    Some(&dialog),
                    Some("Move duplicate files to Trash?"),
                    Some(&format!(
                        "Move {} selected files to Trash. One matching copy will be kept at {}.",
                        copies.len(),
                        keep.path.display()
                    )),
                );
                confirm.set_widget_name("files-confirm-duplicates");
                confirm.add_responses(&[("cancel", "Cancel"), ("trash", "Move to Trash")]);
                confirm.set_close_response("cancel");
                confirm.set_default_response(Some("cancel"));
                confirm.set_response_appearance("trash", adw::ResponseAppearance::Destructive);
                let (dialog, owner, keep) = (dialog.downgrade(), owner.clone(), (*keep).clone());
                let copies: Vec<_> = copies.into_iter().map(|(_, copy)| copy.clone()).collect();
                confirm.connect_response(Some("trash"), move |_, _| {
                    if let Some(files) = owner.upgrade() {
                        let (keep, copies) = (keep.clone(), copies.clone());
                        if crate::file_actions::start(
                            &files,
                            "Moving duplicates to Trash…",
                            move |cancel| scans::trash_copies(keep, copies, cancel),
                            |_| {},
                        ) {
                            if let Some(dialog) = dialog.upgrade() {
                                dialog.close();
                            }
                        }
                    }
                });
                confirm.present();
            });
        },
    );
}

pub fn storage(files: &Rc<Files>, folder: gio::File) {
    scan(
        files,
        "Storage Analyzer",
        "files-storage",
        folder,
        scans::usage,
        |_, body, usage| {
            if let Some((capacity, free)) = usage.capacity {
                let used = capacity.saturating_sub(free);
                add_bar(
                    body,
                    &format!(
                        "Volume used · {} of {}",
                        scans::size(used),
                        scans::size(capacity)
                    ),
                    used,
                    capacity,
                );
            }
            let total = label(&format!("Folder disk usage · {}", scans::size(usage.total)));
            total.set_widget_name("files-storage-total");
            body.append(&total);
            note(body, usage.skipped);
            let chart = gtk::Box::new(gtk::Orientation::Vertical, 8);
            for (name, bytes) in usage.top {
                add_bar(
                    &chart,
                    &format!("{} · {}", name.display(), scans::size(bytes)),
                    bytes,
                    usage.total,
                );
            }
            if usage.other != 0 {
                add_bar(
                    &chart,
                    &format!("Other entries · {}", scans::size(usage.other)),
                    usage.other,
                    usage.total,
                );
            }
            body.append(&scrolled(&chart));
        },
    );
}

fn add_bar(chart: &gtk::Box, text: &str, bytes: u64, total: u64) {
    let title = label(text);
    title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    title.set_tooltip_text(Some(text));
    chart.append(&title);
    let fraction = if total == 0 {
        0.0
    } else {
        bytes as f64 / total as f64
    };
    let bar = gtk::ProgressBar::builder().fraction(fraction).build();
    bar.update_property(&[gtk::accessible::Property::Label(text)]);
    chart.append(&bar);
}
