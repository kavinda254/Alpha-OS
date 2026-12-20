use std::fs;
use std::os::unix::{ffi::OsStringExt, fs::PermissionsExt};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use model::Entry;
use operations::{Conflict, Item, Transfer};

fn find_widget(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_widget(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

fn find<W: IsA<gtk::Widget>>(root: &gtk::Widget, name: &str) -> W {
    find_widget(root, name)
        .unwrap_or_else(|| panic!("missing {name}"))
        .downcast::<W>()
        .unwrap_or_else(|_| panic!("wrong type for {name}"))
}

fn until(description: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(12);
    let context = glib::MainContext::default();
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

fn items(browser: &Browser) -> Vec<gio::File> {
    browser
        .selection
        .iter::<glib::Object>()
        .map(|item| {
            item.unwrap()
                .downcast::<glib::BoxedAnyObject>()
                .unwrap()
                .borrow::<Entry>()
                .file
                .clone()
        })
        .collect()
}

fn click(root: &gtk::Widget, name: &str) {
    find::<gtk::Button>(root, name).emit_clicked();
}

fn location(browser: &Browser, path: &std::path::Path) -> bool {
    browser.location() == Location::Folder(gio::File::for_path(path))
}

#[test]
#[ignore = "requires the disposable GTK and GIO session in tests/smoke.sh"]
fn file_explorer_smoke() {
    let fixture = std::env::var_os("ALPHA_FILES_TEST_ROOT").expect("run tests/smoke.sh");
    let fixture = std::path::PathBuf::from(fixture);
    assert_eq!(fixture.parent(), Some(std::path::Path::new("/tmp")));
    assert!(fixture
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("alpha-files."));
    assert_eq!(glib::home_dir(), fixture.join("home"));
    let home = glib::home_dir();
    let downloads = home.join("Downloads");
    let large = home.join("Large folder");
    let restricted = home.join("Restricted");
    fs::create_dir(&large).unwrap();
    fs::create_dir(&restricted).unwrap();
    fs::set_permissions(&restricted, fs::Permissions::from_mode(0o000)).unwrap();
    for index in 0..5000 {
        fs::write(large.join(format!("entry-{index:04}")), "").unwrap();
    }
    fs::write(downloads.join("Read Me.txt"), "first file").unwrap();
    fs::write(downloads.join(".hidden"), "").unwrap();
    let raw_name = std::ffi::OsString::from_vec(b"raw-\xff".to_vec());
    fs::write(downloads.join(&raw_name), "").unwrap();
    let trash_fixture = home.join("Trash fixture.txt");
    fs::write(&trash_fixture, "trash this fixture").unwrap();
    gio::File::for_path(trash_fixture)
        .trash(gio::Cancellable::NONE)
        .unwrap();

    adw::init().unwrap();
    glib::set_prgname(Some("alpha-files"));
    initialize();
    let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    let (window, files) = build(&app);
    window.present();
    let root = window.upcast_ref();
    let browser = files.active().unwrap();
    let page = browser.root.upcast_ref();
    let sidebar = files.sidebar.list.upgrade().unwrap();
    assert_eq!(
        files
            .places
            .iter()
            .map(|place| place.label)
            .collect::<Vec<_>>(),
        [
            "Home",
            "Recent",
            "Favorites",
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "Music",
            "Videos",
            "Trash",
            "Network",
        ]
    );
    let visit_sidebar = |index| {
        assert!(sidebar.row_at_index(index).unwrap().activate());
    };
    visit_sidebar(5);
    assert!(location(&browser, &downloads));
    until("directory with hidden files filtered", || {
        browser.selection.n_items() == 2
    });
    assert!(items(&browser)
        .iter()
        .any(|file| file.basename().as_ref() == Some(&raw_name.clone().into())));
    click(page, "files-back");
    assert!(location(&browser, &home));
    click(page, "files-forward");
    until("forward to Downloads", || {
        location(&browser, &downloads) && browser.selection.n_items() == 2
    });

    let listing: gtk::Stack = find(page, "files-views");
    assert_eq!(listing.visible_child_name().as_deref(), Some("grid"));
    find::<gtk::DropDown>(root, "files-layout").set_selected(1);
    assert_eq!(listing.visible_child_name().as_deref(), Some("list"));
    find::<gtk::DropDown>(root, "files-icon-size").set_selected(3);
    assert_eq!(files.icons.value(), 96.0);
    find::<gtk::CheckButton>(root, "files-hidden").set_active(true);
    until("hidden file visible", || browser.selection.n_items() == 3);
    browser.search.set_text("READ m");
    until("case-insensitive search", || {
        browser.selection.n_items() == 1
    });
    let list: gtk::ListView = find(page, "files-list");
    list.emit_by_name::<()>("activate", &[&0_u32]);
    until("file opens with its associated application", || {
        fixture.join("opened").exists()
    });
    browser.search.set_text("");
    fs::write(downloads.join("later"), "").unwrap();
    click(page, "files-refresh");
    until("refresh includes new file", || {
        browser.selection.n_items() == 4
    });

    click(page, "files-favorite");
    visit_sidebar(2);
    until("favorite visible", || browser.selection.n_items() == 1);
    list.emit_by_name::<()>("activate", &[&0_u32]);
    until("favorite opens the directory", || {
        location(&browser, &downloads) && browser.selection.n_items() == 4
    });
    assert!(
        Favorites::open(fixture.join("config/alpha-files/favorites"))
            .contains(&gio::File::for_path(&downloads))
    );

    click(root, "files-new-tab");
    assert_eq!(files.tabs.n_pages(), 2);
    let second = files.active().unwrap();
    assert!(location(&second, &downloads));
    let second_root = second.root.upcast_ref();
    let address: gtk::Entry = find(second_root, "files-address");
    click(second_root, "files-edit");
    assert_eq!(address.text(), downloads.to_string_lossy().as_ref());
    address.set_text("../Large folder");
    address.emit_activate();
    until("5,000 entries enumerated asynchronously", || {
        second.selection.n_items() == 5000
    });
    browser.search.set_text("later");
    assert_eq!(browser.selection.n_items(), 1);
    assert!(location(&browser, &downloads));
    let crumbs: gtk::Box = find(second_root, "files-crumbs");
    let parent = crumbs
        .last_child()
        .unwrap()
        .prev_sibling()
        .unwrap()
        .prev_sibling()
        .unwrap();
    parent.downcast::<gtk::Button>().unwrap().emit_clicked();
    assert!(location(&second, &home));
    click(second_root, "files-back");
    assert!(location(&second, &large));
    second.visit(Location::Folder(gio::File::for_path(&downloads)));
    until(
        "cancelled directory cannot contaminate the next listing",
        || {
            items(&second).len() == 4
                && items(&second).iter().all(|file| {
                    file.parent()
                        .unwrap()
                        .equal(&gio::File::for_path(&downloads))
                })
        },
    );

    second.visit(Location::Folder(gio::File::for_path(&restricted)));
    let status: gtk::Label = find(second_root, "files-status");
    until("permission error shown", || {
        status.label().contains("Permission denied")
    });
    fs::set_permissions(&restricted, fs::Permissions::from_mode(0o700)).unwrap();
    visit_sidebar(9);
    until("real Trash listing", || {
        items(&second).iter().any(|file| {
            file.basename()
                .is_some_and(|name| name.to_string_lossy().contains("Trash fixture"))
        })
    });
    visit_sidebar(1);
    until("Recent lists the real file URI", || {
        items(&second)
            .iter()
            .any(|file| file.equal(&gio::File::for_path(downloads.join("Read Me.txt"))))
    });
    visit_sidebar(2);
    second.selection.select_item(0, true);
    click(second_root, "files-favorite");
    until("Favorite removed", || second.selection.n_items() == 0);

    let theme: gtk::DropDown = find(root, "files-theme");
    theme.set_selected(2);
    assert!(window.has_css_class("alpha-dark"));
    theme.set_selected(1);
    assert!(!window.has_css_class("alpha-dark"));
    files.tabs.close_page(&files.tabs.selected_page().unwrap());
    assert_eq!(files.tabs.n_pages(), 1);
    assert!(Rc::ptr_eq(&files.active().unwrap(), &browser));
    assert_eq!(browser.search.text(), "later");
    window.destroy();
}

fn sha256(path: &std::path::Path) -> String {
    let data = fs::read(path).unwrap();
    glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &data)
        .unwrap()
        .to_string()
}

struct Tree(std::path::PathBuf);

impl Tree {
    fn new() -> Self {
        Self(glib::mkdtemp(std::env::temp_dir().join("alpha-files-operation-XXXXXX")).unwrap())
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn local_operations_preserve_conflicts_and_copy_bytes() {
    use std::os::unix::fs::symlink;

    let tree = Tree::new();
    let source = tree.0.join("මූලාශ්‍රය");
    let destination = tree.0.join("ගමනාන්තය");
    let protected = tree.0.join("protected");
    for dir in [&source, &destination, &protected] {
        fs::create_dir(dir).unwrap();
    }
    let sentinel = protected.join("keep.txt");
    fs::write(&sentinel, "outside the selected tree").unwrap();
    let payload = source.join("සිංහල café 🐘.bin");
    fs::write(&payload, vec![0x98; 2 * 1024 * 1024]).unwrap();
    symlink(&protected, source.join("link")).unwrap();
    let nested = source.join("ඇතුළත");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join(".hidden"), "nested user data").unwrap();
    let original_hash = sha256(&payload);
    let directory = gio::File::for_path(&destination);
    let source_item = Item::new(gio::File::for_path(&source));
    let cancel = gio::Cancellable::new();
    let copy = operations::transfer(
        std::slice::from_ref(&source_item),
        &directory,
        Transfer::Copy,
        Conflict::Skip,
        &cancel,
    );
    assert_eq!((copy.done, copy.failed), (1, 0), "{:?}", copy.details);
    let copied = destination.join(source.file_name().unwrap());
    assert_eq!(
        sha256(&copied.join(payload.file_name().unwrap())),
        original_hash
    );
    assert_eq!(
        fs::read_to_string(copied.join("ඇතුළත/.hidden")).unwrap(),
        "nested user data"
    );
    assert_eq!(fs::read_link(copied.join("link")).unwrap(), protected);
    let modified = copied.join(payload.file_name().unwrap());
    fs::write(&modified, "do not overwrite").unwrap();

    let conflict = operations::transfer(
        std::slice::from_ref(&source_item),
        &directory,
        Transfer::Copy,
        Conflict::Skip,
        &cancel,
    );
    assert_eq!((conflict.done, conflict.failed), (0, 1));
    assert_eq!(fs::read_to_string(&modified).unwrap(), "do not overwrite");
    let both = operations::transfer(
        std::slice::from_ref(&source_item),
        &directory,
        Transfer::Copy,
        Conflict::KeepBoth,
        &cancel,
    );
    assert_eq!(both.done, 1, "{:?}", both.details);
    let alternate = destination.join("මූලාශ්‍රය (2)");
    assert_eq!(
        sha256(&alternate.join(payload.file_name().unwrap())),
        original_hash
    );
    let same = operations::transfer(
        std::slice::from_ref(&source_item),
        &gio::File::for_path(&nested),
        Transfer::Copy,
        Conflict::KeepBoth,
        &cancel,
    );
    assert_eq!(same.failed, 1);
    let alias = tree.0.join("alias");
    symlink(&nested, &alias).unwrap();
    assert_eq!(
        operations::transfer(
            std::slice::from_ref(&source_item),
            &gio::File::for_path(alias),
            Transfer::Move,
            Conflict::Skip,
            &cancel
        )
        .failed,
        1
    );

    assert!(operations::create(&directory, "../escape", true, &cancel).is_err());
    operations::create(&directory, "නව 📁", true, &cancel).unwrap();
    operations::create(&directory, "නව 📄", false, &cancel).unwrap();
    let file = Item::new(gio::File::for_path(destination.join("නව 📄")));
    fs::write(destination.join("නව 📄"), "unchanged").unwrap();
    assert!(operations::create(&directory, "නව 📄", false, &cancel).is_err());
    assert!(operations::rename(&file, "නව 📁", &cancel).is_err());
    operations::rename(&file, "නැවත.txt", &cancel).unwrap();
    assert_eq!(
        fs::read_to_string(destination.join("නැවත.txt")).unwrap(),
        "unchanged"
    );
    let moved = operations::transfer(
        std::slice::from_ref(&source_item),
        &directory,
        Transfer::Move,
        Conflict::Skip,
        &cancel,
    );
    assert_eq!(moved.failed, 1);
    assert!(source.exists());

    operations::delete(&Item::new(gio::File::for_path(&copied)), &cancel).unwrap();
    assert!(!copied.exists());
    assert_eq!(
        fs::read_to_string(&sentinel).unwrap(),
        "outside the selected tree"
    );
    let moved = operations::transfer(
        &[source_item],
        &directory,
        Transfer::Move,
        Conflict::Skip,
        &cancel,
    );
    assert_eq!(moved.done, 1, "{:?}", moved.details);
    assert!(!source.exists());
    assert_eq!(
        sha256(&copied.join(payload.file_name().unwrap())),
        original_hash
    );
}

#[test]
fn cancellation_removes_the_staged_copy() {
    let tree = Tree::new();
    let source = tree.0.join("source");
    let destination = tree.0.join("destination");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&destination).unwrap();
    for index in 0..1500 {
        fs::write(source.join(format!("data-{index:04}")), [0x55; 8192]).unwrap();
    }
    let cancel = gio::Cancellable::new();
    let worker_cancel = cancel.clone();
    let input = Item::new(gio::File::for_path(&source));
    let output = gio::File::for_path(&destination);
    let worker = std::thread::spawn(move || {
        operations::transfer(
            &[input],
            &output,
            Transfer::Copy,
            Conflict::Skip,
            &worker_cancel,
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while fs::read_dir(&destination).unwrap().next().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    cancel.cancel();
    let report = worker.join().unwrap();
    assert!(report.cancelled && report.done == 0);
    assert!(fs::read_dir(&destination).unwrap().next().is_none());
    assert_eq!(fs::read_dir(source).unwrap().count(), 1500);
}

#[test]
fn permissions_apply_to_the_observed_inode_only() {
    let tree = Tree::new();
    let path = tree.0.join("mode");
    fs::write(&path, "owner's file").unwrap();
    let item = Item::new(gio::File::for_path(&path));
    let cancel = gio::Cancellable::new();
    let properties = operations::properties(&item, &cancel).unwrap();
    operations::permissions(&item, &properties, 0, &cancel).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0);
    operations::permissions(&item, &properties, 0o640, &cancel).unwrap();
    fs::rename(&path, tree.0.join("original")).unwrap();
    fs::write(&path, "replacement").unwrap();
    assert!(operations::permissions(&item, &properties, 0o000, &cancel).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "replacement");
}

#[test]
#[ignore = "requires two disposable directories on different filesystems"]
fn cross_filesystem_move() {
    use std::os::unix::fs::MetadataExt;

    let fixture = std::path::PathBuf::from(std::env::var_os("ALPHA_FILES_TEST_ROOT").unwrap());
    let home = glib::home_dir();
    assert_eq!(home, fixture.join("home"));
    let destination =
        std::path::PathBuf::from(std::env::var_os("ALPHA_FILES_TEST_SECOND_VOLUME").unwrap());
    assert!(destination
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with(".alpha-files-volume."));
    assert!(fs::read_dir(&destination).unwrap().next().is_none());
    assert_ne!(
        fs::metadata(&home).unwrap().dev(),
        fs::metadata(&destination).unwrap().dev()
    );
    let source = home.join("දෙවන වෙළුම.txt");
    fs::write(&source, "cross-volume contents").unwrap();
    let expected = sha256(&source);
    let item = Item::new(gio::File::for_path(&source));
    let cancel = gio::Cancellable::new();
    let report = operations::transfer(
        &[item],
        &gio::File::for_path(&destination),
        Transfer::Move,
        Conflict::Skip,
        &cancel,
    );
    assert_eq!(report.done, 1, "{:?}", report.details);
    assert!(!source.exists());
    assert_eq!(
        sha256(&destination.join(source.file_name().unwrap())),
        expected
    );
    let mut trashed = gio::File::for_uri("trash:///")
        .enumerate_children(
            "standard::name,trash::orig-path",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .unwrap();
    assert!(trashed.any(|info| {
        info.unwrap()
            .attribute_byte_string("trash::orig-path")
            .is_some_and(|path| path.as_bytes() == source.as_os_str().as_encoded_bytes())
    }));
}

fn operation_dialog<W: IsA<gtk::Widget> + IsA<gtk::Window>>(name: &str) -> W {
    let mut found = None;
    until(name, || {
        found = gtk::Window::list_toplevels()
            .into_iter()
            .find(|window| window.widget_name() == name && window.is_visible());
        found.is_some()
    });
    found
        .unwrap()
        .downcast::<W>()
        .unwrap_or_else(|_| panic!("wrong dialog type for {name}"))
}

fn respond(dialog: &adw::MessageDialog, response: &str) {
    dialog.response(response);
    dialog.destroy();
}

fn label_bounds(
    widget: &gtk::Widget,
    root: &gtk::Widget,
    name: &str,
) -> Option<gtk::graphene::Rect> {
    if widget.is_mapped()
        && widget
            .downcast_ref::<gtk::Label>()
            .is_some_and(|label| label.text() == name)
    {
        return widget
            .compute_bounds(root)
            .filter(|bounds| bounds.width() > 0.0 && bounds.height() > 0.0);
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if let Some(bounds) = label_bounds(&widget, root, name) {
            return Some(bounds);
        }
        child = widget.next_sibling();
    }
    None
}

fn drag_file(window: &adw::ApplicationWindow, origin: &str, target: &str) -> std::process::Child {
    let widget = window.upcast_ref::<gtk::Widget>();
    let mut points = None;
    until("drag source and folder are rendered", || {
        points = label_bounds(widget, widget, origin).zip(label_bounds(widget, widget, target));
        points.is_some()
    });
    let (origin, target) = points.unwrap();
    let search = std::process::Command::new("xdotool")
        .args(["search", "--onlyvisible", "--name", "^ALPHA Files$"])
        .output()
        .unwrap();
    assert!(search.status.success());
    let window = std::str::from_utf8(&search.stdout)
        .unwrap()
        .lines()
        .next()
        .unwrap();
    let x = |rect: gtk::graphene::Rect| (rect.x() + 24.0) as i32;
    let y = |rect: gtk::graphene::Rect| (rect.y() + rect.height() / 2.0) as i32;
    std::process::Command::new("xdotool")
        .args([
            "windowfocus",
            "--sync",
            window,
            "mousemove",
            "--window",
            window,
            &x(origin).to_string(),
            &y(origin).to_string(),
            "mousedown",
            "1",
            "sleep",
            "0.1",
            "mousemove",
            "--window",
            window,
            &(x(origin) + 35).to_string(),
            &y(origin).to_string(),
            "sleep",
            "0.15",
            "mousemove",
            "--window",
            window,
            &(x(origin) + 60).to_string(),
            &y(origin).to_string(),
            "sleep",
            "0.2",
            "mousemove",
            "--window",
            window,
            &x(target).to_string(),
            &y(target).to_string(),
            "sleep",
            "0.2",
            "mousemove",
            "--window",
            window,
            &(x(target) + 12).to_string(),
            &y(target).to_string(),
            "sleep",
            "0.3",
            "mouseup",
            "1",
        ])
        .spawn()
        .unwrap()
}

#[test]
#[ignore = "requires the disposable GTK and GIO session in tests/smoke.sh"]
fn file_operations_smoke() {
    let fixture = std::path::PathBuf::from(std::env::var_os("ALPHA_FILES_TEST_ROOT").unwrap());
    assert_eq!(fixture.parent(), Some(std::path::Path::new("/tmp")));
    assert!(fixture
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("alpha-files."));
    let home = glib::home_dir();
    assert_eq!(home, fixture.join("home"));
    let source = home.join("ගොනු");
    let destination = home.join("ලැබුණු");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&destination).unwrap();
    let first = source.join("සිංහල.txt");
    let second = source.join("café 🐘.txt");
    fs::write(&first, "සිංහල Unicode content").unwrap();
    fs::write(&second, "different content").unwrap();
    let hash = sha256(&first);
    let other_hash = sha256(&second);

    adw::init().unwrap();
    glib::set_prgname(Some("alpha-files"));
    initialize();
    let app = adw::Application::new(Some(APP_ID), gio::ApplicationFlags::empty());
    app.register(gio::Cancellable::NONE).unwrap();
    let (window, files) = build(&app);
    window.present();
    let island: gtk::CheckButton = find(window.upcast_ref(), "files-transfers-island");
    let desktop = gio::Settings::new("org.alpha.desktop");
    assert!(!desktop.boolean("files-transfers-in-island"));
    island.set_active(true);
    assert!(desktop.boolean("files-transfers-in-island"));
    let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    let island_actions =
        gio::DBusActionGroup::get(&connection, Some(APP_ID), "/org/alpha/Files/Native");
    let browser = files.active().unwrap();
    let action = |name: &str| {
        let action = window.lookup_action(&format!("file-{name}")).unwrap();
        until(name, || action.is_enabled());
        action.activate(None);
    };
    let select = |name: &str, exclusively| {
        let mut index = None;
        until(name, || {
            index = items(&browser).iter().position(|file| {
                file.basename()
                    .is_some_and(|file| file == std::path::Path::new(name))
            });
            index.is_some()
        });
        assert!(browser
            .selection
            .select_item(index.unwrap() as u32, exclusively));
    };
    let visit = |directory: &std::path::Path| {
        browser.visit(Location::Folder(gio::File::for_path(directory)));
    };
    let name_dialog = |name: &str| {
        let dialog: adw::MessageDialog = operation_dialog("files-name-dialog");
        let entry: gtk::Entry = find(dialog.upcast_ref(), "files-operation-name");
        entry.set_text(name);
        respond(&dialog, "apply");
    };
    let close_report = || {
        let dialog: adw::MessageDialog = operation_dialog("files-operation-results");
        respond(&dialog, "close");
    };

    visit(&source);
    select("සිංහල.txt", true);
    select("café 🐘.txt", false);
    assert_eq!(browser.selected().len(), 2);
    action("copy");
    visit(&destination);
    action("paste");
    until("SHA256-verified clipboard copy", || {
        destination.join("café 🐘.txt").is_file()
    });
    assert_eq!(sha256(&destination.join("සිංහල.txt")), hash);
    assert_eq!(sha256(&destination.join("café 🐘.txt")), other_hash);
    assert!(first.exists() && second.exists());
    fs::write(destination.join("සිංහල.txt"), "destination contents").unwrap();
    visit(&source);
    select("සිංහල.txt", true);
    action("copy");
    visit(&destination);
    action("paste");
    let manager = &files.file_ui.transfers;
    manager.show();
    let popover = manager.button().popover().unwrap();
    let conflict_buttons = |name: &str| {
        widgets(popover.upcast_ref(), name)
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Button>().ok())
            .filter(gtk::prelude::WidgetExt::is_mapped)
            .collect::<Vec<_>>()
    };
    until("a conflict decision", || {
        !conflict_buttons("files-transfer-skip").is_empty()
    });
    conflict_buttons("files-transfer-skip")[0].emit_clicked();
    until("skipped transfer completed", || !manager.busy());
    assert_eq!(
        fs::read_to_string(destination.join("සිංහල.txt")).unwrap(),
        "destination contents"
    );
    visit(&source);
    select("සිංහල.txt", true);
    select("café 🐘.txt", false);
    action("copy");
    visit(&destination);
    action("paste-keep-both");
    until("keep both", || {
        destination.join("café 🐘 (2).txt").is_file()
    });
    assert_eq!(sha256(&destination.join("සිංහල (2).txt")), hash);
    until("keep-both transfer completed", || !manager.busy());
    for conflict in [
        Conflict::Ask,
        Conflict::Ask,
        Conflict::KeepBoth,
        Conflict::KeepBoth,
    ] {
        manager.enqueue(
            crate::transfers::Request {
                items: vec![Item::new(gio::File::for_path(&first))],
                destination: gio::File::for_path(&destination),
                kind: Transfer::Copy,
                conflict,
            },
            |_| {},
        );
    }
    until("two conflicts with a third job queued", || {
        manager.counts() == (2, 2) && conflict_buttons("files-transfer-skip").len() == 2
    });
    let cancel = widgets(popover.upcast_ref(), "files-transfer-cancel")
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Button>().ok())
        .filter(gtk::prelude::WidgetExt::is_visible)
        .last()
        .unwrap();
    cancel.emit_clicked();
    assert_eq!(manager.counts(), (2, 1));
    until("ALPHA Island action receives live totals", || {
        island_actions
            .action_state("transfer-status")
            .and_then(|state| state.get::<(u32, u32)>())
            == Some((2, 1))
    });
    popover.popdown();
    until("transfer popover closed", || !popover.is_mapped());
    island_actions.activate_action("show-transfers", None);
    until("ALPHA Island action opens the transfer panel", || {
        popover.is_mapped()
    });
    assert!(window.lookup_action("file-paste").unwrap().is_enabled());
    conflict_buttons("files-transfer-keep")[0].emit_clicked();
    conflict_buttons("files-transfer-skip")[1].emit_clicked();
    until("queue drained after resolving conflicts", || {
        !manager.busy()
    });
    until("ALPHA Island action receives the cleared queue", || {
        island_actions
            .action_state("transfer-status")
            .and_then(|state| state.get::<(u32, u32)>())
            == Some((0, 0))
    });
    assert_eq!(sha256(&destination.join("සිංහල (3).txt")), hash);
    assert_eq!(sha256(&destination.join("සිංහල (4).txt")), hash);
    assert!(!destination.join("සිංහල (5).txt").exists());
    popover.popdown();

    action("new-folder");
    name_dialog("නව ෆෝල්ඩරය");
    let moved_to = destination.join("නව ෆෝල්ඩරය");
    until("new Sinhala folder", || moved_to.is_dir());
    action("new-file");
    name_dialog("නව ගොනුව.txt");
    let created = destination.join("නව ගොනුව.txt");
    until("new Sinhala file", || created.is_file());
    select("නව ගොනුව.txt", true);
    action("rename");
    name_dialog("නම වෙනස්.txt");
    let renamed = destination.join("නම වෙනස්.txt");
    until("renamed Sinhala file", || {
        renamed.is_file() && !created.exists()
    });
    select("නම වෙනස්.txt", true);
    action("cut");
    visit(&moved_to);
    action("paste");
    let moved = moved_to.join("නම වෙනස්.txt");
    until("clipboard move", || moved.is_file() && !renamed.exists());

    select("නම වෙනස්.txt", true);
    action("copy-path");
    let clipboard = window.clipboard();
    let copied = Rc::new(RefCell::new(None));
    let result = Rc::clone(&copied);
    clipboard.read_text_async(gio::Cancellable::NONE, move |text| {
        result.replace(text.unwrap());
    });
    until("clipboard path", || {
        copied
            .borrow()
            .as_ref()
            .is_some_and(|text| text.as_str() == moved.to_string_lossy())
    });
    action("properties");
    let dialog: adw::MessageDialog = operation_dialog("files-properties");
    assert!(dialog.body().contains("නම වෙනස්.txt"));
    let mode: gtk::Entry = find(dialog.upcast_ref(), "files-permissions-mode");
    mode.set_text("640");
    respond(&dialog, "apply");
    until("changed mode", || {
        fs::metadata(&moved).unwrap().permissions().mode() & 0o777 == 0o640
    });

    visit(&source);
    select("සිංහල.txt", true);
    action("open-with");
    let dialog: adw::MessageDialog = operation_dialog("files-open-with");
    respond(&dialog, "open");
    until("application selected in Open With", || {
        fixture.join("opened").is_file()
    });
    action("terminal");
    until("terminal launched in local folder", || {
        fs::read_to_string(fixture.join("terminal-directory"))
            .is_ok_and(|path| path.trim() == source.to_string_lossy())
    });
    let alpha_terminal = fixture.join("bin/alpha-terminal");
    fs::write(
        &alpha_terminal,
        "#!/bin/sh\npwd -P > \"$ALPHA_FILES_TEST_ROOT/alpha-terminal-directory\"\n",
    )
    .unwrap();
    fs::set_permissions(&alpha_terminal, fs::Permissions::from_mode(0o755)).unwrap();
    action("terminal");
    until("ALPHA Terminal preferred in local folder", || {
        fs::read_to_string(fixture.join("alpha-terminal-directory"))
            .is_ok_and(|path| path.trim() == source.to_string_lossy())
    });

    let drop_folder = source.join("Drop target");
    fs::create_dir(&drop_folder).unwrap();
    browser.refresh();
    find::<gtk::DropDown>(window.upcast_ref(), "files-layout").set_selected(1);
    select("සිංහල.txt", true);
    let mut drag = drag_file(&window, "සිංහල.txt", "Drop target");
    until("pointer drag copied into the folder", || {
        drop_folder.join("සිංහල.txt").is_file()
    });
    assert!(drag.wait().unwrap().success());
    assert_eq!(sha256(&drop_folder.join("සිංහල.txt")), hash);
    assert_eq!(sha256(&first), hash);

    let external = gdk::ContentProvider::for_bytes(
        "text/uri-list",
        &glib::Bytes::from_owned(
            format!("{}\r\n", gio::File::for_path(&second).uri()).into_bytes(),
        ),
    );
    window.clipboard().set_content(Some(&external)).unwrap();
    visit(&drop_folder);
    action("paste");
    until("paste an external URI list", || {
        drop_folder.join("café 🐘.txt").is_file()
    });
    assert_eq!(sha256(&drop_folder.join("café 🐘.txt")), other_hash);

    visit(&source);
    fs::write(source.join("Move picker.txt"), "move action").unwrap();
    browser.refresh();
    select("Move picker.txt", true);
    action("move");
    name_dialog(drop_folder.to_str().unwrap());
    until("move through the destination dialog", || {
        drop_folder.join("Move picker.txt").is_file()
    });
    assert!(!source.join("Move picker.txt").exists());

    visit(&moved_to);
    select("නම වෙනස්.txt", true);
    action("trash");
    until("moved to real Trash", || !moved.exists());
    let trash = gio::File::for_uri("trash:///");
    browser.visit(Location::Folder(trash.clone()));
    select("නම වෙනස්.txt", true);
    fs::write(&moved, "new user file").unwrap();
    action("restore");
    close_report();
    assert_eq!(fs::read_to_string(&moved).unwrap(), "new user file");
    fs::remove_file(&moved).unwrap();
    select("නම වෙනස්.txt", true);
    action("restore");
    until("restored from real Trash", || {
        moved.is_file() && browser.selection.n_items() == 0
    });
    assert_eq!(
        fs::metadata(&moved).unwrap().permissions().mode() & 0o777,
        0o640
    );

    visit(&destination);
    select("නව ෆෝල්ඩරය", true);
    action("properties");
    let dialog: adw::MessageDialog = operation_dialog("files-properties");
    assert!(dialog.body().contains("Folder"));
    respond(&dialog, "close");
    action("delete");
    let confirmation: adw::MessageDialog = operation_dialog("files-confirm-delete");
    respond(&confirmation, "cancel");
    assert!(moved.is_file());
    action("delete");
    let confirmation: adw::MessageDialog = operation_dialog("files-confirm-delete");
    assert!(confirmation.body().contains("නව ෆෝල්ඩරය"));
    respond(&confirmation, "delete");
    until("confirmed recursive deletion", || !moved_to.exists());

    visit(&source);
    let recovery = source.join("ප්‍රතිසාධනය");
    fs::create_dir(&recovery).unwrap();
    fs::write(recovery.join("keep.txt"), "recover this directory").unwrap();
    browser.refresh();
    select("ප්‍රතිසාධනය", true);
    action("trash");
    until("folder in Trash", || !recovery.exists());
    browser.visit(Location::Folder(trash.clone()));
    select("ප්‍රතිසාධනය", true);
    action("restore");
    until("directory restored from Trash", || {
        recovery.join("keep.txt").is_file()
    });
    assert_eq!(
        fs::read_to_string(recovery.join("keep.txt")).unwrap(),
        "recover this directory"
    );
    visit(&source);
    select("ප්‍රතිසාධනය", true);
    action("trash");
    until("folder in Trash again", || !recovery.exists());
    browser.visit(Location::Folder(trash));
    select("ප්‍රතිසාධනය", true);
    action("delete");
    let confirmation: adw::MessageDialog = operation_dialog("files-confirm-delete");
    respond(&confirmation, "delete");
    until("confirmed deletion from Trash", || {
        browser.selection.n_items() == 0
    });
    assert_eq!(sha256(&first), hash);
    assert_eq!(sha256(&second), other_hash);
    window.destroy();
}

fn widgets(root: &gtk::Widget, name: &str) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    if root.widget_name() == name {
        found.push(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        found.extend(widgets(&widget, name));
        child = widget.next_sibling();
    }
    found
}

#[test]
#[ignore = "requires the disposable GTK, GIO and WebDAV session in tests/smoke.sh"]
fn file_workspace_smoke() {
    let fixture = std::path::PathBuf::from(std::env::var_os("ALPHA_FILES_TEST_ROOT").unwrap());
    let home = glib::home_dir();
    assert_eq!(home, fixture.join("home"));
    let left_path = home.join("Left");
    let right_path = home.join("Right");
    let marked = left_path.join("Project");
    fs::create_dir_all(&marked).unwrap();
    fs::create_dir(&right_path).unwrap();
    fs::write(left_path.join("first.txt"), "first document").unwrap();
    fs::write(left_path.join("second.txt"), "second document").unwrap();
    let expected = sha256(&left_path.join("first.txt"));
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 16, 16).unwrap();
    image.fill(0x3689e6ff);
    image
        .savev(left_path.join("image.png"), "png", &[])
        .unwrap();

    adw::init().unwrap();
    glib::set_prgname(Some("alpha-files"));
    initialize();
    let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    let (window, files) = build(&app);
    window.present();
    let key = |shortcut: &str| {
        let focus = std::process::Command::new("xdotool")
            .args([
                "search",
                "--onlyvisible",
                "--name",
                "^ALPHA Files$",
                "windowfocus",
                "--sync",
            ])
            .status()
            .unwrap();
        assert!(focus.success(), "could not focus ALPHA Files");
        let result = std::process::Command::new("xdotool")
            .args(["key", "--clearmodifiers", shortcut])
            .status()
            .unwrap();
        assert!(result.success(), "could not send {shortcut}");
    };
    let action = |name: &str| {
        let action = window.lookup_action(name).unwrap();
        until(name, || action.is_enabled());
        action.activate(None);
    };
    let visit = |browser: &Rc<Browser>, path: &std::path::Path| {
        browser.visit(Location::Folder(gio::File::for_path(path)));
    };
    let select = |browser: &Browser, path: &std::path::Path, exclusive| {
        let mut index = None;
        until("file listed", || {
            index = items(browser)
                .iter()
                .position(|item| item.path().as_deref() == Some(path));
            index.is_some()
        });
        assert!(browser
            .selection
            .select_item(index.unwrap() as u32, exclusive));
    };
    let name_dialog = |value: &str| {
        let dialog: adw::MessageDialog = operation_dialog("files-name-dialog");
        find::<gtk::Entry>(dialog.upcast_ref(), "files-operation-name").set_text(value);
        respond(&dialog, "apply");
    };

    let left = files.active().unwrap();
    visit(&left, &left_path);
    until("visible image has a decoded thumbnail", || {
        widgets(left.root.upcast_ref(), "files-entry-icon")
            .into_iter()
            .any(|widget| {
                widget.is_mapped()
                    && widget
                        .downcast::<gtk::Image>()
                        .unwrap()
                        .paintable()
                        .is_some_and(|paintable| paintable.is::<gdk::Texture>())
            })
    });
    key("F3");
    let (_, tab) = files.current_tab().unwrap();
    until("F3 opens the second pane", || tab.right.borrow().is_some());
    let right = tab.right.borrow().clone().unwrap();
    key("F6");
    until("F6 selects the right pane", || {
        Rc::ptr_eq(&files.active().unwrap(), &right)
    });
    visit(&right, &right_path);
    until("right pane is a copy destination", || {
        right.destination().is_some()
    });
    assert!(
        tab.right_active.get(),
        "navigation moved focus to the other pane"
    );
    key("F6");
    until("F6 selects the left pane", || {
        Rc::ptr_eq(&files.active().unwrap(), &left)
    });

    select(&left, &left_path.join("first.txt"), true);
    select(&left, &left_path.join("second.txt"), false);
    key("shift+F2");
    let dialog: adw::MessageDialog = operation_dialog("files-batch-rename");
    find::<gtk::Entry>(dialog.upcast_ref(), "files-rename-pattern").set_text("Note-{number}{ext}");
    let preview = find::<gtk::ListView>(dialog.upcast_ref(), "files-batch-preview");
    let names = preview
        .model()
        .and_downcast::<gtk::NoSelection>()
        .unwrap()
        .model()
        .and_downcast::<gtk::StringList>()
        .unwrap();
    assert!(names.string(1).unwrap().contains("Note-002.txt"));
    respond(&dialog, "rename");
    let renamed = left_path.join("Note-001.txt");
    select(&left, &renamed, true);
    assert_eq!(sha256(&renamed), expected);
    until("copy to other pane enabled", || {
        window
            .lookup_action("file-copy-other")
            .unwrap()
            .is_enabled()
    });
    left.focus_view();
    key("F5");
    until("F5 copies the file to the other pane", || {
        !files.file_ui.busy() && right_path.join("Note-001.txt").exists()
    });
    assert_eq!(sha256(&right_path.join("Note-001.txt")), expected);

    select(&left, &renamed, true);
    action("file-checksum");
    let dialog: adw::MessageDialog = operation_dialog("files-checksums");
    let text = find::<gtk::TextView>(dialog.upcast_ref(), "files-checksums-text").buffer();
    assert!(text
        .text(&text.start_iter(), &text.end_iter(), false)
        .contains(&expected));
    respond(&dialog, "close");
    select(&left, &renamed, true);
    action("file-compress");
    name_dialog("notes.zip");
    select(&left, &left_path.join("notes.zip"), true);
    action("file-extract");
    name_dialog("Extracted");
    let extracted = left_path.join("Extracted/Note-001.txt");
    until("archive contents published", || {
        extracted.exists() && !files.file_ui.busy()
    });
    assert_eq!(sha256(&extracted), expected);

    select(&left, &marked, true);
    action("file-folder-label");
    let dialog: adw::MessageDialog = operation_dialog("files-folder-decoration");
    find::<gtk::Entry>(dialog.upcast_ref(), "files-folder-tag").set_text("Review copy");
    find::<gtk::DropDown>(dialog.upcast_ref(), "files-folder-color").set_selected(2);
    respond(&dialog, "save");
    until("labeled green folder displayed", || {
        widgets(left.root.upcast_ref(), "files-folder-label")
            .into_iter()
            .any(|widget| {
                widget.is_visible()
                    && widget.downcast::<gtk::Label>().unwrap().text() == "Review copy"
            })
            && widgets(left.root.upcast_ref(), "files-entry-icon")
                .into_iter()
                .any(|widget| widget.has_css_class("folder-green"))
    });
    visit(&left, &marked);
    until("bookmark folder can be opened", || {
        left.destination().is_some()
    });
    key("ctrl+d");
    until("bookmark appears in sidebar", || {
        !widgets(window.upcast_ref(), "files-bookmark").is_empty()
    });

    action("sidebar-settings");
    let dialog: adw::MessageDialog = operation_dialog("files-sidebar-settings");
    let row: gtk::ListBoxRow = find(dialog.upcast_ref(), "Home");
    let children = row.child().unwrap();
    children
        .first_child()
        .unwrap()
        .downcast::<gtk::CheckButton>()
        .unwrap()
        .set_active(false);
    widgets(&children, "files-move-sidebar")[1]
        .clone()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    respond(&dialog, "close");
    assert!(!files.preferences.place_visibility("Home"));
    assert_eq!(
        files
            .preferences
            .order(files.places.iter().map(|place| place.label))[0],
        "Recent"
    );

    action("connect-server");
    let server = std::env::var("ALPHA_FILES_TEST_SERVER").unwrap();
    name_dialog(&server);
    let remote = gio::File::for_uri(&server).child("fixture.txt");
    let connection_status: gtk::Label = find(left.root.upcast_ref(), "files-status");
    until("WebDAV file enumerated through GVfs", || {
        items(&left).iter().any(|file| file.equal(&remote))
            || connection_status.text().starts_with("Could not")
    });
    assert!(
        items(&left).iter().any(|file| file.equal(&remote)),
        "{}",
        connection_status.text()
    );
    assert_eq!(
        remote
            .load_contents(gio::Cancellable::NONE)
            .unwrap()
            .0
            .as_ref(),
        b"ALPHA Files WebDAV fixture\n"
    );
    let mount_root = remote
        .find_enclosing_mount(gio::Cancellable::NONE)
        .unwrap()
        .root();
    let mut mount_row = None;
    until("connected server appears in the sidebar", || {
        mount_row = widgets(window.upcast_ref(), "files-mount")
            .into_iter()
            .find(|widget| widget.tooltip_text().as_ref() == Some(&mount_root.parse_name()));
        mount_row.is_some()
    });
    click(&mount_row.unwrap(), "files-unmount");
    until("unmounted server clears the browser contents", || {
        connection_status.text().contains("disconnected") && left.selection.n_items() == 0
    });
    visit(&left, &left_path);
    files.new_tab(Location::Folder(gio::File::for_path(&marked)));
    files.tabs.set_selected_page(&files.tabs.nth_page(0));
    files.focus_pane(false, true);
    until("left pane focused before switching", || {
        !tab.right_active.get()
    });
    key("F6");
    until("right pane active for session save", || {
        tab.right_active.get()
    });
    window.close();
    until("first window closed", || !window.is_visible());

    let (restored_window, restored) = build(&app);
    assert_eq!(restored.tabs.n_pages(), 2);
    let (page, selected) = restored.current_tab().unwrap();
    assert_eq!(page, restored.tabs.nth_page(0));
    assert!(location(&selected.left, &left_path));
    assert!(location(&selected.active(), &right_path));
    let second = restored.tabs.nth_page(1);
    assert!(!restored.pages.borrow()[&second].loaded.get());
    assert!(!restored.preferences.place_visibility("Home"));
    assert!(restored.favorites.contains(&gio::File::for_path(&marked)));
    assert_eq!(
        restored
            .preferences
            .decoration(&gio::File::for_path(marked)),
        ("Review copy".into(), 2)
    );
    restored_window.present();
    restored.tabs.set_selected_page(&second);
    assert!(restored.pages.borrow()[&second].loaded.get());
    restored_window.close();
}

#[test]
#[ignore = "requires the disposable GTK and media session in tests/smoke.sh"]
fn file_peek_smoke() {
    let fixture = std::path::PathBuf::from(std::env::var_os("ALPHA_FILES_TEST_ROOT").unwrap());
    let home = glib::home_dir();
    assert_eq!(home, fixture.join("home"));
    let directory = home.join("Previews");
    let text = directory.join("message.txt");
    fs::write(&text, "සිංහල Preview\nPlain text").unwrap();
    fs::write(
        directory.join("example.rs"),
        "fn main() { println!(\"hello\"); }\n",
    )
    .unwrap();
    let marker = home.join("executed");
    let script = directory.join("untrusted.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&script, directory.join("script-link")).unwrap();
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 48, 32).unwrap();
    image.fill(0x3689e6ff);
    image
        .savev(directory.join("picture.png"), "png", &[])
        .unwrap();
    let input = Item::new(gio::File::for_path(&text));
    for archive in ["package.zip", "package.tar.gz"] {
        operations::archives::compress(
            std::slice::from_ref(&input),
            &gio::File::for_path(&directory),
            archive,
            &gio::Cancellable::new(),
        )
        .unwrap();
    }
    let before = sha256(&script);

    adw::init().unwrap();
    glib::set_prgname(Some("alpha-files"));
    initialize();
    let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    let (window, files) = build(&app);
    window.present();
    let browser = files.active().unwrap();
    browser.visit(Location::Folder(gio::File::for_path(&directory)));
    until("preview fixtures listed", || {
        browser.selection.n_items() == 10
    });
    let window_id = x11_window("ALPHA Files");
    let select = |name: &str, exclusive| {
        let file = gio::File::for_path(directory.join(name));
        let index = items(&browser)
            .iter()
            .position(|item| item.equal(&file))
            .unwrap();
        browser.selection.select_item(index as u32, exclusive);
    };
    let open = || {
        browser.focus_view();
        assert!(std::process::Command::new("xdotool")
            .args(["windowfocus", "--sync", &window_id])
            .status()
            .unwrap()
            .success());
        assert!(std::process::Command::new("xdotool")
            .args(["key", "--clearmodifiers", "space"])
            .status()
            .unwrap()
            .success());
        operation_dialog::<adw::Window>("files-peek")
    };
    let ready = |preview: &adw::Window, name: &str| {
        let root = preview.upcast_ref();
        until(name, || {
            !widgets(root, name).is_empty() || !widgets(root, "files-peek-error").is_empty()
        });
        if let Some(error) = widgets(root, "files-peek-error").first() {
            panic!(
                "{name}: {}",
                error.downcast_ref::<gtk::Label>().unwrap().text()
            );
        }
    };
    let preview_text = |preview: &adw::Window, name: &str| {
        let buffer = find::<gtk::TextView>(preview.upcast_ref(), name).buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false)
    };
    for (file, widget) in [
        ("picture.png", "files-peek-image"),
        ("document.pdf", "files-peek-pdf"),
        ("tone.wav", "files-peek-audio"),
        ("video.webm", "files-peek-video"),
        ("package.zip", "files-peek-archive"),
        ("package.tar.gz", "files-peek-archive"),
        ("script-link", "files-peek-information"),
    ] {
        select(file, true);
        let preview = open();
        ready(&preview, widget);
        let root = preview.upcast_ref();
        assert_eq!(find::<gtk::Label>(root, "files-peek-name").text(), file);
        if widget == "files-peek-audio" || widget == "files-peek-video" {
            let media = if widget == "files-peek-audio" {
                find::<gtk::MediaControls>(root, widget)
                    .media_stream()
                    .unwrap()
            } else {
                find::<gtk::Video>(root, widget).media_stream().unwrap()
            };
            until("media prepared", || {
                media.is_prepared() || media.error().is_some()
            });
            assert!(media.error().is_none(), "{file}: {:?}", media.error());
            assert!(!media.is_playing());
            if widget == "files-peek-video" {
                assert!(media.has_video());
                media.play();
                until("video played", || media.timestamp() > 0);
            } else {
                assert!(media.has_audio());
            }
        } else if widget == "files-peek-archive" {
            assert!(preview_text(&preview, widget).contains("message.txt"));
        } else if widget == "files-peek-information" {
            assert!(find::<gtk::Label>(root, "files-peek-metadata")
                .text()
                .contains("Symbolic link"));
        }
        preview.close();
    }

    select("example.rs", true);
    select("message.txt", false);
    let preview = open();
    ready(&preview, "files-peek-text");
    assert!(preview_text(&preview, "files-peek-text").contains("fn main()"));
    click(preview.upcast_ref(), "files-peek-next");
    ready(&preview, "files-peek-text");
    assert!(preview_text(&preview, "files-peek-text").contains("සිංහල Preview"));
    preview.close();
    select("untrusted.sh", true);
    let preview = open();
    ready(&preview, "files-peek-text");
    assert!(preview_text(&preview, "files-peek-text").starts_with("#!/bin/sh"));
    preview.close();
    assert!(!marker.exists() && !fixture.join("opened").exists());
    assert_eq!(sha256(&script), before);
    window.destroy();
}

