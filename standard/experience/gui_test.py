"""Capture real GTK windows with isolated settings, without running admin actions."""
import os
import sys
from pathlib import Path
import time
os.environ["GSETTINGS_BACKEND"] = "memory"
sys.path.insert(0, sys.argv[1])
from experience import Desktop, PAGES, Gtk, Gdk, GLib, setting, style

out = Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
style()
assert "alpha-island@alpha-os" in setting("org.gnome.shell").get_strv("enabled-extensions")
assert "<Alt>space" not in setting("org.gnome.desktop.wm.keybindings").get_strv("activate-window-menu")


def wait(ms):
    loop = GLib.MainLoop()
    GLib.timeout_add(ms, loop.quit)
    loop.run()


def find(widget, title):
    if isinstance(widget, Gtk.Button) and widget.get_label() == title:
        return widget
    if isinstance(widget, Gtk.Container):
        for child in widget.get_children():
            answer = find(child, title)
            if answer:
                return answer


for page in PAGES:
    win = Desktop(page)
    win.show_all()
    if page == "Search":
        win.query.set_text("(1920 * 1080) / 1024")
    if page == "Spaces":
        fields = [w for w in win.body.get_children() if type(w) == Gtk.Entry]
        fields[0].set_text("Studio")
        find(win, "Save activity").clicked()
        assert "Studio" in win.options.get_string("spaces")
    if page == "Island":
        check = find(win, "Show the notification pill in the panel")
        check.set_active(False)
        assert not win.options.get_boolean("island")
        check.set_active(True)
    if page == "Motion":
        check = find(win, "Desktop animations")
        check.set_active(False)
        assert not setting("org.gnome.desktop.interface").get_boolean("enable-animations")
        check.set_active(True)
    if page == "Shield":
        check = find(win, "Remember recent files")
        check.set_active(False)
        assert not setting("org.gnome.desktop.privacy").get_boolean("remember-recent-files")
    if page == "Recovery":
        find(win, "Inspect drives and partitions").clicked()
    if page == "Connect":
        assert find(win, "Device and plugin settings…")
    if page == "Themes":
        for name in ("Original", "Classic", "Minimal", "Touch", "Floating"):
            find(win, name).clicked()
            assert win.options.get_string("layout") == name, win.status.get_text()
    wait(450)
    if page == "Search":
        assert find(win, "Copy result   /   2025.0")
    if page == "Recovery":
        assert "NAME" in win.status.get_text(), win.status.get_text()
    surface = win.get_window()
    pix = Gdk.pixbuf_get_from_window(surface, 0, 0, surface.get_width(), surface.get_height())
    pix.savev(str(out/(page+".png")), "png", [], [])
    print(page, surface.get_width(), surface.get_height())
    win.destroy()
