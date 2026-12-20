use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::{
    locations::Location,
    operations::{self as ops, Conflict, Item, Report, Transfer},
    transfers::{Manager, Request},
    Files,
};

const GNOME_CLIPBOARD: &str = "x-special/gnome-copied-files";
const URI_LIST: &str = "text/uri-list";

#[derive(Clone, Copy)]
enum Command {
    NewFolder,
    NewFile,
    Copy,
    Cut,
    Paste,
    KeepBoth,
    Move,
    Rename,
    Trash,
    Restore,
    Delete,
    Properties,
    Path,
    OpenWith,
    Terminal,
    SelectAll,
    BatchRename,
    FolderLabel,
    Checksum,
    Compress,
    Extract,
    CopyOther,
    Peek,
    Shelve,
    IntegratedTerminal,
    Duplicates,
    Storage,
    QuickShare,
    Phone,
    Shield,
    Themes,
    Fusion,
    DefaultManager,
    ExistingManager,
}

const COMMANDS: &[(Command, &str, &str, &str)] = &[
    (
        Command::NewFolder,
        "new-folder",
        "New Folder…",
        "<Control><Shift>n",
    ),
    (Command::NewFile, "new-file", "New File…", ""),
    (Command::Copy, "copy", "Copy", "<Control>c"),
    (Command::Cut, "cut", "Cut", "<Control>x"),
    (Command::Paste, "paste", "Paste", "<Control>v"),
    (
        Command::KeepBoth,
        "paste-keep-both",
        "Paste and Keep Both",
        "",
    ),
    (Command::Move, "move", "Move to Folder…", ""),
    (Command::Rename, "rename", "Rename…", "F2"),
    (Command::Trash, "trash", "Move to Trash", "Delete"),
    (Command::Restore, "restore", "Restore from Trash", ""),
    (
        Command::Delete,
        "delete",
        "Delete Permanently…",
        "<Shift>Delete",
    ),
    (
        Command::Properties,
        "properties",
        "Properties",
        "<Alt>Return",
    ),
    (Command::Path, "copy-path", "Copy Path", ""),
    (Command::OpenWith, "open-with", "Open With…", ""),
    (Command::Terminal, "terminal", "Open in Terminal", ""),
    (Command::SelectAll, "select-all", "Select All", "<Control>a"),
    (
        Command::BatchRename,
        "batch-rename",
        "Smart Rename…",
        "<Shift>F2",
    ),
    (
        Command::FolderLabel,
        "folder-label",
        "Folder Color and Label…",
        "",
    ),
    (
        Command::Checksum,
        "checksum",
        "SHA-256 Checksums…",
        "<Control><Alt>c",
    ),
    (Command::Compress, "compress", "Compress…", ""),
    (Command::Extract, "extract", "Extract Archive…", ""),
    (Command::CopyOther, "copy-other", "Copy to Other Pane", ""),
    (Command::Peek, "peek", "ALPHA Peek", "space"),
    (Command::Shelve, "shelve", "Add to ALPHA Drop", ""),
    (
        Command::IntegratedTerminal,
        "integrated-terminal",
        "Integrated Terminal",
        "",
    ),
    (Command::Duplicates, "duplicates", "Duplicate Finder…", ""),
    (Command::Storage, "storage", "Storage Analyzer…", ""),
    (Command::QuickShare, "quick-share", "Quick Share…", ""),
    (
        Command::Phone,
        "phone",
        "Send to Phone with ALPHA Connect…",
        "",
    ),
    (
        Command::Shield,
        "shield",
        "Secure Folder in ALPHA Shield…",
        "",
    ),
    (Command::Themes, "alpha-themes", "ALPHA Themes…", ""),
    (Command::Fusion, "fusion", "Review with ALPHA Fusion…", ""),
    (
        Command::DefaultManager,
        "default-manager",
        "Default File Manager…",
        "",
    ),
    (
        Command::ExistingManager,
        "existing-manager",
        "Open Folder in Existing File Manager",
        "",
    ),
];

pub fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for range in [0..2, 2..8, 8..11, 11..16, 16..COMMANDS.len()] {
        let group = gio::Menu::new();
        for (_, name, title, _) in &COMMANDS[range] {
            group.append(Some(title), Some(&format!("win.file-{name}")));
        }
        menu.append_section(None, &group);
    }
    menu
}

pub fn shortcuts(view: &gtk::Widget) {
    let shortcuts = gtk::ShortcutController::new();
    shortcuts.set_propagation_phase(gtk::PropagationPhase::Capture);
    for (_, name, _, key) in COMMANDS.iter().filter(|(_, _, _, key)| !key.is_empty()) {
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(key),
            Some(gtk::NamedAction::new(&format!("win.file-{name}"))),
        ));
    }
    view.add_controller(shortcuts);
}

struct ClipboardItems {
    provider: gdk::ContentProvider,
    items: Vec<Item>,
    cut: bool,
}

pub struct FileUi {
    window: glib::WeakRef<adw::ApplicationWindow>,
    overlay: adw::ToastOverlay,
    progress: gtk::Revealer,
    status: gtk::Label,
    cancel: gtk::Button,
    job: RefCell<Option<gio::Cancellable>>,
    closing: Cell<bool>,
    clipboard: RefCell<Option<ClipboardItems>>,
    pub transfers: Rc<Manager>,
    pub(crate) terminal: crate::terminal::Panel,
}