fn x11_window(title: &str) -> String {
    let mut id = None;
    until(title, || {
        let output = std::process::Command::new("xdotool")
            .args(["search", "--onlyvisible", "--name", &format!("^{title}$")])
            .output()
            .unwrap();
        id = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .next()
            .map(str::to_owned);
        id.is_some()
    });
    id.unwrap()
}

fn cross_window_drag(
    from: (&gtk::Widget, &str, &str),
    to: (&gtk::Widget, &str, &str),
) -> std::process::Child {
    let mut bounds = None;
    until("drag source and target mapped", || {
        bounds = label_bounds(from.0, from.0, from.2).zip(label_bounds(to.0, to.0, to.2));
        bounds.is_some()
    });
    let (origin, target) = bounds.unwrap();
    let x = |rect: gtk::graphene::Rect| (rect.x() + 18.0) as i32;
    let y = |rect: gtk::graphene::Rect| (rect.y() + rect.height() / 2.0) as i32;
    std::process::Command::new("xdotool")
        .args([
            "windowfocus",
            "--sync",
            from.1,
            "mousemove",
            "--window",
            from.1,
            &x(origin).to_string(),
            &y(origin).to_string(),
            "mousedown",
            "1",
            "sleep",
            "0.1",
            "mousemove",
            "--window",
            from.1,
            &(x(origin) + 36).to_string(),
            &y(origin).to_string(),
            "sleep",
            "0.15",
            "mousemove",
            "--window",
            from.1,
            &(x(origin) + 62).to_string(),
            &y(origin).to_string(),
            "sleep",
            "0.18",
            "mousemove",
            "--window",
            to.1,
            &x(target).to_string(),
            &y(target).to_string(),
            "sleep",
            "0.2",
            "mousemove",
            "--window",
            to.1,
            &(x(target) + 12).to_string(),
            &y(target).to_string(),
            "sleep",
            "0.3",
            "mouseup",
            "1",
        ])
        .spawn()
        .unwrap()
}

