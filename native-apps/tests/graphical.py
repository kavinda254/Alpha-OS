"""Exercise actual widgets and files. Run only in a disposable home."""

import os, sys, time, subprocess, traceback, tempfile
from pathlib import Path

start = time.monotonic()
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "alpha-native"))
from files import Files, as_file
from monitor import Monitor, startup, toggle_startup
from design import Adw, Gtk, GLib, Gio, save, Gdk
from storage import digest
import psutil

assert (
    Path.home().is_relative_to("/tmp") and os.environ.get("ALPHA_DISPOSABLE") == "yes"
)
out = os.environ.get("ALPHA_SHOTS")
errors = []


def fail(*args):
    traceback.print_exception(*args)
    errors.append(True)


sys.excepthook = fail


def capture(name):
    print(name, flush=True)
    if out:
        subprocess.run(
            [
                "import",
                "-window",
                "root",
                "-crop",
                "1360x900+0+0",
                "+repage",
                out + "/" + name + ".png",
            ],
            check=True,
        )


def exercise(w):
    yield 500
    print(
        type(w).__name__,
        type(w.get_display()).__name__,
        "mapped",
        w.get_mapped(),
        flush=True,
    )
    assert w.get_mapped()
    p = psutil.Process()
    c = p.cpu_times()
    now = time.monotonic()
    yield 5400 if out else 2450
    t = p.cpu_times()
    print(
        "PSS MiB",
        round(p.memory_full_info().pss / 2**20, 2),
        "CPU % one core",
        round(
            100 * (t.user + t.system - c.user - c.system) / (time.monotonic() - now), 2
        ),
        flush=True,
    )
    if isinstance(w, Monitor):
        assert w.values["CPU"] is not None
        capture("overview")
        for metric in ["CPU", "Memory"]:
            w.page("Performance", metric)
            yield 550
            capture(metric)
        for name in (
            "Applications",
            "Processes",
            "Settings",
            "Services",
            "Power",
            "Network",
            "Hardware",
            "Startup applications",
        ):
            w.page(name)
            yield 200
            if name == "Processes":
                assert len(w.model) > 0
                w.populate()
        auto = Path(GLib.get_user_config_dir()) / "autostart"
        auto.mkdir(exist_ok=True, parents=True)
        path = auto / "test.desktop"
        path.write_text("[Desktop Entry]\nType=Application\nExec=true\nName=Test\n")
        toggle_startup(path)
        assert not path.exists()
        toggle_startup(path.with_suffix(".desktop.disabled"))
        assert path.exists()
        w.compact()
    else:
        pane = w.active
        capture("home")
        w.dual()
        w.panes()[1].go(as_file(home / "Documents"))
        yield 500
        capture("dual")
        w.dual()
        pane.go(as_file(home / "Documents"))
        yield 350
        assert pane.selection.get_n_items() == 1
        pane.selection.select_item(0, True)
        w.peek()
        yield 650
        capture("peek")
        assert isinstance(w.get_application().get_active_window(), Gtk.Window)
        for top in Gtk.Window.list_toplevels():
            if isinstance(top, Adw.MessageDialog):
                top.close()
        w.shelf_window()
        yield 500
        capture("drop")
        w.shelf.set_visible(False)
        w.layout("Details")
        w.terminal()
        yield 300
        w.terminal()
        folder = home / "Downloads"
        dest = home / "Videos"
        big = folder / "transfer.bin"
        with big.open("wb") as f:
            f.truncate(256 * 1024 * 1024 if out else 1024 * 1024)
        w.enqueue([as_file(big)], as_file(dest))
        yield 180
        if w.queue and out:
            capture("transfer")
        while w.queue:
            yield 100
        assert digest(big) == digest(dest / big.name)
        print("SHA256", digest(big))
        if out:
            f = as_file(home / "Documents" / "සිංහල.txt")
            f.trash(None)
            yield 500
            trash = Gio.File.new_for_uri("trash:///").enumerate_children(
                "standard::name,trash::orig-path", 0, None
            )
            match = next(
                i
                for i in trash
                if i.get_attribute_byte_string("trash::orig-path") == f.get_path()
            )
            trash.get_child(match).move(
                f, Gio.FileCopyFlags.NOFOLLOW_SYMLINKS, None, None
            )
            assert f.query_exists(None)
            print("Trash restore OK")
        before = time.monotonic()
        pane.go(as_file(home / "Music"))
        while pane.directory.is_loading() or pane.selection.get_n_items() < 5000:
            yield 40
        print(
            "5000 entries visible in", round(time.monotonic() - before, 3), flush=True
        )
        assert pane.selection.get_n_items() == 5000
        pane.search.set_text("ext:txt")
        yield 500
        assert pane.selection.get_n_items() == 1
        w.tab(as_file(home))
        w.layout("Grid")
        save(theme="FORCE_DARK")
        w.style()
        yield 600
        capture("dark")
    yield 100
    print("PASS", type(w).__name__, flush=True)


def activate(app):
    w = cls(app)

    def mapped(*_):
        print("map seconds", round(time.monotonic() - start, 3), flush=True)

    w.connect("map", mapped)
    w.present()
    steps = exercise(w)

    def advance():
        try:
            GLib.timeout_add(next(steps), advance)
        except StopIteration:
            app.quit()
        except Exception:
            fail(*sys.exc_info())
            app.quit()
        return False

    advance()


home = Path.home()
cls = Monitor if sys.argv[1] == "monitor" else Files
if cls == Files:
    for name in (
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Music",
        "Videos",
        "Projects",
        "Templates",
        "Public",
    ):
        (home / name).mkdir(exist_ok=True)
    (home / "Documents" / "සිංහල.txt").write_text(
        "ALPHA OS Standard 2.0\n\nආයුබෝවන්\n\nThis is a UTF-8 preview test."
    )
    for i in range(5000):
        (home / "Music" / str(i)).touch()
    (home / "Music" / "0").rename(home / "Music" / "0.txt")
    start = time.monotonic()
app = Adw.Application(application_id="org.alpha." + cls.__name__)
app.connect("activate", activate)
app.run([])
sys.exit(bool(errors))