impl FileUi {
    pub fn new(window: &adw::ApplicationWindow, content: &gtk::Box) -> Self {
        let overlay = adw::ToastOverlay::new();
        if let Some(child) = window.content() {
            window.set_content(gtk::Widget::NONE);
            overlay.set_child(Some(&child));
            window.set_content(Some(&overlay));
        }
        let status = gtk::Label::builder().hexpand(true).xalign(0.0).build();
        let cancel = gtk::Button::with_label("Cancel");
        cancel.set_widget_name("files-cancel-operation");
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.add_css_class("files-footer");
        bar.append(&status);
        bar.append(&cancel);
        let progress = gtk::Revealer::new();
        progress.set_child(Some(&bar));
        content.append(&progress);
        Self {
            window: window.downgrade(),
            overlay,
            progress,
            status,
            cancel,
            job: RefCell::new(None),
            closing: Cell::new(false),
            clipboard: RefCell::new(None),
            transfers: Manager::new(),
            terminal: crate::terminal::Panel::new(content),
        }
    }

    pub(crate) fn message(&self, text: &str) {
        self.overlay.add_toast(adw::Toast::new(text));
    }

    pub(crate) fn parent(&self) -> Option<adw::ApplicationWindow> {
        self.window.upgrade()
    }

    pub(crate) fn busy(&self) -> bool {
        self.job.borrow().is_some() || self.transfers.busy()
    }

    fn cancel(&self) {
        if let Some(job) = self.job.borrow().as_ref() {
            job.cancel();
            self.status.set_label("Cancelling…");
            self.cancel.set_sensitive(false);
        }
    }
}