#[test]
#[ignore = "requires disposable data and real X11 drags in tests/smoke.sh"]
fn file_drop_smoke() {
    let fixture = std::path::PathBuf::from(std::env::var_os("ALPHA_FILES_TEST_ROOT").unwrap());
    let home = glib::home_dir();
    assert_eq!(home, fixture.join("home"));
    let first_dir = home.join("First source");
    let second_dir = home.join("Second source");
    let copies = home.join("Copy destination");
    let moves = home.join("Move destination");
    for folder in [&first_dir, &second_dir, &copies, &moves] {
        fs::create_dir(folder).unwrap();
    }
    let first = first_dir.join("first.txt");
    let second = second_dir.join("second.txt");
    fs::write(&first, "first disposable file").unwrap();
    fs::write(&second, "second disposable file").unwrap();
    let first_hash = sha256(&first);
    let second_hash = sha256(&second);

    adw::init().unwrap();
    glib::set_prgname(Some("alpha-files"));
    initialize();
    let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    let (window, files) = build(&app);
    window.set_default_size(790, 560);
    window.present();
    let root = window.upcast_ref();
    let main_id = x11_window("ALPHA Files");
    click(root, "files-open-drop");
    let shelf: adw::Window = operation_dialog("files-drop");
    let shelf_root = shelf.upcast_ref();
    let shelf_id = x11_window("ALPHA Drop");
    assert!(std::process::Command::new("xdotool")
        .args([
            "windowmove",
            &main_id,
            "12",
            "20",
            "windowmove",
            &shelf_id,
            "865",
            "32",
        ])
        .status()
        .unwrap()
        .success());
    let browser = files.active().unwrap();
    let visit = |path: &std::path::Path| browser.visit(Location::Folder(gio::File::for_path(path)));
    let list: gtk::ListBox = find(shelf_root, "files-drop-list");
    let hint: gtk::Label = find(shelf_root, "files-drop-hint");
    assert!(hint.text().starts_with("Copy mode"));
    for (folder, name, index) in [(&first_dir, "first.txt", 0), (&second_dir, "second.txt", 1)] {
        visit(folder);
        let mut drag = cross_window_drag(
            (root, &main_id, name),
            (shelf_root, &shelf_id, &hint.text()),
        );
        until("file collected and checked", || {
            list.row_at_index(index).is_some_and(|row| {
                find::<gtk::Label>(row.upcast_ref(), "files-drop-source").text()
                    == folder.to_string_lossy().as_ref()
            })
        });
        assert!(drag.wait().unwrap().success());
    }
    assert_eq!(sha256(&first), first_hash);
    assert_eq!(sha256(&second), second_hash);

    visit(&home);
    list.select_row(list.row_at_index(0).as_ref());
    list.select_row(list.row_at_index(1).as_ref());
    let mut drag = cross_window_drag(
        (shelf_root, &shelf_id, "first.txt"),
        (root, &main_id, "Copy destination"),
    );
    until("both files copied from the shelf", || {
        copies.join("first.txt").exists()
            && copies.join("second.txt").exists()
            && !files.file_ui.busy()
    });
    assert!(drag.wait().unwrap().success());
    assert_eq!(sha256(&copies.join("first.txt")), first_hash);
    assert_eq!(sha256(&copies.join("second.txt")), second_hash);
    assert_eq!(sha256(&first), first_hash);
    assert_eq!(sha256(&second), second_hash);

    click(
        list.row_at_index(0).unwrap().upcast_ref(),
        "files-drop-remove",
    );
    assert!(list.row_at_index(1).is_none() && first.exists());
    let mode: gtk::ToggleButton = find(shelf_root, "files-drop-move");
    mode.set_active(true);
    assert!(hint.text().starts_with("Move mode"));
    let destination = moves.join("second.txt");
    fs::write(&destination, "existing destination").unwrap();
    let mut drag = cross_window_drag(
        (shelf_root, &shelf_id, "second.txt"),
        (root, &main_id, "Move destination"),
    );
    let manager = &files.file_ui.transfers;
    until("shelf move submitted", || manager.busy());
    assert!(drag.wait().unwrap().success());
    manager.show();
    let popover = manager.button().popover().unwrap();
    let mut skip = None;
    until("shelf move needs a conflict decision", || {
        skip = widgets(popover.upcast_ref(), "files-transfer-skip")
            .into_iter()
            .find(|widget| widget.is_mapped());
        skip.is_some()
    });
    skip.unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    until("conflicting shelf move skipped", || !manager.busy());
    popover.popdown();
    assert_eq!(sha256(&second), second_hash);
    assert_eq!(
        fs::read_to_string(&destination).unwrap(),
        "existing destination"
    );
    assert!(list.row_at_index(0).is_some());
    fs::remove_file(&destination).unwrap();

    let mut drag = cross_window_drag(
        (shelf_root, &shelf_id, "second.txt"),
        (root, &main_id, "Move destination"),
    );
    until(
        "confirmed move completes and removes the shelf reference",
        || destination.exists() && list.row_at_index(0).is_none(),
    );
    assert!(drag.wait().unwrap().success());
    assert_eq!(sha256(&destination), second_hash);
    assert!(!second.exists() && first.exists());
    shelf.close();

    let ordinary = adw::Window::builder()
        .title("Ordinary drag fixture")
        .transient_for(&window)
        .default_width(330)
        .default_height(150)
        .build();
    let label = gtk::Label::new(Some("Drag ordinary file"));
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
    source.set_content(Some(&file_actions::provider(
        &[gio::File::for_path(&first)],
        false,
    )));
    let result = Rc::new(Cell::new(None));
    let acknowledged = result.clone();
    source.connect_drag_end(move |_, _, delete| acknowledged.set(Some(delete)));
    label.add_controller(source);
    ordinary.set_content(Some(&label));
    ordinary.present();
    let ordinary_id = x11_window("Ordinary drag fixture");
    assert!(std::process::Command::new("xdotool")
        .args(["windowmove", &ordinary_id, "865", "32"])
        .status()
        .unwrap()
        .success());
    let mut drag = cross_window_drag(
        (ordinary.upcast_ref(), &ordinary_id, "Drag ordinary file"),
        (root, &main_id, "Move destination"),
    );
    until("ordinary drag acknowledged as a copy", || {
        moves.join("first.txt").exists() && result.get().is_some()
    });
    assert!(drag.wait().unwrap().success());
    assert_eq!(result.get(), Some(false));
    assert_eq!(sha256(&moves.join("first.txt")), first_hash);
    assert_eq!(sha256(&first), first_hash);
    ordinary.destroy();
    window.destroy();
}

