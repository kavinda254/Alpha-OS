#!/usr/bin/python3
"""ALPHA desktop tools. Run as the signed-in user."""
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gio, GLib, Gtk, Gdk
from engine import calculate, files, transfer
from files_bridge import open_folder, open_result, phone_devices, regular_stamp, send_phone
import vault

PAGES = ("Island", "Motion", "Spaces", "Connect", "Shield", "Recovery", "Search", "Themes")
GS = "gsconnect@andyholmes.github.io"
PANEL = "dash-to-panel@jderose9.github.com"
CSS = b"""
window.alpha, .alpha list, .alpha row {background:#10152f;color:#ecf4ff;}
.alpha label {color:#ecf4ff;}
.alpha button, .alpha entry, .alpha spinbutton {background:#212d52;color:#f5f9ff;border:1px solid #364974;
 border-radius:10px; padding:8px 12px; box-shadow:none;text-shadow:none;}
.alpha button:hover, .alpha button:focus {background:#215db1;}
.alpha .brand {color:#7ce7ff;font-size:13px;font-weight:bold;letter-spacing:2px;}
.alpha .title {font-size:26px;font-weight:bold;}
.alpha .note {color:#b9ccee;font-size:14px;}
.alpha .pill {background:#203e69;color:#91efff;padding:10px;border-radius:20px;}
.alpha .active {background:#2365bd;}
"""


def media(action):
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    names, = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus",
                           "org.freedesktop.DBus", "ListNames", None, None, 0, 2000).unpack()
    for name in names:
        if name.startswith("org.mpris.MediaPlayer2."):
            bus.call_sync(name, "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player",
                          action, None, None, 0, 3000)
            return
    raise ValueError("Open a music player with MPRIS support first.")


def setting(schema):
    if not Gio.SettingsSchemaSource.get_default().lookup(schema, True):
        raise ValueError("Missing settings schema: " + schema)
    return Gio.Settings.new(schema)


def toggle_extension(uuid, enable):
    shell = setting("org.gnome.shell")
    for key, add in (("disabled-extensions", not enable), ("enabled-extensions", enable)):
        current = [x for x in shell.get_strv(key) if x != uuid]
        if add:
            current.append(uuid)
        if not shell.set_strv(key, current):
            raise ValueError("The desktop extension policy is locked.")


def label(text, style="note"):
    widget = Gtk.Label(label=text, xalign=0, wrap=True, max_width_chars=57)
    widget.get_style_context().add_class(style)
    return widget