pub fn bind(window: &adw::ApplicationWindow, files: &Rc<Files>) {
    for &(command, name, _, _) in COMMANDS {
        let action = gio::SimpleAction::new(&format!("file-{name}"), None);
        let weak = Rc::downgrade(files);
        action.connect_activate(move |_, _| {
            if let Some(files) = weak.upgrade() {
                run(&files, command);
            }
        });
        window.add_action(&action);
    }
    let weak = Rc::downgrade(files);
    files.file_ui.cancel.connect_clicked(move |_| {
        if let Some(files) = weak.upgrade() {
            files.file_ui.cancel();
        }
    });
    let weak = Rc::downgrade(files);
    window.connect_close_request(move |_| {
        if let Some(files) = weak.upgrade() {
            if files.file_ui.job.borrow().is_some() || files.file_ui.transfers.busy() {
                files.file_ui.closing.set(true);
                files.file_ui.cancel();
                files.file_ui.transfers.cancel_all();
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    });
    let weak = Rc::downgrade(files);
    window.clipboard().connect_changed(move |clipboard| {
        if let Some(files) = weak.upgrade() {
            let replaced = files
                .file_ui
                .clipboard
                .borrow()
                .as_ref()
                .is_some_and(|saved| clipboard.content().as_ref() != Some(&saved.provider));
            if replaced {
                files.file_ui.clipboard.take();
            }
            update(&files);
        }
    });
    let show = gio::SimpleAction::new("show-transfers", None);
    let weak = Rc::downgrade(files);
    show.connect_activate(move |_, _| {
        if let Some(files) = weak.upgrade() {
            files.file_ui.transfers.show();
        }
    });
    window.add_action(&show);
    if let Some(app) = window.application() {
        let status =
            gio::SimpleAction::new_stateful("transfer-status", None, &(0_u32, 0_u32).to_variant());
        app.add_action(&status);
        let show = gio::SimpleAction::new("show-transfers", None);
        let weak_window = window.downgrade();
        show.connect_activate(move |_, _| {
            if let Some(window) = weak_window.upgrade() {
                window.present();
                let _ = WidgetExt::activate_action(&window, "win.show-transfers", None);
            }
        });
        app.add_action(&show);
        let weak = Rc::downgrade(files);
        files.file_ui.transfers.connect_changed(move || {
            if let Some(files) = weak.upgrade() {
                let counts = files.file_ui.transfers.counts().to_variant();
                if status.state().as_ref() != Some(&counts) {
                    status.set_state(&counts);
                }
                update(&files);
            }
        });
    }
}

pub fn island_setting() -> Option<gtk::CheckButton> {
    let schema = gio::SettingsSchemaSource::default()?.lookup("org.alpha.desktop", true)?;
    let key = "files-transfers-in-island";
    if !schema.has_key(key) {
        return None;
    }
    let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
    let control = gtk::CheckButton::with_label("Show transfers in ALPHA Island");
    control.set_widget_name("files-transfers-island");
    settings.bind(key, &control, "active").build();
    Some(control)
}

pub fn update(files: &Files) {
    let Some(window) = files.file_ui.window.upgrade() else {
        return;
    };
    let browser = files.active();
    let count = browser
        .as_ref()
        .map_or(0, |view| view.selection.selection().size());
    let local = browser
        .as_ref()
        .is_some_and(|view| view.destination().is_some());
    let trash = browser.as_ref().is_some_and(
        |view| matches!(view.location(), Location::Folder(file) if file.has_uri_scheme("trash")),
    );
    let can_restore = trash
        && count > 0
        && browser.as_ref().is_some_and(|view| {
            view.selected()
                .iter()
                .all(|item| ops::restorable(&item.file))
        });
    let formats = window.clipboard().formats();
    let paste = formats.contain_mime_type(GNOME_CLIPBOARD) || formats.contain_mime_type(URI_LIST);
    let idle = files.file_ui.job.borrow().is_none();
    let can_change_files = idle && !files.file_ui.transfers.busy();
    for &(command, name, _, _) in COMMANDS {
        let enabled = match command {
            Command::NewFolder | Command::NewFile => local && can_change_files,
            Command::Terminal => local,
            Command::IntegratedTerminal => local || files.file_ui.terminal.is_open(),
            Command::Duplicates | Command::Storage => local,
            Command::QuickShare | Command::Phone => {
                local
                    && count == 1
                    && browser
                        .as_ref()
                        .is_some_and(|view| view.has_selected_regular_file())
            }
            Command::Shield | Command::Themes | Command::DefaultManager => true,
            Command::ExistingManager => local,
            Command::Fusion => {
                local
                    && count == 1
                    && browser.as_ref().is_some_and(|view| {
                        view.has_selected_regular_file()
                            && view
                                .selected()
                                .first()
                                .and_then(|item| item.file.path())
                                .is_some_and(|path| crate::desktop::reviewable(&path))
                    })
            }
            Command::Cut | Command::Move => local && count > 0,
            Command::Trash => local && count > 0 && can_change_files,
            Command::Copy => count > 0 && !trash,
            Command::Path => count > 0,
            Command::Rename => local && count > 0 && can_change_files,
            Command::BatchRename => local && count > 0 && can_change_files,
            Command::FolderLabel => {
                count == 1
                    && browser.as_ref().is_some_and(|browser| {
                        browser.selected().first().is_some_and(|item| {
                            item.directory && !crate::desktop::shield_path(&item.file)
                        })
                    })
            }
            Command::Compress => local && count > 0 && can_change_files,
            Command::Extract => local && count == 1 && can_change_files,
            Command::Checksum => local && count > 0 && can_change_files,
            Command::CopyOther => local && count > 0 && other_destination(files).is_some(),
            Command::Peek | Command::Shelve => count > 0,
            Command::Paste | Command::KeepBoth => local && paste,
            Command::Restore => can_restore && can_change_files,
            Command::Delete => (local || trash) && count > 0 && can_change_files,
            Command::Properties | Command::OpenWith => count == 1,
            Command::SelectAll => browser
                .as_ref()
                .is_some_and(|view| view.selection.n_items() > 0),
        };
        if let Some(action) = window
            .lookup_action(&format!("file-{name}"))
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(enabled && idle);
        }
    }
}

fn run(files: &Rc<Files>, command: Command) {
    let Some(window) = files.file_ui.window.upgrade() else {
        return;
    };
    let Some(browser) = files.active() else {
        return;
    };
    let items = browser.selected();
    let destination = browser.destination();
    let weak = Rc::downgrade(files);
    match command {
        Command::NewFolder | Command::NewFile => {
            let Some(destination) = destination else {
                return;
            };
            let directory = matches!(command, Command::NewFolder);
            let title = if directory { "New folder" } else { "New file" };
            prompt(&window, title, "Name", "", "Create", move |name| {
                if let Some(files) = weak.upgrade() {
                    let destination = destination.clone();
                    one(&files, "Creating…", &name.clone(), move |cancel| {
                        ops::create(&destination, &name, directory, cancel)
                    });
                }
            });
        }
        Command::Rename => {
            if items.len() > 1 {
                batch_rename(files, items);
                return;
            }
            let Some(item) = items.into_iter().next() else {
                return;
            };
            let Some(name) = item.file.basename() else {
                return;
            };
            let Some(name) = name.to_str() else {
                files.file_ui.message("This name cannot be edited as text.");
                return;
            };
            prompt(&window, "Rename", "Name", name, "Rename", move |name| {
                if let Some(files) = weak.upgrade() {
                    let item = item.clone();
                    one(&files, "Renaming…", &name.clone(), move |cancel| {
                        ops::rename(&item, &name, cancel)
                    });
                }
            });
        }
        Command::BatchRename => batch_rename(files, items),
        Command::FolderLabel => {
            if let Some(item) = items.first() {
                decorate(files, &item.file);
            }
        }
        Command::Checksum => checksums(files, items),
        Command::Compress => {
            if let Some(folder) = destination {
                prompt(
                    &window,
                    "Compress",
                    "Archive name",
                    "Archive.zip",
                    "Compress",
                    move |name| {
                        let Some(files) = weak.upgrade() else { return };
                        let (folder, items) = (folder.clone(), items.clone());
                        one(&files, "Compressing…", &name.clone(), move |cancel| {
                            ops::archives::compress(&items, &folder, &name, cancel)
                        });
                    },
                );
            }
        }
        Command::Extract => {
            if let (Some(folder), Some(item)) = (destination, items.into_iter().next()) {
                let basename = item.file.basename().unwrap_or_default();
                let label = basename.to_string_lossy();
                let lower = label.to_ascii_lowercase();
                let initial = [
                    ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".zip", ".tar", ".tgz",
                ]
                .iter()
                .find(|suffix| lower.ends_with(**suffix))
                .map_or(label.as_ref(), |suffix| {
                    &label[..label.len() - suffix.len()]
                });
                let initial = if initial.is_empty() || initial == label {
                    "Extracted"
                } else {
                    initial
                };
                prompt(
                    &window,
                    "Extract archive",
                    "Destination folder name",
                    initial,
                    "Extract",
                    move |name| {
                        let Some(files) = weak.upgrade() else { return };
                        let (folder, item) = (folder.clone(), item.clone());
                        one(&files, "Extracting…", &name.clone(), move |cancel| {
                            ops::archives::extract(&item, &folder, &name, cancel)
                        });
                    },
                );
            }
        }
        Command::CopyOther => {
            if let Some(folder) = other_destination(files) {
                transfer(files, items, folder, Transfer::Copy, Conflict::Ask, |_| {});
            }
        }
        Command::Peek => crate::peek::show(&window, items),
        Command::Shelve => files.open_shelf(true),
        Command::Copy | Command::Cut => {
            let cut = matches!(command, Command::Cut);
            let paths: Vec<_> = items.iter().map(|item| item.file.clone()).collect();
            let provider = provider(&paths, cut);
            if let Err(error) = window.clipboard().set_content(Some(&provider)) {
                files
                    .file_ui
                    .message(&format!("Could not set the clipboard. {error}"));
            } else {
                files.file_ui.clipboard.replace(Some(ClipboardItems {
                    provider,
                    items,
                    cut,
                }));
                files.file_ui.message(if cut {
                    "Ready to move on paste"
                } else {
                    "Ready to copy on paste"
                });
            }
        }
        Command::Paste | Command::KeepBoth => {
            if let Some(destination) = destination {
                let conflict = if matches!(command, Command::KeepBoth) {
                    Conflict::KeepBoth
                } else {
                    Conflict::Ask
                };
                paste(files, &window.clipboard(), destination, conflict);
            }
        }
        Command::Move => {
            let Some(folder) = destination else { return };
            let initial = folder
                .path()
                .and_then(|path| path.into_os_string().into_string().ok())
                .unwrap_or_else(|| folder.uri().to_string());
            let current = Location::Folder(folder);
            prompt(
                &window,
                "Move to folder",
                "Destination path",
                &initial,
                "Move",
                move |path| {
                    let Some(files) = weak.upgrade() else { return };
                    if let Some(Location::Folder(folder)) = Location::from_address(&path, &current)
                    {
                        transfer(
                            &files,
                            items.clone(),
                            folder,
                            Transfer::Move,
                            Conflict::Ask,
                            |_| {},
                        );
                    } else {
                        files.file_ui.message("Enter the destination folder path.");
                    }
                },
            );
        }
        Command::Trash => batch(files, "Moving to Trash…", items, ops::trash),
        Command::Restore => batch(files, "Restoring…", items, ops::restore),
        Command::Delete => confirm_delete(files, &window, items),
        Command::Properties => {
            if let Some(item) = items.into_iter().next() {
                show_properties(files, item);
            }
        }
        Command::Path => {
            let paths = items
                .iter()
                .map(|item| {
                    item.file
                        .path()
                        .and_then(|path| path.into_os_string().into_string().ok())
                        .unwrap_or_else(|| item.file.uri().to_string())
                })
                .collect::<Vec<_>>();
            window.clipboard().set_text(&paths.join("\n"));
            files.file_ui.message("Path copied");
        }
        Command::OpenWith => {
            if let Some(item) = items.into_iter().next() {
                if item.file.basename().is_some_and(|path| crate::desktop::reviewable(&path)) {
                    if let Err(error) = crate::desktop::review(&item.file) {
                        files.file_ui.message(&error);
                    }
                } else {
                    open_with(&window, &item.file, files);
                }
            }
        }
        Command::Terminal => {
            if let Some(mut folder) = destination {
                if let [item] = items.as_slice() {
                    folder = item.file.clone();
                }
                glib::MainContext::default().spawn_local(async move {
                    let outcome = gio::spawn_blocking(move || terminal(&folder)).await;
                    if let (Some(files), Ok(Err(error))) = (weak.upgrade(), outcome) {
                        files
                            .file_ui
                            .message(&format!("Could not open a terminal. {error}"));
                    }
                });
            }
        }
        Command::IntegratedTerminal => {
            let path = destination.and_then(|folder| folder.path());
            if let Err(error) = files
                .file_ui
                .terminal
                .toggle(path.as_deref(), browser.search.upcast_ref())
            {
                files.file_ui.message(&error);
            }
            update(files);
        }
        Command::Duplicates => {
            if let Some(folder) = destination {
                crate::scan_ui::duplicates(files, folder);
            }
        }
        Command::Storage => {
            if let Some(folder) = destination {
                crate::scan_ui::storage(files, folder);
            }
        }
        Command::QuickShare => {
            if let [item] = items.as_slice() {
                crate::share::open(&window, item.clone());
            }
        }
        Command::Phone
        | Command::Shield
        | Command::Themes
        | Command::Fusion
        | Command::ExistingManager
        | Command::DefaultManager => {
            let result = match command {
                Command::Phone => items.first().map(crate::desktop::send_phone),
                Command::Shield => {
                    Some(crate::desktop::launch("alpha-standard-shield.desktop", &[]))
                }
                Command::Themes => {
                    Some(crate::desktop::launch("alpha-standard-themes.desktop", &[]))
                }
                Command::Fusion => items.first().map(|item| crate::desktop::review(&item.file)),
                Command::ExistingManager => destination.map(crate::desktop::open_fallback),
                Command::DefaultManager => {
                    crate::desktop::default_dialog(files);
                    None
                }
                _ => unreachable!(),
            };
            if let Some(Err(error)) = result {
                files.file_ui.message(&error);
            }
        }
        Command::SelectAll => {
            browser.selection.select_all();
        }
    }
}

pub fn provider(files: &[gio::File], cut: bool) -> gdk::ContentProvider {
    let uris: Vec<_> = files.iter().map(|file| file.uri().to_string()).collect();
    let operation = if cut { "cut" } else { "copy" };
    gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(files).to_value()),
        gdk::ContentProvider::for_bytes(
            GNOME_CLIPBOARD,
            &glib::Bytes::from_owned(format!("{operation}\n{}\n", uris.join("\n")).into_bytes()),
        ),
        gdk::ContentProvider::for_bytes(
            URI_LIST,
            &glib::Bytes::from_owned(format!("{}\r\n", uris.join("\r\n")).into_bytes()),
        ),
    ])
}