#[test]
fn streaming_pause_resume_reports_real_bytes() {
    use std::os::unix::fs::FileExt;

    use operations::streaming::{self, Control};

    let tree = Tree::new();
    let source = tree.0.join("සිංහල.bin");
    let destination = tree.0.join("destination");
    fs::create_dir(&destination).unwrap();
    let bytes = 96 * 1024 * 1024;
    let payload = fs::File::create(&source).unwrap();
    payload.set_len(bytes).unwrap();
    // Write across chunk boundaries so the digest detects missing or misordered data.
    for offset in (1u64..96).map(|chunk| chunk * 1024 * 1024 - 1) {
        payload.write_all_at(&offset.to_le_bytes(), offset).unwrap();
    }
    drop(payload);
    let control = Control::new();
    let worker_control = Arc::clone(&control);
    let origin = Item::new(gio::File::for_path(&source));
    let target = gio::File::for_path(&destination);
    let worker = std::thread::spawn(move || {
        streaming::run(
            &[origin],
            &target,
            Transfer::Copy,
            Conflict::Skip,
            &worker_control,
        )
    });
    wait_for_stream(&control, &worker);
    control.toggle_pause();
    std::thread::sleep(Duration::from_millis(40));
    let paused = control.progress();
    std::thread::sleep(Duration::from_millis(40));
    assert!(paused.paused);
    assert!(paused.written > 0 && paused.written < bytes);
    assert_eq!(control.progress().written, paused.written);
    assert_eq!(paused.total.unwrap().bytes, bytes);
    assert!(!destination.join("සිංහල.bin").exists());
    control.toggle_pause();
    let report = worker.join().unwrap();
    assert_eq!(report.done, 1, "{:?}", report.details);
    let result = control.progress();
    assert_eq!(
        (
            result.written,
            result.completed.bytes,
            result.completed.files
        ),
        (bytes, bytes, 1)
    );
    assert_eq!(
        sha256_stream(&source),
        sha256_stream(&destination.join("සිංහල.bin"))
    );
}

