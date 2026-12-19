use std::fs;
use std::os::unix::{ffi::OsStringExt, fs::PermissionsExt};
use std::time::{Duration, Instant};

use super::*;
use model::Entry;

fn find<W: IsA<gtk::Widget>>(root: &gtk::Widget, name: &str) -> W {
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
    let sidebar = files.sidebar.upgrade().unwrap();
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
    second.selection.set_selected(0);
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