fn paste(files: &Rc<Files>, clipboard: &gdk::Clipboard, folder: gio::File, conflict: Conflict) {
    if let Some(saved) = files.file_ui.clipboard.borrow().as_ref() {
        if clipboard.content().as_ref() == Some(&saved.provider) {
            let kind = if saved.cut {
                Transfer::Move
            } else {
                Transfer::Copy
            };
            let clear = saved
                .cut
                .then(|| (clipboard.clone(), saved.provider.clone()));
            let count = saved.items.len();
            transfer(
                files,
                saved.items.clone(),
                folder,
                kind,
                conflict,
                move |report| {
                    if let Some((clipboard, provider)) = clear {
                        if report.done == count && clipboard.content().as_ref() == Some(&provider) {
                            let _ = clipboard.set_content(gdk::ContentProvider::NONE);
                        }
                    }
                },
            );
            return;
        }
    }
    let weak = Rc::downgrade(files);
    let clipboard = clipboard.clone();
    glib::MainContext::default().spawn_local(async move {
        let outcome = read_clipboard(&clipboard).await;
        if let Some(files) = weak.upgrade() {
            match outcome {
                Ok((items, kind)) => {
                    transfer(&files, items, folder, kind, conflict, |_| {});
                }
                Err(error) => files.file_ui.message(&format!("Could not paste. {error}")),
            }
        }
    });
}