#[test]
fn streaming_cancel_removes_partial_copy() {
    use operations::streaming::{self, Control};

    let tree = Tree::new();
    let source = tree.0.join("original.bin");
    let destination = tree.0.join("destination");
    fs::create_dir(&destination).unwrap();
    let existing = destination.join("existing.txt");
    fs::write(&existing, "keep this file").unwrap();
    let mut payload = fs::File::create(&source).unwrap();
    std::io::Write::write_all(&mut payload, b"original data").unwrap();
    payload.set_len(96 * 1024 * 1024).unwrap();
    drop(payload);
    let expected = sha256_stream(&source);
    let control = Control::new();
    let worker_control = Arc::clone(&control);
    let origin = Item::new(gio::File::for_path(&source));
    let target = gio::File::for_path(&destination);
    let worker = std::thread::spawn(move || {
        streaming::run(
            &[origin],
            &target,
            Transfer::Copy,
            Conflict::Skip,
            &worker_control,
        )
    });
    wait_for_stream(&control, &worker);
    control.toggle_pause();
    control.cancel();
    let report = worker.join().unwrap();
    assert!(report.cancelled);
    assert_eq!((report.done, report.failed), (0, 0));
    let entries: Vec<_> = fs::read_dir(&destination)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries, [existing.clone()]);
    assert_eq!(fs::read_to_string(existing).unwrap(), "keep this file");
    assert_eq!(sha256_stream(&source), expected);
}

