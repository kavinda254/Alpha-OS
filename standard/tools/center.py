"""ALPHA desktop controls. All operations run as the signed-in user."""
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ACTIONS = {
    "apps": ("App Center", {
        "Install or run a local file…": [sys.executable, str(HERE / "fusion.py")],
        "Browse software and manage installed apps": ["gnome-software"],
    }),
    "hardware": ("Hardware Center", {
        "Diagnose Wi-Fi and RTL8192FU": [sys.executable, str(HERE / "inspect_alpha.py"), "wifi"],
        "Inspect disks (read only)": [sys.executable, str(HERE / "inspect_alpha.py"), "disks"],
        "Scan for Wi-Fi networks": ["nmcli", "-w", "15", "device", "wifi", "list", "--rescan", "yes"],
        "Enable Wi-Fi": ["nmcli", "radio", "wifi", "on"],
        "Show adapters and drivers": ["nmcli", "-f", "GENERAL", "device", "show"],
        "Check recommended drivers": ["ubuntu-drivers", "devices"],
        "Review and install drivers…": ["/usr/local/bin/alpha-drivers"],
    }),
    "desktop": ("Desktop", {
        "ALPHA Settings": ["gtk-launch", "org.alpha.Settings"],
        "Appearance": ["/usr/local/bin/alpha-background-settings"],
        "GNOME Settings": ["gnome-control-center"],
        "Motion · Enable animations": ["gsettings", "set", "org.gnome.desktop.interface", "enable-animations", "true"],
        "Motion · Reduce animations": ["gsettings", "set", "org.gnome.desktop.interface", "enable-animations", "false"],
        "Themes · Panel layout": ["gnome-extensions", "enable", "dash-to-panel@jderose9.github.com"],
        "Themes · GNOME layout": ["gnome-extensions", "disable", "dash-to-panel@jderose9.github.com"],
        "Spaces · Enable app routing": ["gnome-extensions", "enable", "auto-move-windows@gnome-shell-extensions.gcampax.github.com"],
        "Spaces · Assign applications…": ["gnome-extensions", "prefs", "auto-move-windows@gnome-shell-extensions.gcampax.github.com"],
        "Connect · Enable phone integration": ["gnome-extensions", "enable", "gsconnect@andyholmes.github.io"],
        "Connect · Pair devices…": ["gnome-extensions", "prefs", "gsconnect@andyholmes.github.io"],
        "Spaces · Workspace settings": ["gnome-control-center", "multitasking"],
        "Connect · Bluetooth": ["gnome-control-center", "bluetooth"],
        "Shield · Privacy": ["gnome-control-center", "privacy"],
    }),
}


def wallpaper(file, run=subprocess.run):
    path = Path(file).resolve(strict=True)
    if not path.is_file() or path.suffix.lower() not in {".png", ".jpg", ".jpeg", ".webp"}:
        raise ValueError("Choose a PNG, JPEG or WebP image.")
    for key in ("picture-uri", "picture-uri-dark"):
        run(["gsettings", "set", "org.gnome.desktop.background", key, path.as_uri()], check=True)


def window(kind):
    import gi
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk, GLib, GdkPixbuf
    from concurrent.futures import ThreadPoolExecutor
    title, actions = ACTIONS[kind]
    win = Gtk.Window(title="ALPHA " + title, default_width=500, default_height=420)
    panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin=16)
    win.add(panel)
    output = Gtk.TextView(editable=False, wrap_mode=Gtk.WrapMode.WORD_CHAR)
    status = output.get_buffer()
    pool = ThreadPoolExecutor(max_workers=1)

    def finish(future):
        try:
            result = future.result()
            message = result.stdout + result.stderr
            status.set_text(message or ("Done" if not result.returncode else "Command failed"))
        except (OSError, subprocess.SubprocessError) as exc:
            status.set_text(str(exc))
        panel.set_sensitive(True)
        return False

    def start(button, args):
        panel.set_sensitive(False)
        status.set_text("Working…")
        job = pool.submit(subprocess.run, args, capture_output=True, text=True,
                          errors="replace", env={**os.environ, "GSK_RENDERER": "cairo"})
        job.add_done_callback(lambda f: GLib.idle_add(finish, f))

    def choose(button):
        picker = Gtk.FileChooserNative.new("Choose wallpaper", win, Gtk.FileChooserAction.OPEN,
                                           "Apply to light and dark", "Cancel")
        try:
            if picker.run() == Gtk.ResponseType.ACCEPT:
                file = picker.get_filename()
                GdkPixbuf.Pixbuf.new_from_file_at_scale(file, 64, 64, True)
                wallpaper(file)
                status.set_text("Wallpaper updated")
        except (ValueError, OSError, GLib.Error, subprocess.SubprocessError) as exc:
            status.set_text(str(exc))
        finally:
            picker.destroy()

    for label, args in actions.items():
        button = Gtk.Button(label=label)
        button.connect("clicked", start, args)
        panel.pack_start(button, False, False, 0)
    if kind == "desktop":
        button = Gtk.Button(label="Choose wallpaper directly…")
        button.connect("clicked", choose)
        panel.pack_start(button, False, False, 0)
    scroll = Gtk.ScrolledWindow()
    scroll.add(output)
    panel.pack_start(scroll, True, True, 0)
    win.connect("destroy", Gtk.main_quit)
    return win


if __name__ == "__main__":
    if not os.geteuid():
        sys.exit("Sign in as a desktop user.")
    win = window(sys.argv[1])
    from gi.repository import Gtk
    win.show_all()
    Gtk.main()