async fn read_clipboard(clipboard: &gdk::Clipboard) -> Result<(Vec<Item>, Transfer), String> {
    let (stream, mime) = clipboard
        .read_future(&[GNOME_CLIPBOARD, URI_LIST], glib::Priority::DEFAULT)
        .await
        .map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(65536, glib::Priority::DEFAULT)
            .await
            .map_err(|error| error.to_string())?;
        if chunk.is_empty() {
            break;
        }
        if data.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err("The clipboard list is too large.".into());
        }
        data.extend_from_slice(&chunk);
    }
    parse_clipboard(
        std::str::from_utf8(&data).map_err(|error| error.to_string())?,
        mime.as_str(),
    )
}

fn parse_clipboard(text: &str, mime: &str) -> Result<(Vec<Item>, Transfer), String> {
    let mut lines = text.lines();
    let kind = if mime == GNOME_CLIPBOARD {
        match lines.next() {
            Some("cut") => Transfer::Move,
            Some("copy") => Transfer::Copy,
            _ => return Err("Unknown clipboard file operation.".into()),
        }
    } else {
        Transfer::Copy
    };
    let mut items = Vec::<Item>::new();
    for line in lines
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        if glib::Uri::parse_scheme(line).as_deref() != Some("file") {
            return Err("Paste accepts local file URIs.".into());
        }
        let file = gio::File::for_uri(line);
        if file.path().is_none() {
            return Err("Paste accepts local file URIs.".into());
        }
        if !items.iter().any(|item| item.file.equal(&file)) {
            items.push(Item::new(file));
        }
    }
    if items.is_empty() {
        return Err("The clipboard has no files.".into());
    }
    Ok((items, kind))
}

pub fn drop_files(
    files: &Rc<Files>,
    sources: crate::browser::DropItems,
    folder: gio::File,
) -> bool {
    match sources {
        crate::browser::DropItems::Files(sources) => {
            if sources.is_empty() || sources.iter().any(|file| file.path().is_none()) {
                return false;
            }
            let items = sources.into_iter().map(Item::new).collect();
            transfer(files, items, folder, Transfer::Copy, Conflict::Ask, |_| {})
        }
        crate::browser::DropItems::Shelf(payload) => {
            let (sources, items): (Vec<_>, Vec<_>) = payload
                .entries
                .into_iter()
                .map(|(id, item)| ((id, item.file.clone()), item))
                .unzip();
            let shelf = files.shelf.borrow().as_ref().map(Rc::downgrade);
            transfer(
                files,
                items,
                folder,
                payload.kind,
                Conflict::Ask,
                move |report| {
                    if payload.kind == Transfer::Move {
                        if let Some(shelf) = shelf.and_then(|shelf| shelf.upgrade()) {
                            shelf.finish_move(&sources, report);
                        }
                    }
                },
            )
        }
    }
}

fn transfer(
    files: &Rc<Files>,
    items: Vec<Item>,
    folder: gio::File,
    kind: Transfer,
    conflict: Conflict,
    finished: impl FnOnce(&Report) + 'static,
) -> bool {
    let ui = &files.file_ui;
    if ui.job.borrow().is_some() || ui.closing.get() {
        ui.message("Wait for the current file operation to finish.");
        return false;
    }
    let weak = Rc::downgrade(files);
    ui.transfers.enqueue(
        Request {
            items,
            destination: folder,
            kind,
            conflict,
        },
        move |report| {
            finished(report);
            if let Some(files) = weak.upgrade() {
                if files.file_ui.closing.get() {
                    close_if_idle(&files);
                } else {
                    if report.failed > 0 {
                        let toast = adw::Toast::new("A transfer finished with errors");
                        toast.set_button_label(Some("Show Transfers"));
                        toast.set_action_name(Some("win.show-transfers"));
                        files.file_ui.overlay.add_toast(toast);
                    }
                    refresh_browsers(&files);
                }
            }
        },
    );
    true
}

fn batch(
    files: &Rc<Files>,
    label: &str,
    items: Vec<Item>,
    run: fn(&Item, &gio::Cancellable) -> Result<(), String>,
) {
    start(
        files,
        label,
        move |cancel| ops::batch(&items, cancel, run),
        |_| {},
    );
}

fn one(
    files: &Rc<Files>,
    label: &str,
    name: &str,
    run: impl FnOnce(&gio::Cancellable) -> Result<(), String> + Send + 'static,
) {
    let name = name.to_owned();
    start(
        files,
        label,
        move |cancel| {
            let mut report = Report::default();
            report.record(name, run(cancel));
            report
        },
        |_| {},
    );
}