#[test]
fn cancelled_stream_skips_destination_validation() {
    use operations::streaming::{self, Control};

    let tree = Tree::new();
    let control = Control::new();
    control.cancel();
    let report = streaming::run_at(
        &[],
        &gio::File::for_path(tree.0.join("unavailable")),
        Transfer::Copy,
        Conflict::Skip,
        &control,
        Some("original destination"),
    );
    assert!(report.cancelled);
    assert_eq!((report.done, report.failed), (0, 0));
}

#[test]
fn streaming_detects_replaced_destination_and_cleans_the_original_stage() {
    use operations::streaming::{self, Control};

    let tree = Tree::new();
    let source = tree.0.join("original");
    let destination = tree.0.join("destination");
    let detached = tree.0.join("detached");
    fs::create_dir(&destination).unwrap();
    fs::File::create(&source)
        .unwrap()
        .set_len(96 * 1024 * 1024)
        .unwrap();
    let control = Control::new();
    let worker_control = Arc::clone(&control);
    let origin = Item::new(gio::File::for_path(&source));
    let target = gio::File::for_path(&destination);
    let worker = std::thread::spawn(move || {
        streaming::run(
            &[origin],
            &target,
            Transfer::Copy,
            Conflict::Skip,
            &worker_control,
        )
    });
    wait_for_stream(&control, &worker);
    control.toggle_pause();
    fs::rename(&destination, &detached).unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("original"), "different destination").unwrap();
    control.toggle_pause();
    let report = worker.join().unwrap();
    assert_eq!((report.done, report.failed), (0, 1));
    assert!(report.details[0].contains("disconnected"));
    assert!(fs::read_dir(detached).unwrap().next().is_none());
    assert_eq!(
        fs::read_to_string(destination.join("original")).unwrap(),
        "different destination"
    );
    assert_eq!(fs::metadata(source).unwrap().len(), 96 * 1024 * 1024);
}

