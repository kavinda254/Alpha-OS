use adw::prelude::*;
use gtk::{gio, glib};
use std::path::Path;

use crate::model::Entry;

const TYPES: &[&str] = &[
    "Any type",
    "Folders",
    "Regular files",
    "Links",
    "Images",
    "Audio",
    "Video",
    "Text",
    "PDF",
];

#[derive(Default)]
pub struct Criteria {
    kind: u32,
    extension: String,
    since: Option<i64>,
    before: Option<i64>,
    minimum: Option<u64>,
    maximum: Option<u64>,
}

impl Criteria {
    pub fn is_active(&self) -> bool {
        self.kind != 0
            || !self.extension.is_empty()
            || self.since.is_some()
            || self.before.is_some()
            || self.minimum.is_some()
            || self.maximum.is_some()
    }

    pub fn matches(&self, entry: &Entry) -> bool {
        let mime = entry.content_type.as_deref().unwrap_or("");
        let type_matches = match self.kind {
            0 => true,
            1 => entry.directory,
            2 => entry.kind == gio::FileType::Regular,
            3 => entry.kind == gio::FileType::SymbolicLink,
            4 => mime.starts_with("image/"),
            5 => mime.starts_with("audio/"),
            6 => mime.starts_with("video/"),
            7 => mime.starts_with("text/"),
            8 => mime == "application/pdf",
            _ => false,
        };
        type_matches
            && (self.extension.is_empty()
                || (!entry.directory
                    && Path::new(entry.search.as_str())
                        .extension()
                        .is_some_and(|extension| extension == self.extension.as_str())))
            && self
                .since
                .is_none_or(|since| entry.modified.is_some_and(|date| date >= since))
            && self
                .before
                .is_none_or(|before| entry.modified.is_some_and(|date| date < before))
            && self
                .minimum
                .is_none_or(|min| entry.size.is_some_and(|size| size >= min))
            && self
                .maximum
                .is_none_or(|max| entry.size.is_some_and(|size| size <= max))
    }
}

fn date(value: &str, end_of_day: bool) -> Result<Option<i64>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let invalid = || "Enter dates as YYYY-MM-DD.".to_string();
    if value.len() != 10 || !value.is_ascii() {
        return Err(invalid());
    }
    let (year, rest) = value.split_once('-').ok_or_else(invalid)?;
    let (month, day) = rest.split_once('-').ok_or_else(invalid)?;
    if year.len() != 4
        || month.len() != 2
        || day.len() != 2
        || ![year, month, day]
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(invalid());
    }
    let start = glib::DateTime::from_local(
        year.parse().map_err(|_| invalid())?,
        month.parse().map_err(|_| invalid())?,
        day.parse().map_err(|_| invalid())?,
        0,
        0,
        0.0,
    )
    .map_err(|_| invalid())?;
    let boundary = if end_of_day {
        start.add_days(1).map_err(|_| invalid())?
    } else {
        start
    };
    Ok(Some(boundary.to_unix()))
}

fn size(value: &str) -> Result<Option<u64>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let suffix = value
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(suffix);
    let invalid = "Enter a whole file size in B, KiB, MiB or GiB.";
    let multiplier = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "kib" => 1024,
        "mib" => 1024 * 1024,
        "gib" => 1024 * 1024 * 1024,
        _ => return Err(invalid.into()),
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|number| number.checked_mul(multiplier))
        .map(Some)
        .ok_or_else(|| invalid.into())
}

pub fn bind(button: &gtk::MenuButton, apply: impl Fn(Criteria) + 'static) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 6);
    panel.add_css_class("files-settings");
    let kind = gtk::DropDown::from_strings(TYPES);
    kind.update_property(&[gtk::accessible::Property::Label("File type")]);
    kind.set_widget_name("files-search-type");
    panel.append(&kind);
    let field = |name, hint, label| {
        let entry = gtk::Entry::builder().placeholder_text(hint).build();
        entry.set_widget_name(name);
        let title = gtk::Label::builder()
            .label(label)
            .xalign(0.0)
            .mnemonic_widget(&entry)
            .build();
        panel.append(&title);
        panel.append(&entry);
        entry
    };
    let extension = field("files-search-extension", "txt", "Extension");
    let since = field("files-search-since", "YYYY-MM-DD", "Modified from");
    let before = field("files-search-before", "YYYY-MM-DD", "Modified through");
    let minimum = field("files-search-minimum", "0 B", "Minimum size");
    let maximum = field("files-search-maximum", "10 MiB", "Maximum size");
    let error = gtk::Label::builder().wrap(true).max_width_chars(30).build();
    error.add_css_class("error");
    panel.append(&error);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let clear = gtk::Button::with_label("Clear");
    clear.set_widget_name("files-search-clear");
    let confirm = alpha_design::button("Apply Filters", true);
    confirm.set_widget_name("files-search-apply");
    buttons.append(&clear);
    buttons.append(&confirm);
    panel.append(&buttons);
    let popover = gtk::Popover::builder().child(&panel).build();
    button.set_popover(Some(&popover));
    let apply = std::rc::Rc::new(apply);
    let weak = popover.downgrade();
    clear.connect_clicked({
        let (kind, extension, since, before, minimum, maximum, error, apply) = (
            kind.clone(),
            extension.clone(),
            since.clone(),
            before.clone(),
            minimum.clone(),
            maximum.clone(),
            error.clone(),
            apply.clone(),
        );
        move |_| {
            kind.set_selected(0);
            for field in [&extension, &since, &before, &minimum, &maximum] {
                field.set_text("");
            }
            error.set_label("");
            apply(Criteria::default());
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
        }
    });
    let parse = move || -> Result<Criteria, String> {
        let criteria = Criteria {
            kind: kind.selected(),
            extension: glib::casefold(extension.text().trim().trim_start_matches('.')).to_string(),
            since: date(&since.text(), false)?,
            before: date(&before.text(), true)?,
            minimum: size(&minimum.text())?,
            maximum: size(&maximum.text())?,
        };
        if matches!((criteria.since, criteria.before), (Some(start), Some(end)) if start >= end)
            || matches!((criteria.minimum, criteria.maximum), (Some(min), Some(max)) if min > max)
        {
            return Err("The start of a range must come before its end.".into());
        }
        Ok(criteria)
    };
    let weak = popover.downgrade();
    confirm.connect_clicked(move |_| match parse() {
        Ok(criteria) => {
            error.set_label("");
            apply(criteria);
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
        }
        Err(message) => error.set_label(&message),
    });
}