pub(crate) fn start(
    files: &Rc<Files>,
    label: &str,
    work: impl FnOnce(&gio::Cancellable) -> Report + Send + 'static,
    finished: impl FnOnce(&Report) + 'static,
) -> bool {
    let ui = &files.file_ui;
    if ui.job.borrow().is_some() || ui.transfers.busy() {
        ui.message("Another file operation is in progress.");
        return false;
    }
    let cancel = gio::Cancellable::new();
    ui.job.replace(Some(cancel.clone()));
    ui.status.set_label(label);
    ui.cancel.set_sensitive(true);
    ui.progress.set_reveal_child(true);
    update(files);
    let weak = Rc::downgrade(files);
    glib::MainContext::default().spawn_local(async move {
        let report = gio::spawn_blocking(move || work(&cancel)).await;
        let Some(files) = weak.upgrade() else { return };
        let ui = &files.file_ui;
        ui.job.take();
        ui.progress.set_reveal_child(false);
        if let Ok(report) = report {
            finished(&report);
            if !ui.closing.get() {
                show_report(ui, &report);
            }
        } else {
            ui.message("The file operation did not finish.");
        }
        if ui.closing.get() {
            close_if_idle(&files);
        } else {
            refresh_browsers(&files);
        }
    });
    true
}

fn close_if_idle(files: &Files) {
    let ui = &files.file_ui;
    if ui.job.borrow().is_none() && !ui.transfers.busy() {
        let window = ui.window.clone();
        glib::idle_add_local_once(move || {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
    }
}

fn refresh_browsers(files: &Files) {
    for browser in files.browsers(true) {
        browser.reload();
    }
    update(files);
}

fn other_destination(files: &Files) -> Option<gio::File> {
    let (_, tab) = files.current_tab()?;
    if tab.right_active.get() {
        tab.left.destination()
    } else {
        tab.right.borrow().as_ref()?.destination()
    }
}

fn batch_rename(files: &Rc<Files>, items: Vec<Item>) {
    let Some(window) = files.file_ui.parent() else {
        return;
    };
    let dialog = adw::MessageDialog::new(
        Some(&window),
        Some("Smart Rename"),
        Some("Use {name} for the original stem, {ext} for the extension with its dot, and {number} for the sequence."),
    );
    dialog.set_widget_name("files-batch-rename");
    let field = gtk::Entry::builder()
        .text("File-{number}{ext}")
        .placeholder_text("Filename pattern")
        .activates_default(true)
        .max_length(255)
        .build();
    field.set_widget_name("files-rename-pattern");
    field.update_property(&[gtk::accessible::Property::Label("Filename pattern")]);
    let rows = gtk::StringList::new(&[]);
    let preview = crate::scan_ui::text_list(gtk::NoSelection::new(Some(rows.clone())));
    preview.set_widget_name("files-batch-preview");
    let error = gtk::Label::builder().wrap(true).xalign(0.0).build();
    error.add_css_class("error");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&field);
    content.append(&error);
    content.append(&crate::scan_ui::scrolled(&preview));
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[("cancel", "Cancel"), ("rename", "Rename")]);
    dialog.set_close_response("cancel");
    dialog.set_default_response(Some("rename"));
    let weak = dialog.downgrade();
    let items = Rc::new(items);
    let preview_items = items.clone();
    let update_preview = move |field: &gtk::Entry| {
        let Some(dialog) = weak.upgrade() else { return };
        let names = ops::patterned_names(&preview_items, &field.text());
        dialog.set_response_enabled("rename", names.is_ok());
        match names {
            Ok(names) => {
                let lines: Vec<_> = preview_items
                    .iter()
                    .zip(&names)
                    .map(|(item, target)| {
                        format!(
                            "{} → {}",
                            item.file.basename().unwrap_or_default().to_string_lossy(),
                            target.to_string_lossy()
                        )
                    })
                    .collect();
                let lines: Vec<_> = lines.iter().map(String::as_str).collect();
                rows.splice(0, rows.n_items(), &lines);
                error.set_label("");
            }
            Err(message) => {
                rows.splice(0, rows.n_items(), &[]);
                error.set_label(&message);
            }
        }
    };
    update_preview(&field);
    field.connect_changed(update_preview);
    let weak = Rc::downgrade(files);
    dialog.connect_response(Some("rename"), move |_, _| {
        let Some(files) = weak.upgrade() else { return };
        let pattern = field.text().to_string();
        let items = items.as_ref().clone();
        one(&files, "Renaming…", "Selection", move |cancel| {
            let names = ops::patterned_names(&items, &pattern)?;
            ops::batch_rename(&items, &names, cancel)
        });
    });
    dialog.present();
}

fn decorate(files: &Rc<Files>, folder: &gio::File) {
    let Some(window) = files.file_ui.parent() else {
        return;
    };
    if !crate::preferences::persistable(folder) {
        files
            .file_ui
            .message("This folder cannot be saved in preferences.");
        return;
    }
    let (label, color) = files.preferences.decoration(folder);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let field = gtk::Entry::builder()
        .text(label)
        .placeholder_text("Folder label")
        .max_length(80)
        .build();
    field.set_widget_name("files-folder-tag");
    field.update_property(&[gtk::accessible::Property::Label("Folder label")]);
    let colors: Vec<_> = crate::preferences::COLORS
        .iter()
        .map(|option| option.0)
        .collect();
    let select = gtk::DropDown::from_strings(&colors);
    select.set_widget_name("files-folder-color");
    select.set_selected(color as u32);
    select.update_property(&[gtk::accessible::Property::Label("Folder color")]);
    content.append(&field);
    content.append(&select);
    let dialog = adw::MessageDialog::new(Some(&window), Some("Folder color and label"), None);
    dialog.set_widget_name("files-folder-decoration");
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[("cancel", "Cancel"), ("save", "Save")]);
    dialog.set_close_response("cancel");
    dialog.set_default_response(Some("save"));
    let weak = Rc::downgrade(files);
    let folder = folder.clone();
    dialog.connect_response(Some("save"), move |_, _| {
        let Some(files) = weak.upgrade() else { return };
        match files
            .preferences
            .decorate(&folder, &field.text(), select.selected() as usize)
        {
            Ok(()) => {
                crate::sidebar::rebuild(&files);
                refresh_browsers(&files);
            }
            Err(error) => files
                .file_ui
                .message(&format!("Could not save the folder label. {error}")),
        }
    });
    dialog.present();
}