#[test]
fn queued_transfer_requires_the_original_destination() {
    use operations::streaming::{self, Control};

    let tree = Tree::new();
    let source = tree.0.join("source");
    let destination = tree.0.join("destination");
    fs::write(&source, "original data").unwrap();
    fs::create_dir(&destination).unwrap();
    let folder = gio::File::for_path(&destination);
    let info = folder
        .query_info(
            "id::file",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .unwrap();
    let identity = info.attribute_string("id::file").unwrap();
    fs::rename(&destination, tree.0.join("original destination")).unwrap();
    fs::create_dir(&destination).unwrap();
    let result = streaming::run_at(
        &[Item::new(gio::File::for_path(&source))],
        &folder,
        Transfer::Copy,
        Conflict::Skip,
        &Control::new(),
        Some(&identity),
    );
    assert_eq!((result.done, result.failed), (0, 1));
    assert!(result.details[0].contains("changed while this transfer was queued"));
    assert!(fs::read_dir(destination).unwrap().next().is_none());
    assert_eq!(fs::read_to_string(source).unwrap(), "original data");
}

#[test]
fn streaming_rejects_insufficient_space_and_read_only_destination() {
    use operations::streaming::{self, Control};

    let tree = Tree::new();
    let source = tree.0.join("original");
    let destination = tree.0.join("destination");
    fs::create_dir(&destination).unwrap();
    fs::write(&source, "original bytes").unwrap();
    let folder = gio::File::for_path(&destination);
    let free = folder
        .query_filesystem_info("filesystem::free", gio::Cancellable::NONE)
        .unwrap();
    assert!(free.has_attribute("filesystem::free"));
    let requested = free
        .attribute_uint64("filesystem::free")
        .saturating_add(16 * 1024 * 1024 * 1024);
    let preflight = streaming::Destination::open(&folder)
        .unwrap()
        .check_space(requested);
    assert!(preflight.unwrap_err().contains("Not enough free space"));
    let oversized = fs::File::options().write(true).open(&source).unwrap();
    oversized.set_len(requested).unwrap();
    let item = Item::new(gio::File::for_path(&source));
    let result = streaming::run(
        std::slice::from_ref(&item),
        &folder,
        Transfer::Copy,
        Conflict::Skip,
        &Control::new(),
    );
    assert!(
        result.details[0].contains("Not enough free space"),
        "{:?}",
        result.details
    );
    assert!(fs::read_dir(&destination).unwrap().next().is_none());

    oversized.set_len(14).unwrap();
    fs::set_permissions(&destination, fs::Permissions::from_mode(0o500)).unwrap();
    let result = streaming::run(
        &[item],
        &folder,
        Transfer::Copy,
        Conflict::Skip,
        &Control::new(),
    );
    fs::set_permissions(&destination, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        result.details[0].contains("Permission denied"),
        "{:?}",
        result.details
    );
    assert!(fs::read_dir(destination).unwrap().next().is_none());
}

fn wait_for_stream(
    control: &operations::streaming::Control,
    worker: &std::thread::JoinHandle<operations::Report>,
) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while control.progress().written == 0 {
        assert!(
            Instant::now() < deadline && !worker.is_finished(),
            "transfer never wrote data"
        );
        std::thread::yield_now();
    }
}

fn sha256_stream(path: &std::path::Path) -> String {
    use std::io::Read;
    let mut file = fs::File::open(path).unwrap();
    let mut buffer = vec![0; 1024 * 1024];
    let mut checksum = glib::Checksum::new(glib::ChecksumType::Sha256).unwrap();
    loop {
        let count = file.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        checksum.update(&buffer[..count]);
    }
    checksum.string().unwrap().to_string()
}

#[test]
fn archive_round_trip_preserves_unicode_names_and_bytes() {
    let tree = Tree::new();
    let source = tree.0.join("සිංහල folder");
    let nested = source.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("café.txt"), "සිංහල bytes 🐘").unwrap();
    let expected = sha256(&nested.join("café.txt"));
    let directory = gio::File::for_path(&tree.0);
    let cancel = gio::Cancellable::new();
    let input = Item::new(gio::File::for_path(source));
    for (archive, extracted) in [("සිංහල.zip", "zip-output"), ("සිංහල.tar.gz", "tar-output")]
    {
        operations::archives::compress(std::slice::from_ref(&input), &directory, archive, &cancel)
            .unwrap();
        let compressed = Item::new(gio::File::for_path(tree.0.join(archive)));
        operations::archives::extract(&compressed, &directory, extracted, &cancel).unwrap();
        assert_eq!(
            sha256(&tree.0.join(extracted).join("සිංහල folder/nested/café.txt")),
            expected
        );
        assert!(
            operations::archives::extract(&compressed, &directory, extracted, &cancel).is_err()
        );
        assert_eq!(
            sha256(&tree.0.join(extracted).join("සිංහල folder/nested/café.txt")),
            expected
        );
    }
}