class Desktop(Gtk.Window):
    def __init__(self, page, selected=None):
        super().__init__(title="ALPHA " + page, default_width=560)
        self.get_style_context().add_class("alpha")
        self.options = setting("org.alpha.desktop")
        self.body = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, margin=24)
        self.add(self.body)
        self.body.add(label("α    ALPHA  /  STANDARD  2.0", "brand"))
        self.body.add(label(page, "title"))
        self.status = label("")
        self.status.set_selectable(True)
        self.connect("key-press-event", self.key)
        if page == "Connect":
            self.phone(selected)
        else:
            getattr(self, page.lower())()
        self.body.add(self.status)

    def key(self, widget, event):
        if event.keyval == Gdk.KEY_Escape:
            self.close()
            return True
        return False

    def invoke(self, fn):
        try:
            fn()
        except Exception as exc:
            self.status.set_text(str(exc)[:450])

    def background(self, operation, finished, failed=None):
        def work():
            try:
                result = operation()
            except Exception as exc:
                error = str(exc)[:450]
                GLib.idle_add(failed or self.status.set_text, error)
            else:
                GLib.idle_add(finished, result)
        threading.Thread(target=work, daemon=True).start()

    def button(self, name, fn, box=None):
        button = Gtk.Button(label=name)
        button.connect("clicked", lambda *_: self.invoke(fn))
        (box or self.body).add(button)
        return button

    def row(self):
        row = Gtk.Box(spacing=8, homogeneous=True)
        self.body.add(row)
        return row

    def entry(self, placeholder):
        entry = Gtk.Entry(placeholder_text=placeholder)
        self.body.add(entry)
        return entry

    def command(self, args, confirm=None):
        if confirm:
            dialog = Gtk.MessageDialog(transient_for=self, modal=True, text=confirm,
                                       buttons=Gtk.ButtonsType.OK_CANCEL,
                                       message_type=Gtk.MessageType.WARNING)
            dialog.set_default_response(Gtk.ResponseType.CANCEL)
            answer = dialog.run()
            dialog.destroy()
            if answer != Gtk.ResponseType.OK:
                return
        proc = Gio.Subprocess.new(args, Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_PIPE)

        def done(process, res):
            try:
                _, out, err = process.communicate_utf8_finish(res)
                result = out.strip() if process.get_successful() else err.strip() or "Command failed"
                self.status.set_text(result[:420] or "Finished")
            except GLib.Error as exc:
                self.status.set_text(exc.message)
        proc.communicate_utf8_async(None, None, done)

    def choose(self, save=False):
        dialog = Gtk.FileChooserNative.new("New destination" if save else "Choose file", self,
                Gtk.FileChooserAction.SAVE if save else Gtk.FileChooserAction.OPEN,
                "Select", "Cancel")
        path = dialog.get_filename() if dialog.run() == Gtk.ResponseType.ACCEPT else None
        dialog.destroy()
        return path

    def island(self):
        enabled = Gtk.CheckButton(label="Show the notification pill in the panel")
        self.options.bind("island", enabled, "active", Gio.SettingsBindFlags.DEFAULT)
        self.body.add(enabled)
        self.body.add(label("Music  ·  first available MPRIS player"))
        row = self.row()
        for title, action in (("Previous", "Previous"), ("Play / Pause", "PlayPause"), ("Next", "Next")):
            self.button(title, lambda a=action: media(a), row)
        self.body.add(label("Copy a local file or download over HTTPS. Progress appears in the pill."))
        src = self.entry("File path or https://…")
        bar = Gtk.ProgressBar(show_text=True)
        cancel = threading.Event()

        def start():
            source = src.get_text().strip()
            if not source:
                raise ValueError("Choose a source first.")
            dest = self.choose(True)
            if not dest:
                return
            cancel.clear()
            go.set_sensitive(False)
            stop.set_sensitive(True)
            last = 0

            def display(done, total):
                if total:
                    bar.set_fraction(min(1, done/total))
                else:
                    bar.pulse()
                text = f"{done/1048576:.1f} MiB" if not total else f"{done/total:.0%}"
                bar.set_text(text)
                self.options.set_string("progress", "Transfer  " + text)

            def update(done, total):
                nonlocal last
                if time.monotonic() - last > .4 or done == total:
                    last = time.monotonic()
                    GLib.idle_add(display, done, total)

            def finished(message):
                self.options.reset("progress")
                self.status.set_text(message)
                go.set_sensitive(True)
                stop.set_sensitive(False)

            def work():
                try:
                    transfer(source, dest, update, cancel.is_set)
                    GLib.idle_add(finished, "Saved " + dest)
                except Exception as exc:
                    GLib.idle_add(finished, str(exc))
            threading.Thread(target=work, daemon=False).start()

        row = self.row()
        self.button("Browse…", lambda: src.set_text(self.choose() or src.get_text()), row)
        go = self.button("Save as…", start, row)
        stop = self.button("Cancel", cancel.set, row)
        stop.set_sensitive(False)
        self.connect("delete-event", lambda *_: stop.get_sensitive())
        self.body.add(bar)

    def motion(self):
        self.body.add(label("Keep the original ALPHA handwriting and window effects. Reduced motion also skips the welcome."))
        for title, schema, key in (
            ("Desktop animations", "interface", "enable-animations"),
            ("Event sounds and welcome chime", "sound", "event-sounds")):
            check = Gtk.CheckButton(label=title)
            setting("org.gnome.desktop."+schema).bind(key, check, "active", Gio.SettingsBindFlags.DEFAULT)
            self.body.add(check)
        row = self.row()
        for name, on in (("Enable ALPHA Motion", True), ("Use GNOME effects", False)):
            self.button(name, lambda flag=on: toggle_extension("alpha-motion@alpha-os", flag), row)

    def spaces(self):
        self.body.add(label("Choose a workspace by number. Its wallpaper, panel shortcut and notification preference follow you when you switch."))
        number = Gtk.SpinButton.new_with_range(1, 36, 1)
        self.body.add(number)
        name = self.entry("Activity name")
        wallpaper = self.entry("Wallpaper path · blank inherits your desktop")
        self.button("Choose wallpaper…", lambda: wallpaper.set_text(self.choose() or wallpaper.get_text()))
        apps = Gtk.ComboBoxText()
        apps.append("-", "No panel shortcut")
        for app in sorted(Gio.AppInfo.get_all(), key=lambda a: a.get_name().casefold()):
            if app.should_show() and app.get_id():
                apps.append(app.get_id(), app.get_name())
        self.body.add(apps)
        alerts = Gtk.CheckButton(label="Show notification banners")
        self.body.add(alerts)

        def key():
            return str(number.get_value_as_int()-1)

        def load(*_):
            profile = json.loads(self.options.get_string("spaces")).get(key(), {})
            name.set_text(profile.get("name", ""))
            uri = profile.get("wallpaper")
            wallpaper.set_text(Gio.File.new_for_uri(uri).get_path() if uri else "")
            apps.set_active_id(profile.get("shortcut") or "-")
            alerts.set_active(profile.get("alerts", True))

        def save(remove=False):
            profiles = json.loads(self.options.get_string("spaces"))
            if remove:
                profiles.pop(key(), None)
            else:
                path = wallpaper.get_text()
                if path and not Path(path).is_file():
                    raise ValueError("Choose an existing wallpaper.")
                app = apps.get_active_id()
                profiles[key()] = dict(name=name.get_text()[:28], alerts=alerts.get_active(),
                                       wallpaper=Path(path).resolve().as_uri() if path else "",
                                       shortcut=app if app != "-" else "")
            self.options.set_string("spaces", json.dumps(profiles))
            load()
            self.status.set_text("Saved workspace " + str(int(key())+1))
        number.connect("value-changed", load)
        load()
        row = self.row()
        self.button("Save activity", save, row)
        self.button("Clear activity", lambda: save(True), row)
        self.button("App routing…", lambda: self.command(["gnome-extensions", "prefs",
                    "auto-move-windows@gnome-shell-extensions.gcampax.github.com"]), row)

    def connect_phone(self):
        toggle_extension(GS, True)
        self.command(["gnome-extensions", "prefs", GS])

    def phone(self, selected=None):
        self.body.add(label("Pair with KDE Connect on the same trusted network. Enable only the permissions you want on each device."))
        self.button("Enable GSConnect and pair a phone…", self.connect_phone)
        self.body.add(label("Use the paired device’s plugin settings for notification sync, clipboard sharing, media and remote input."))
        self.button("Device and plugin settings…", lambda: self.command(["gnome-extensions", "prefs", GS]))
        self.button("Open ALPHA Files", lambda: open_folder(Path.home()))
        self.button("Disable phone integration", lambda: toggle_extension(GS, False))
        if selected is not None:
            self.phone_share(Path(selected))

    def phone_share(self, file):
        self.body.add(label("Send " + file.name))
        devices = Gtk.ComboBoxText()
        self.body.add(devices)
        available = None

        def send():
            index = devices.get_active()
            if available is None or index < 0:
                return
            session, owner, choices = available
            name, target = choices[index]
            prompt = Gtk.MessageDialog(transient_for=self, modal=True,
                                       buttons=Gtk.ButtonsType.CANCEL,
                                       text=f"Send {file.name} to {name}?")
            prompt.add_button("Send File", Gtk.ResponseType.OK)
            prompt.set_default_response(Gtk.ResponseType.CANCEL)
            accepted = prompt.run() == Gtk.ResponseType.OK
            prompt.destroy()
            if accepted:
                send_button.set_sensitive(False)
                def done(message):
                    self.status.set_text(message)
                    send_button.set_sensitive(True)
                self.background(lambda: send_phone(session, owner, target, file, stamp),
                                lambda _: done("File handed to GSConnect."), done)

        send_button = self.button("Send to Selected Device…", send)
        devices.connect("changed", lambda *_: send_button.set_sensitive(devices.get_active() >= 0))

        def discover():
            nonlocal available, stamp
            available = None
            devices.remove_all()
            send_button.set_sensitive(False)
            stamp = regular_stamp(file)
            refresh.set_sensitive(False)
            self.status.set_text("Finding paired devices…")

            def found(result):
                nonlocal available
                available = result
                for name, _ in result[2]:
                    devices.append_text(name)
                refresh.set_sensitive(True)
                self.status.set_text("Choose a paired device." if result[2] else
                                     "No paired devices with file sharing are connected.")

            def unavailable(_):
                refresh.set_sensitive(True)
                self.status.set_text("GSConnect is unavailable. Enable it and pair a phone, then refresh.")

            self.background(phone_devices, found, unavailable)

        stamp = None
        refresh = self.button("Refresh Paired Devices", discover)
        self.invoke(discover)

    def shield(self):
        self.secure_folder()
        self.body.add(label("Privacy  ·  changes apply to this account"))
        for title, key in (("Disable camera", "disable-camera"), ("Disable microphone", "disable-microphone"),
                           ("Remember recent files", "remember-recent-files")):
            privacy = setting("org.gnome.desktop.privacy")
            if privacy.props.settings_schema.has_key(key):
                check = Gtk.CheckButton(label=title)
                privacy.bind(key, check, "active", Gio.SettingsBindFlags.DEFAULT)
                self.body.add(check)
        row = self.row()
        for title, panel in (("App permissions", "applications"), ("Privacy settings", "privacy")):
            self.button(title, lambda p=panel: self.command(["gnome-control-center", p]), row)
        self.button("Review Flatpak permissions", lambda: self.command(["flatpak", "permissions"]))
        self.body.add(label("Firewall  ·  administrator approval required"))
        if not Path("/usr/sbin/ufw").exists():
            self.button("Install Ubuntu firewall…", lambda: self.command(
                ["pkexec", "/usr/bin/apt-get", "install", "-y", "ufw"],
                "Download and install UFW from your configured repositories? Reopen Shield after installation."))
        else:
            row = self.row()
            for action in ("status", "enable", "disable"):
                args = ["pkexec", "/usr/sbin/ufw"] + ([] if action == "status" else ["--force"]) + [action]
                warning = {"enable": "Enable firewall? Remote sessions may disconnect.",
                           "disable": "Disable firewall protection?"}.get(action)
                self.button(action.title(), lambda a=args, w=warning: self.command(a, w), row)

    def secure_folder(self):
        _, encrypted, folder = vault.locations()
        self.body.add(label("Secure Folder"))
        summary = label("")
        self.body.add(summary)
        row = self.row()
        busy = False

        def refresh():
            unlocked = vault.mounted(folder)
            summary.set_text("Unlocked. Close files before locking." if unlocked else
                             "Locked. Unlock with your Shield passphrase.")
            unlock.set_sensitive(not unlocked and not busy)
            browse.set_sensitive(unlocked and not busy)
            lock.set_sensitive(unlocked and not busy)

        def perform(operation, password=""):
            nonlocal busy
            busy = True
            refresh()

            def done(message):
                nonlocal busy
                busy = False
                self.status.set_text(message)
                refresh()

            def failure(error):
                done(error if operation == "unlock" else
                     "Could not lock. Close files and terminals using this folder, then try again.")

            self.background(lambda: vault.action(operation, password),
                            lambda _: done("Secure Folder " + ("locked." if operation == "lock" else "unlocked.")),
                            failure)

        def ask():
            create = not (encrypted/"gocryptfs.conf").is_file()
            dialog = Gtk.Dialog(title="Create Secure Folder" if create else "Unlock Secure Folder",
                                transient_for=self, modal=True)
            dialog.add_button("Cancel", Gtk.ResponseType.CANCEL)
            dialog.add_button("Create and Unlock" if create else "Unlock", Gtk.ResponseType.OK)
            dialog.set_default_response(Gtk.ResponseType.CANCEL)
            fields = dialog.get_content_area()
            entry = Gtk.Entry(placeholder_text="Passphrase", visibility=False)
            fields.add(entry)
            repeat = Gtk.Entry(placeholder_text="Repeat passphrase", visibility=False)
            if create:
                fields.add(label("Keep your passphrase. Shield cannot recover it."))
                fields.add(repeat)
            fields.show_all()
            accepted = dialog.run() == Gtk.ResponseType.OK
            password = entry.get_text()
            matches = not create or password == repeat.get_text()
            entry.set_text("")
            repeat.set_text("")
            dialog.destroy()
            if accepted:
                if not matches:
                    raise ValueError("The passphrases do not match.")
                perform("unlock", password)

        def browse_unlocked():
            if not vault.mounted(folder):
                refresh()
                raise ValueError("Unlock the Secure Folder first.")
            open_folder(folder)

        unlock = self.button("Unlock…", ask, row)
        browse = self.button("Open in Files", browse_unlocked, row)
        lock = self.button("Lock", lambda: perform("lock"), row)
        self.connect("delete-event", lambda *_: busy)
        refresh()

    def recovery(self):
        self.body.add(label("System snapshots  ·  Timeshift"))
        self.button("Create or restore a system snapshot…", lambda: self.command(["timeshift-launcher"]))
        self.body.add(label("Personal files  ·  Déjà Dup"))
        self.button("Back up or restore files…", lambda: self.command(["deja-dup"]))
        self.body.add(label("Boot repair  ·  installed system only"))
        self.button("Check GRUB configuration syntax", lambda: self.command(
            ["pkexec", "/usr/bin/grub-script-check", "/boot/grub/grub.cfg"]))
        self.button("Regenerate boot menu…", lambda: self.command(["pkexec", "/usr/sbin/update-grub"],
            "Rebuild this system’s GRUB menu? Keep a recovery USB and backup. This does not reinstall EFI loaders."))
        self.button("Inspect drives and partitions", lambda: self.command(["lsblk", "-o", "NAME,SIZE,FSTYPE,MOUNTPOINT"]))

    def search(self):
        query = self.entry("Alt + Space   ·   Apps, files, arithmetic or system commands")
        results = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.body.add(results)
        commands = {"Settings": ["gtk-launch", "org.alpha.Settings"], "Lock screen": ["loginctl", "lock-session"],
                    "Log out…": ["gnome-session-quit", "--logout"], "Power off…": ["gnome-session-quit", "--power-off"],
                    "Home folder": None}
        apps = [a for a in Gio.AppInfo.get_all() if a.should_show()]
        self.pending = 0
        self.generation = 0

        def add(title, fn):
            if len(results.get_children()) < 7:
                button = self.button(title[:58], fn, results)
                button.show()

        def append_files(paths, generation):
            if generation != self.generation:
                return
            for path in paths:
                if path.is_dir():
                    add("Folder  /  "+path.name, lambda p=path: open_folder(p))
                elif len(results.get_children()) < 7:
                    row = Gtk.Box(spacing=6)
                    open_file = Gtk.Button(label=("File  /  "+path.name)[:58], hexpand=True)
                    open_file.connect("clicked", lambda _, p=path: self.invoke(
                        lambda: open_result(p)))
                    row.pack_start(open_file, True, True, 0)
                    self.button("Show in Files", lambda p=path: open_folder(p.parent, p), row)
                    results.add(row)
                    row.show_all()

        def refresh():
            self.pending = 0
            term = query.get_text().strip().casefold()
            for child in results.get_children():
                child.destroy()
            value = calculate(term)
            if value is not None:
                add("Copy result   /   "+str(value), lambda: Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).set_text(str(value), -1))
            for name, args in commands.items():
                if term in name.casefold():
                    add(name, lambda a=args: self.command(a) if a else open_folder(Path.home()))
            for app in apps:
                if term and term in app.get_name().casefold():
                    add("App   /   "+app.get_name(), lambda a=app: a.launch([], None))
            if len(term) >= 2 and len(results.get_children()) < 7:
                from itertools import islice
                def scan(generation):
                    paths = list(islice(files(Path.home(), term, folders=True, excluded=vault.locations()[0]), 7))
                    GLib.idle_add(append_files, paths, generation)
                threading.Thread(target=scan, args=(self.generation,), daemon=True).start()

        def changed(*_):
            self.generation += 1
            if self.pending:
                GLib.source_remove(self.pending)
            self.pending = GLib.timeout_add(220, refresh)

        def activate(*_):
            if not self.pending and results.get_children():
                first = results.get_children()[0]
                (first.get_children()[0] if isinstance(first, Gtk.Box) else first).clicked()
        query.connect("changed", changed)
        query.connect("activate", activate)
        self.query = query
        refresh()
        query.grab_focus()

    def themes(self):
        panel_schema = "org.gnome.shell.extensions.dash-to-panel"
        if Gio.SettingsSchemaSource.get_default().lookup(panel_schema, True):
            self.desktop_layouts(setting(panel_schema))
        interface = setting("org.gnome.desktop.interface")
        self.body.add(label("Appearance"))
        row = self.row()
        self.button("Light", lambda: interface.set_string("color-scheme", "default"), row)
        self.button("Dark", lambda: interface.set_string("color-scheme", "prefer-dark"), row)
        self.button("Wallpaper…", lambda: self.command(["/usr/local/bin/alpha-background-settings"]), row)
        self.body.add(label("ALPHA Files accent"))
        accent = Gtk.ComboBoxText()
        for key, title in (("electric", "Electric"), ("royal", "Royal"), ("cyan", "Cyan")):
            accent.append(key, title)
        self.options.bind("files-accent", accent, "active-id", Gio.SettingsBindFlags.DEFAULT)
        self.body.add(accent)

    def desktop_layouts(self, panel):
        self.body.add(label("Desktop layout  ·  apply immediately"))
        layouts = {"Original": (52, 100, 0, 0, "BOTTOM"),
                   "Classic": (40, 100, 0, 0, "TOP"),
                   "Floating": (54, 82, 9, 18, "BOTTOM"),
                   "Minimal": (32, 70, 2, 6, "BOTTOM"),
                   "Touch": (76, 100, 4, 12, "BOTTOM")}
        keys = ("panel-sizes", "panel-lengths", "panel-top-bottom-margins",
                "global-border-radius", "panel-positions")
        buttons = {}

        def apply(name):
            for key, value in zip(keys, layouts[name]):
                if name == "Original":
                    panel.reset(key)
                elif type(value) == int and key in keys[2:4]:
                    panel.set_int(key, value)
                else:
                    panel.set_string(key, json.dumps({"0": value}))
            toggle_extension(PANEL, True)
            self.options.set_string("layout", name)
            for title, item in buttons.items():
                item.get_style_context().remove_class("active")
            buttons[name].get_style_context().add_class("active")
            self.status.set_text(name+"  ·  "+str(layouts[name][0])+" px panel on the first screen")
        for name in layouts:
            buttons[name] = self.button(name, lambda n=name: apply(n))


def style():
    provider = Gtk.CssProvider()
    provider.load_from_data(CSS)
    Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), provider, 600)


if __name__ == "__main__":
    page = sys.argv[1]
    if page in ("PlayPause", "Previous", "Next"):
        try:
            media(page)
        except (GLib.Error, ValueError) as exc:
            subprocess.run(["zenity", "--info", "--no-markup", "--text", str(exc)])
    elif page in PAGES:
        style()
        win = Desktop(page, sys.argv[2] if page == "Connect" and len(sys.argv) == 3 else None)
        win.connect("destroy", Gtk.main_quit)
        win.show_all()
        Gtk.main()
        Gio.Settings.sync()