fn checksums(files: &Rc<Files>, items: Vec<Item>) {
    use std::sync::{Arc, Mutex};
    let output = Arc::new(Mutex::new(Vec::new()));
    let results = Arc::clone(&output);
    let weak = Rc::downgrade(files);
    start(
        files,
        "Calculating checksums…",
        move |cancel| {
            ops::batch(&items, cancel, |item, cancel| {
                let digest = ops::checksum(item, cancel)?;
                output
                    .lock()
                    .unwrap()
                    .push(format!("{digest}  {}", item.file.parse_name()));
                Ok(())
            })
        },
        move |report| {
            let Some(files) = weak.upgrade() else { return };
            if report.cancelled || files.file_ui.closing.get() || report.done == 0 {
                return;
            }
            let Some(window) = files.file_ui.parent() else {
                return;
            };
            let text = std::mem::take(&mut *results.lock().unwrap()).join("\n");
            let view = gtk::TextView::builder()
                .editable(false)
                .monospace(true)
                .wrap_mode(gtk::WrapMode::Char)
                .build();
            view.set_widget_name("files-checksums-text");
            view.buffer().set_text(&text);
            let scroll = gtk::ScrolledWindow::builder()
                .min_content_height(150)
                .min_content_width(260)
                .child(&view)
                .build();
            let dialog = adw::MessageDialog::new(Some(&window), Some("SHA-256 checksums"), None);
            dialog.set_widget_name("files-checksums");
            dialog.set_extra_child(Some(&scroll));
            dialog.add_responses(&[("close", "Close"), ("copy", "Copy Checksums")]);
            dialog.set_close_response("close");
            dialog.set_default_response(Some("close"));
            dialog.connect_response(Some("copy"), move |dialog, _| {
                dialog.clipboard().set_text(&text)
            });
            dialog.present();
        },
    );
}

fn show_report(ui: &FileUi, report: &Report) {
    let title = if report.cancelled {
        "Operation cancelled"
    } else {
        "File operation complete"
    };
    if report.failed == 0 {
        ui.message(&format!("{title} · {} completed", report.done));
    } else if let Some(window) = ui.window.upgrade() {
        let body = format!(
            "{} completed · {} skipped or failed\n\n{}",
            report.done,
            report.failed,
            report.details.join("\n")
        );
        let dialog = adw::MessageDialog::new(
            Some(&window),
            Some("Some items could not be processed"),
            Some(&body),
        );
        dialog.set_widget_name("files-operation-results");
        dialog.add_response("close", "Close");
        dialog.set_close_response("close");
        dialog.present();
    }
}

pub(crate) fn prompt(
    window: &adw::ApplicationWindow,
    title: &str,
    field: &str,
    text: &str,
    label: &str,
    apply: impl Fn(String) + 'static,
) {
    let dialog = adw::MessageDialog::new(Some(window), Some(title), None);
    dialog.set_widget_name("files-name-dialog");
    let entry = gtk::Entry::builder()
        .text(text)
        .activates_default(true)
        .build();
    entry.set_widget_name("files-operation-name");
    entry.update_property(&[gtk::accessible::Property::Label(field)]);
    dialog.set_extra_child(Some(&entry));
    dialog.add_responses(&[("cancel", "Cancel"), ("apply", label)]);
    dialog.set_close_response("cancel");
    dialog.set_default_response(Some("apply"));
    dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("apply", !entry.text().is_empty());
    let weak = dialog.downgrade();
    entry.connect_changed(move |entry| {
        if let Some(dialog) = weak.upgrade() {
            dialog.set_response_enabled("apply", !entry.text().is_empty());
        }
    });
    dialog.connect_response(Some("apply"), move |dialog, _| {
        if let Some(entry) = dialog.extra_child().and_downcast::<gtk::Entry>() {
            apply(entry.text().to_string());
        }
    });
    dialog.present();
    entry.grab_focus();
    entry.select_region(0, -1);
}

fn confirm_delete(files: &Rc<Files>, window: &adw::ApplicationWindow, items: Vec<Item>) {
    let paths: Vec<_> = items
        .iter()
        .take(5)
        .map(|item| item.file.parse_name().to_string())
        .collect();
    let mut body = format!("Delete {} selected item(s), including any contents of folders? This cannot be undone.\n\n{}", items.len(), paths.join("\n"));
    if items.len() > paths.len() {
        body.push_str(&format!("\nAnd {} more", items.len() - paths.len()));
    }
    let dialog = adw::MessageDialog::new(Some(window), Some("Delete permanently?"), Some(&body));
    dialog.set_widget_name("files-confirm-delete");
    dialog.add_responses(&[("cancel", "Cancel"), ("delete", "Delete Permanently")]);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    let weak = Rc::downgrade(files);
    dialog.connect_response(Some("delete"), move |_, _| {
        if let Some(files) = weak.upgrade() {
            batch(&files, "Deleting…", items.clone(), ops::delete);
        }
    });
    dialog.present();
}