#[test]
fn archive_rejects_unsafe_members_before_publishing() {
    let tree = Tree::new();
    let destination = tree.0.join("destination");
    fs::create_dir(&destination).unwrap();
    let fixtures = std::process::Command::new("python3").arg("-c").arg(r#"
import io, pathlib, sys, tarfile, zipfile
base = pathlib.Path(sys.argv[1])
for label, name in [("parent", "../escaped"), ("absolute", str(base / "escaped")), ("windows", r"C:\escaped")]:
    with zipfile.ZipFile(base / (label + ".zip"), "w") as out:
        out.writestr("ordinary.txt", b"staged first")
        out.writestr(name, b"outside")
for label, kind in [("symlink", tarfile.SYMTYPE), ("hardlink", tarfile.LNKTYPE), ("fifo", tarfile.FIFOTYPE)]:
    with tarfile.open(base / (label + ".tar"), "w") as out:
        prefix = tarfile.TarInfo("ordinary.txt")
        prefix.size = 12
        out.addfile(prefix, io.BytesIO(b"staged first"))
        member = tarfile.TarInfo("rejected")
        member.type = kind
        member.linkname = "../escaped"
        out.addfile(member)
"#).arg(&tree.0).status().unwrap();
    assert!(fixtures.success());
    for fixture in [
        "parent.zip",
        "absolute.zip",
        "windows.zip",
        "symlink.tar",
        "hardlink.tar",
        "fifo.tar",
    ] {
        let item = Item::new(gio::File::for_path(tree.0.join(fixture)));
        let error = operations::archives::extract(
            &item,
            &gio::File::for_path(&destination),
            fixture,
            &gio::Cancellable::new(),
        )
        .unwrap_err();
        assert!(
            error.contains("unsafe path") || error.contains("link") || error.contains("special"),
            "{fixture}: {error}"
        );
        assert!(fs::read_dir(&destination).unwrap().next().is_none());
        assert!(!tree.0.join("escaped").exists());
    }
}

#[test]
fn batch_rename_preflights_conflicts_and_preserves_extensions() {
    let tree = Tree::new();
    let first = tree.0.join("first.txt");
    let second = tree.0.join("second.png");
    fs::write(&first, "first data").unwrap();
    fs::write(&second, "second data").unwrap();
    let items = [
        Item::new(gio::File::for_path(&first)),
        Item::new(gio::File::for_path(&second)),
    ];
    let names = operations::patterned_names(&items, "ගොනුව-{number}{ext}").unwrap();
    assert_eq!(names, ["ගොනුව-001.txt", "ගොනුව-002.png"]);
    assert!(operations::patterned_names(&items, "../escape").is_err());
    assert!(operations::patterned_names(&items, "same-target").is_err());
    assert!(operations::patterned_names(&items, "{unknown}").is_err());
    assert_eq!(
        operations::patterned_names(&items, "{{{name}}}{ext}").unwrap(),
        ["{first}.txt", "{second}.png"]
    );
    let raw = Item::new(gio::File::for_path(
        tree.0
            .join(std::ffi::OsString::from_vec(b"raw.\xff".to_vec())),
    ));
    assert_eq!(
        operations::patterned_names(&[raw], "item-{number}{ext}").unwrap()[0].as_encoded_bytes(),
        b"item-001.\xff"
    );
    let conflict = tree.0.join(&names[1]);
    fs::write(&conflict, "protected").unwrap();
    let cancel = gio::Cancellable::new();
    assert!(operations::batch_rename(&items, &names, &cancel).is_err());
    assert_eq!(fs::read_to_string(&conflict).unwrap(), "protected");
    assert!(first.exists() && second.exists());
    let expected = sha256(&second);
    fs::remove_file(&conflict).unwrap();
    operations::batch_rename(&items, &names, &cancel).unwrap();
    let renamed = Item::new(gio::File::for_path(conflict));
    assert_eq!(operations::checksum(&renamed, &cancel).unwrap(), expected);
    assert!(!first.exists() && !second.exists());
}

#[test]
fn duplicate_trash_preserves_files_when_the_keeper_changes() {
    let tree = Tree::new();
    let keep = tree.0.join("keep");
    let copy = tree.0.join("copy");
    let different = tree.0.join("different");
    fs::write(&keep, "same").unwrap();
    fs::write(&copy, "same").unwrap();
    fs::write(&different, "diff").unwrap();
    let folder = gio::File::for_path(&tree.0);
    let cancel = gio::Cancellable::new();
    let mut result = crate::scans::duplicates(&folder, &cancel).unwrap();
    assert_eq!(result.groups.len(), 1);
    let mut group = result.groups.pop().unwrap();
    assert_eq!(group.len(), 2);
    let keeper = group.pop().unwrap();
    assert_eq!(keeper.path, keep);
    fs::write(&keep, "edit").unwrap();
    let report = crate::scans::trash_copies(keeper, group, &cancel);
    assert_eq!(report.failed, 1);
    assert_eq!(report.done, 0);
    assert_eq!(fs::read_to_string(copy).unwrap(), "same");
}

#[test]
#[ignore = "requires the disposable GTK, VTE and network session in tests/smoke.sh"]
fn file_phase12_smoke() {
    let fixture = std::path::PathBuf::from(std::env::var_os("ALPHA_FILES_TEST_ROOT").unwrap());
    let home = glib::home_dir();
    assert_eq!(home, fixture.join("home"));
    let folder = home.join("Phase 12");
    let nested = folder.join("Nested");
    fs::create_dir_all(&nested).unwrap();
    let first = folder.join("first.txt");
    let copy = nested.join("copy.txt");
    let different = folder.join("different.txt");
    let other = folder.join("first.bin");
    for (path, data) in [
        (&first, b"duplicate".as_slice()),
        (&copy, b"duplicate"),
        (&different, b"different"),
        (&other, b"binary content"),
    ] {
        fs::write(path, data).unwrap();
    }
    std::os::unix::fs::symlink(&first, nested.join("link.txt")).unwrap();
    fs::hard_link(&first, nested.join("hardlink.txt")).unwrap();

    adw::init().unwrap();
    initialize();
    let app = adw::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    let (window, files) = build(&app);
    window.present();
    let browser = files.active().unwrap();
    browser.visit(Location::Folder(gio::File::for_path(&folder)));
    until("fixture folder loaded", || browser.selection.n_items() == 4);

    let page = browser.root.upcast_ref();
    let filters = find::<gtk::MenuButton>(page, "files-search-filters");
    filters.popup();
    let popover = filters.popover().unwrap();
    let filter_root = popover.upcast_ref();
    browser.search.set_text("FIRST");
    find::<gtk::DropDown>(filter_root, "files-search-type").set_selected(2);
    find::<gtk::Entry>(filter_root, "files-search-extension").set_text(".TXT");
    find::<gtk::Entry>(filter_root, "files-search-since").set_text("2000-01-01");
    find::<gtk::Entry>(filter_root, "files-search-before").set_text("2099-12-31");
    find::<gtk::Entry>(filter_root, "files-search-minimum").set_text("9 B");
    find::<gtk::Entry>(filter_root, "files-search-maximum").set_text("10 B");
    click(filter_root, "files-search-apply");
    assert_eq!(items(&browser)[0].path().as_deref(), Some(first.as_path()));
    assert_eq!(browser.selection.n_items(), 1);
    browser.visit(Location::Folder(gio::File::for_path(&nested)));
    until("filters reset for the next folder", || {
        browser.selection.n_items() == 3
    });
    browser.visit(Location::Folder(gio::File::for_path(&folder)));
    until("returned to fixture folder", || {
        browser.selection.n_items() == 4
    });

    let action = |name: &str| {
        let action = window.lookup_action(name).unwrap();
        until(name, || action.is_enabled());
        action.activate(None);
    };
    let vte_output = fixture.join("vte-directory");
    action("file-integrated-terminal");
    let terminal = find::<gtk::Widget>(window.upcast_ref(), "files-vte-terminal");
    assert_eq!(terminal.type_().name(), "VteTerminal");
    until("VTE shell attached to a PTY", || {
        terminal.is_mapped() && terminal.property::<Option<glib::Object>>("pty").is_some()
    });
    assert!(terminal.grab_focus());
    let xid = x11_window("ALPHA Files");
    let xdo = |arguments: &[&str]| {
        assert!(std::process::Command::new("xdotool")
            .args(arguments)
            .status()
            .unwrap()
            .success());
    };
    xdo(&["windowfocus", "--sync", &xid]);
    xdo(&["type", &format!("pwd -P > '{}'", vte_output.display())]);
    xdo(&["key", "Return"]);
    until("VTE shell started in folder", || {
        fs::read_to_string(&vte_output).is_ok_and(|line| line.trim() == folder.to_str().unwrap())
    });
    drop(terminal);
    xdo(&["key", "ctrl+d"]);
    until("shell receives Ctrl+D and closes", || {
        !files.file_ui.terminal.is_open()
    });

    action("file-storage");
    let storage: adw::Window = operation_dialog("files-storage");
    until("storage chart drawn", || {
        find_widget(storage.upcast_ref(), "files-storage-total").is_some()
    });
    let total = find::<gtk::Label>(storage.upcast_ref(), "files-storage-total");
    assert_ne!(total.text(), "Folder disk usage · 0 bytes");
    storage.close();

    action("file-duplicates");
    let dialog: adw::Window = operation_dialog("files-duplicates");
    let duplicates = dialog.upcast_ref::<gtk::Widget>();
    until("duplicate group rendered", || {
        label_bounds(duplicates, duplicates, "Group 1 · 2 files · 9 bytes each").is_some()
    });
    let list = find::<gtk::ListView>(duplicates, "files-duplicate-list");
    let selection = list.model().unwrap();
    assert_eq!(selection.n_items(), 2);
    let paths = selection
        .iter::<glib::Object>()
        .map(|entry| {
            entry
                .unwrap()
                .downcast::<gtk::StringObject>()
                .unwrap()
                .string()
        })
        .collect::<Vec<_>>();
    assert!(!paths
        .iter()
        .any(|path| path.as_str() == different.to_str().unwrap()));
    let removable = paths
        .iter()
        .position(|path| path.as_str() == copy.to_str().unwrap())
        .unwrap();
    selection.select_item(removable as u32, true);
    click(duplicates, "files-trash-duplicates");
    let confirm: adw::MessageDialog = operation_dialog("files-confirm-duplicates");
    respond(&confirm, "cancel");
    assert!(copy.exists());
    click(duplicates, "files-trash-duplicates");
    let confirm: adw::MessageDialog = operation_dialog("files-confirm-duplicates");
    respond(&confirm, "trash");
    until("confirmed duplicate goes to Trash", || {
        !files.file_ui.busy() && !copy.exists()
    });
    assert!(first.exists() && different.exists());

    let mut position = None;
    until("folder refreshes after Trash operation", || {
        position = items(&browser)
            .iter()
            .position(|file| file.path().as_deref() == Some(&first));
        position.is_some()
    });
    browser
        .selection
        .select_item(position.unwrap() as u32, true);
    action("file-quick-share");
    let share: adw::MessageDialog = operation_dialog("files-quick-share");
    let view = share.upcast_ref();
    let link = find::<gtk::Entry>(view, "files-share-link");
    assert!(!WidgetExt::is_visible(&link));
    let network = find::<gtk::DropDown>(view, "files-share-network");
    let interfaces = network.model().and_downcast::<gtk::StringList>().unwrap();
    if interfaces.n_items() > 1 {
        assert!(!find::<gtk::Button>(view, "files-share-start").is_sensitive());
    }
    let network_index = (0..interfaces.n_items())
        .find(|index| {
            interfaces.string(*index).is_some_and(|interface| {
                interface.starts_with("eth")
                    || interface.starts_with("en")
                    || interface.starts_with("wl")
            })
        })
        .unwrap_or(0);
    network.set_selected(network_index);
    click(view, "files-share-start");
    until("Quick Share generates a link and QR", || {
        WidgetExt::is_visible(&link)
            && find::<gtk::Picture>(view, "files-share-qr")
                .paintable()
                .is_some()
    });
    let url = link.text().to_string();
    let (host, route) = url.trim_start_matches("http://").split_once('/').unwrap();
    let (ip, port) = host.split_once(':').unwrap();
    let address = gio::InetAddress::from_string(ip).unwrap();
    let local = gio::InetSocketAddress::new(&address, 0);
    let remote = gio::InetSocketAddress::new(&address, port.parse().unwrap());
    let client = gio::SocketClient::new();
    client.set_enable_proxy(false);
    client.set_timeout(4);
    // A multihomed test host can otherwise choose a source on a different subnet.
    client.set_local_address(Some(&local));
    let download = |route: &str| {
        let connection =
            SocketClientExt::connect(&client, &remote, gio::Cancellable::NONE).unwrap();
        let request = format!("GET /{route} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let (length, error) = connection
            .output_stream()
            .write_all(request.as_bytes(), gio::Cancellable::NONE)
            .unwrap();
        assert_eq!(length, request.len());
        assert!(error.is_none());
        let input = connection.input_stream();
        let mut response = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            let length = input.read(&mut buffer, gio::Cancellable::NONE).unwrap();
            if length == 0 {
                break;
            }
            response.extend_from_slice(&buffer[..length]);
        }
        String::from_utf8(response).unwrap()
    };
    assert!(download("unshared.txt").starts_with("HTTP/1.1 404"));
    assert!(download(route).ends_with("\r\n\r\nduplicate"));
    fs::write(&first, "edited").unwrap();
    assert!(download(route).starts_with("HTTP/1.1 410"));
    respond(&share, "close");
    until("Share closes its listener", || {
        std::net::TcpStream::connect(host).is_err()
    });

    window.close();
}