fn show_properties(files: &Rc<Files>, item: Item) {
    let weak = Rc::downgrade(files);
    let source = item.clone();
    glib::MainContext::default().spawn_local(async move {
        let result =
            gio::spawn_blocking(move || ops::properties(&source, &gio::Cancellable::new())).await;
        let Some(files) = weak.upgrade() else { return };
        let Some(window) = files.file_ui.window.upgrade() else {
            return;
        };
        let properties = match result {
            Ok(Ok(properties)) => properties,
            Ok(Err(error)) => {
                files
                    .file_ui
                    .message(&format!("Could not read properties. {error}"));
                return;
            }
            Err(_) => {
                files.file_ui.message("Could not read properties.");
                return;
            }
        };
        let dialog =
            adw::MessageDialog::new(Some(&window), Some("Properties"), Some(&properties.text));
        dialog.set_widget_name("files-properties");
        dialog.add_response("close", "Close");
        dialog.set_close_response("close");
        dialog.set_default_response(Some("close"));
        if let Some(mode) = properties.mode {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let label = gtk::Label::new(Some("Permissions (octal)"));
            let entry = gtk::Entry::builder()
                .text(format!("{:03o}", mode & 0o777))
                .width_chars(3)
                .max_length(3)
                .build();
            entry.set_widget_name("files-permissions-mode");
            entry.update_property(&[gtk::accessible::Property::Label("Permissions (octal)")]);
            row.append(&label);
            row.append(&entry);
            dialog.set_extra_child(Some(&row));
            dialog.add_response("apply", "Apply Permissions");
            let weak = Rc::downgrade(&files);
            dialog.connect_response(Some("apply"), move |_, _| {
                if let Some(files) = weak.upgrade() {
                    match u32::from_str_radix(&entry.text(), 8) {
                        Ok(mode) if entry.text_length() == 3 => {
                            let item = item.clone();
                            let properties = properties.clone();
                            one(
                                &files,
                                "Changing permissions…",
                                &item.file.parse_name(),
                                move |cancel| ops::permissions(&item, &properties, mode, cancel),
                            );
                        }
                        _ => files
                            .file_ui
                            .message("Enter three octal digits from 000 through 777."),
                    }
                }
            });
        }
        dialog.present();
    });
}

fn open_with(window: &adw::ApplicationWindow, file: &gio::File, files: &Rc<Files>) {
    let window = window.downgrade();
    let file = file.clone();
    let weak = Rc::downgrade(files);
    glib::MainContext::default().spawn_local(async move {
        let info = file
            .query_info_future(
                "standard::content-type",
                gio::FileQueryInfoFlags::NONE,
                glib::Priority::DEFAULT,
            )
            .await;
        let (Some(window), Some(files)) = (window.upgrade(), weak.upgrade()) else {
            return;
        };
        let content = match info {
            Ok(info) => info
                .content_type()
                .unwrap_or_else(|| "application/octet-stream".into()),
            Err(error) => {
                files
                    .file_ui
                    .message(&format!("Could not read the file type. {error}"));
                return;
            }
        };
        let mut apps = gio::AppInfo::all_for_type(&content);
        if let Some(default) = gio::AppInfo::default_for_type(&content, file.path().is_none()) {
            apps.retain(|app| !app.equal(&default));
            apps.insert(0, default);
        }
        if apps.is_empty() {
            apps = gio::AppInfo::all()
                .into_iter()
                .filter(|app| {
                    app.should_show()
                        && (app.supports_uris() || (file.path().is_some() && app.supports_files()))
                })
                .collect();
        }
        if apps.is_empty() {
            files
                .file_ui
                .message("No applications are available for this file.");
            return;
        }
        let names: Vec<_> = apps.iter().map(|app| app.display_name()).collect();
        let names: Vec<_> = names.iter().map(|name| name.as_str()).collect();
        let choices = gtk::DropDown::from_strings(&names);
        choices.set_enable_search(true);
        choices.update_property(&[gtk::accessible::Property::Label("Application")]);
        let dialog = adw::MessageDialog::new(Some(&window), Some("Open with"), None);
        dialog.set_widget_name("files-open-with");
        dialog.set_extra_child(Some(&choices));
        dialog.add_responses(&[("cancel", "Cancel"), ("open", "Open")]);
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("open"));
        dialog.connect_response(Some("open"), move |dialog, _| {
            if let Some(app) = apps.get(choices.selected() as usize) {
                let context = gtk::prelude::WidgetExt::display(dialog).app_launch_context();
                match app.launch(std::slice::from_ref(&file), Some(&context)) {
                    Ok(()) if crate::preferences::persistable(&file) => {
                        gtk::RecentManager::default().add_item(&file.uri());
                    }
                    Ok(()) => {}
                    Err(error) => {
                        if let Some(files) = weak.upgrade() {
                            files
                                .file_ui
                                .message(&format!("Could not open file. {error}"));
                        }
                    }
                }
            }
        });
        dialog.present();
    });
}

fn terminal(file: &gio::File) -> Result<(), String> {
    let path = file.path().ok_or("Choose a local folder.")?;
    let directory = if path.is_dir() {
        path
    } else {
        path.parent()
            .ok_or("The item has no parent folder.")?
            .to_owned()
    };
    let terminals = [
        "alpha-terminal",
        "xdg-terminal-exec",
        "kgx",
        "gnome-terminal",
        "x-terminal-emulator",
    ]
    .into_iter()
    .filter_map(glib::find_program_in_path);
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
    launcher.set_cwd(directory);
    let mut error = "No supported terminal is installed.".to_owned();
    for terminal in terminals {
        match launcher.spawn(&[OsStr::new(&terminal)]) {
            Ok(_) => return Ok(()),
            Err(failure) => error = failure.to_string(),
        }
    }
    Err(error)
}
