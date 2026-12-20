"""ALPHA Settings uses GNOME's preferences, desktop handlers and device panels."""
import argparse
import os
import platform
import shutil

from design import Adw, Gdk, Gio, GLib, Gtk, Window, choose, work
from settings_backend import (ALPHA, BLUETOOTH, INTERFACE, WIFI, desktop_app,
                              radio_value, set_radio, set_wallpaper, settings)

SECTIONS = (
    ("appearance", "Appearance", "preferences-desktop-wallpaper"),
    ("desktop", "Desktop", "preferences-desktop"),
    ("display", "Display", "video-display"),
    ("wifi", "Wi-Fi", "network-wireless"),
    ("bluetooth", "Bluetooth", "bluetooth"),
    ("sound", "Sound", "audio-volume-high"),
    ("power", "Power", "battery"),
    ("accessibility", "Accessibility", "preferences-desktop-accessibility"),
    ("keyboard", "Keyboard Shortcuts", "input-keyboard"),
    ("privacy", "Privacy", "security-high"),
    ("defaults", "Default Applications", "application-x-executable"),
    ("compatibility", "Compatibility", "system-software-install"),
    ("system", "System Information", "computer"),
)

INSTALLERS = (
    ("Windows EXE", "application/vnd.microsoft.portable-executable"),
    ("Windows MSI", "application/x-msi"),
    ("Android APK", "application/vnd.android.package-archive"),
    ("Debian package", "application/vnd.debian.binary-package"),
    ("AppImage", "application/vnd.appimage"),
    ("Flatpak bundle", "application/vnd.flatpak"),
    ("Flatpak reference", "application/vnd.flatpak.ref"),
)

SHORTCUTS = (("open-files", "Open ALPHA Files"), ("search", "Open ALPHA Search"))


def row(title, subtitle=""):
    return Adw.ActionRow(title=title, subtitle=subtitle, use_markup=False)


class Settings(Window):
    def __init__(self, app):
        super().__init__(app, "Settings")
        self.pages = Gtk.Stack()
        self.toasts = Adw.ToastOverlay(child=self.pages)
        self.main.set_content(self.toasts)
        self.navigation = {
            key: self.nav(title, icon + "-symbolic", lambda key=key: self.show_section(key))
            for key, title, icon in SECTIONS
        }
        Adw.StyleManager.get_default().connect_object("notify::dark", self.refresh_style, self)
        self.show_section("appearance")

    @staticmethod
    def refresh_style(window, _property):
        window.style()

    def show_section(self, key):
        page = self.pages.get_child_by_name(key)
        if page is None:
            page = Adw.PreferencesPage()
            group = Adw.PreferencesGroup(title=next(title for name, title, _ in SECTIONS if name == key))
            page.add(group)
            getattr(self, key)(group)
            self.pages.add_named(page, key)
        self.pages.set_visible_child(page)
        for name, button in self.navigation.items():
            button.set_active(name == key)
        if self.split.get_collapsed():
            self.split.set_show_sidebar(False)

    def action(self, group, title, callback, detail=""):
        item = row(title, detail)
        button = Gtk.Button(icon_name="go-next-symbolic", valign=Gtk.Align.CENTER,
                            tooltip_text=title)
        button.update_property([Gtk.AccessibleProperty.LABEL], [title])
        button.connect("clicked", lambda *_: callback())
        item.add_suffix(button)
        item.set_activatable_widget(button)
        group.add(item)
        return button

    def launch(self, executable, *args):
        try:
            Gio.Subprocess.new([executable, *args], Gio.SubprocessFlags.NONE)
        except GLib.Error as error:
            choose(self, "Could not open settings", error.message)

    def gnome(self, group, title, panel=None, detail=""):
        args = [panel] if isinstance(panel, str) else panel or []
        button = self.action(group, title, lambda: self.launch(
            "gnome-control-center", *args), detail)
        button.set_sensitive(shutil.which("gnome-control-center") is not None)

    def alpha(self, group, title, app_id, detail=""):
        def launch():
            try:
                app.launch([], self.get_display().get_app_launch_context())
            except GLib.Error as error:
                choose(self, "Could not open " + title, error.message)
        app = desktop_app(app_id)
        self.action(group, title, launch, detail).set_sensitive(app is not None)

    def switch(self, group, title, schema, key, detail=""):
        control = Adw.SwitchRow(title=title, subtitle=detail)
        group.add(control)
        backend = settings(schema)
        if backend and backend.props.settings_schema.has_key(key):
            backend.bind(key, control, "active", Gio.SettingsBindFlags.DEFAULT)
        else:
            control.set_sensitive(False)
            control.set_subtitle("Unavailable on this system")
        return control

    def options(self, group, title, schema, key, entries):
        backend = settings(schema)
        if not entries or backend is None or not backend.props.settings_schema.has_key(key):
            group.add(row(title, "Unavailable on this system"))
            return
        values, titles = zip(*entries)
        model = Gtk.StringList.new(titles)
        control = Adw.ComboRow(title=title, model=model)
        group.add(control)
        syncing = False

        def read(*_):
            nonlocal syncing
            syncing = True
            value = backend.get_value(key).unpack()
            control.set_selected(values.index(value) if value in values else Gtk.INVALID_LIST_POSITION)
            control.set_sensitive(backend.is_writable(key))
            syncing = False

        def changed(*_):
            index = control.get_selected()
            if not syncing and index < len(values):
                kind = backend.get_value(key).get_type_string()
                if not backend.set_value(key, GLib.Variant(kind, values[index])):
                    read()
                    choose(self, "Could not change " + title, "This setting is locked.")

        read()
        control.connect("notify::selected", changed)
        backend.connect("changed::" + key, read)
        backend.connect("writable-changed::" + key, read)

    def appearance(self, group):
        backend = settings(INTERFACE)
        supported = (backend.props.settings_schema.get_key("color-scheme").get_range().unpack()[1]
                     if backend and backend.props.settings_schema.has_key("color-scheme") else ())
        self.options(group, "Style", INTERFACE, "color-scheme",
                     [(key, name) for key, name in (("default", "Default"), ("prefer-light", "Light"),
                                                   ("prefer-dark", "Dark")) if key in supported])
        self.action(group, "Choose Wallpaper…", self.choose_wallpaper,
                    "Apply a local image to light and dark appearance.")
        self.alpha(group, "ALPHA Themes", "alpha-standard-themes.desktop")
        self.gnome(group, "GNOME Appearance", "background")

    def choose_wallpaper(self):
        picker = Gtk.FileDialog(title="Choose Wallpaper")
        images = Gtk.FileFilter(name="Images")
        images.add_pixbuf_formats()
        filters = Gio.ListStore.new(Gtk.FileFilter)
        filters.append(images)
        picker.set_filters(filters)

        def done(dialog, result):
            try:
                image = dialog.open_finish(result)
            except GLib.Error as error:
                if not error.matches(Gtk.dialog_error_quark(), Gtk.DialogError.DISMISSED):
                    choose(self, "Could not choose an image", error.message)
                return
            if path := image.get_path():
                work(self, lambda: set_wallpaper(path), lambda _: self.add_toast("Wallpaper updated"))
            else:
                choose(self, "Choose a local image", "Save the image to this computer first.")

        picker.open(self, None, done)

    def add_toast(self, message):
        self.toasts.add_toast(Adw.Toast.new(message))

    def desktop(self, group):
        self.switch(group, "Hot Corner", INTERFACE, "enable-hot-corners")
        self.switch(group, "Animations", INTERFACE, "enable-animations")
        self.switch(group, "ALPHA Island", ALPHA, "island")
        self.switch(group, "Show Battery Percentage", INTERFACE, "show-battery-percentage")
        self.alpha(group, "ALPHA Themes", "alpha-standard-themes.desktop")
        self.alpha(group, "ALPHA Spaces", "alpha-standard-spaces.desktop")
        self.gnome(group, "GNOME Multitasking", "multitasking")

    def display(self, group):
        self.options(group, "Text Size", INTERFACE, "text-scaling-factor",
                     [(1.0, "100%"), (1.15, "115%"), (1.25, "125%"), (1.5, "150%"), (2.0, "200%")])
        self.switch(group, "Night Light", "org.gnome.settings-daemon.plugins.color", "night-light-enabled")
        self.gnome(group, "GNOME Displays", "display", "Resolution, scaling, arrangement and Night Light schedule")

    def radio(self, group, title, radio):
        control = Adw.SwitchRow(title=title, subtitle="Checking radio…", sensitive=False)
        group.add(control)
        syncing = False
        pending = False
        bus, interface, path, *_ = radio

        def connected(_source, result):
            try:
                proxy = Gio.DBusProxy.new_for_bus_finish(result)
            except GLib.Error:
                control.set_subtitle("Radio unavailable")
                return

            def update(*_):
                nonlocal syncing
                syncing = True
                enabled, status = radio_value(proxy, radio)
                control.set_active(bool(enabled))
                control.set_subtitle(status)
                control.set_sensitive(enabled is not None and not status and not pending)
                syncing = False

            def changed(*_):
                nonlocal pending
                if syncing or pending:
                    return
                pending = True
                control.set_sensitive(False)

                def done(proxy, result):
                    nonlocal pending
                    pending = False
                    try:
                        proxy.call_finish(result)
                    except GLib.Error as error:
                        choose(self, "Could not change " + title, error.message)
                    update()

                set_radio(proxy, radio, control.get_active(), done)

            proxy.connect("g-properties-changed", update)
            proxy.connect("notify::g-name-owner", update)
            control.connect("notify::active", changed)
            update()

        Gio.DBusProxy.new_for_bus(bus, Gio.DBusProxyFlags.DO_NOT_AUTO_START, None, interface,
                                 path, interface, None, connected)

    def wifi(self, group):
        self.radio(group, "Wi-Fi", WIFI)
        self.gnome(group, "GNOME Wi-Fi", "wifi", "Connect to a network or manage saved networks")
        self.alpha(group, "Hardware Center", "alpha-standard-hardware.desktop")

    def bluetooth(self, group):
        self.radio(group, "Bluetooth", BLUETOOTH)
        self.gnome(group, "GNOME Bluetooth", "bluetooth", "Pair, connect and remove devices")

    def sound(self, group):
        self.switch(group, "System Sounds", "org.gnome.desktop.sound", "event-sounds")
        self.gnome(group, "GNOME Sound", "sound", "Volume, inputs, outputs and alert sounds")

    def power(self, group):
        self.options(group, "Screen Blank", "org.gnome.desktop.session", "idle-delay",
                     [(60, "1 minute"), (300, "5 minutes"), (600, "10 minutes"),
                      (900, "15 minutes"), (0, "Never")])
        self.alpha(group, "ALPHA Boost", "alpha-standard-power.desktop", "Select a system power profile")
        self.gnome(group, "GNOME Power", "power", "Battery, automatic suspend and brightness")

    def accessibility(self, group):
        self.switch(group, "High Contrast", "org.gnome.desktop.a11y.interface", "high-contrast")
        self.switch(group, "Screen Reader", "org.gnome.desktop.a11y.applications", "screen-reader-enabled")
        self.switch(group, "On-Screen Keyboard", "org.gnome.desktop.a11y.applications", "screen-keyboard-enabled")
        self.gnome(group, "GNOME Accessibility", "universal-access", "Vision, hearing, typing and pointing")

    def keyboard(self, group):
        backend = settings(ALPHA)
        if backend:
            for key, title in SHORTCUTS:
                item = row(title)
                group.add(item)
                edit = Gtk.Button(label="Edit…", valign=Gtk.Align.CENTER)
                item.add_suffix(edit)
                item.set_activatable_widget(edit)
                edit.connect("clicked", lambda _, key=key, title=title: self.edit_shortcut(backend, key, title))

                def update(*_, key=key, item=item, edit=edit):
                    current = backend.get_strv(key)
                    names = [Gtk.accelerator_get_label(accel, mods)
                             for valid, accel, mods in map(Gtk.accelerator_parse, current) if valid]
                    item.set_subtitle(", ".join(names) if names else "Unassigned")
                    edit.set_sensitive(backend.is_writable(key))

                backend.connect("changed::" + key, update)
                backend.connect("writable-changed::" + key, update)
                update()
        self.gnome(group, "GNOME Keyboard", "keyboard", "Input sources and system shortcuts")

    def edit_shortcut(self, backend, key, title):
        selected = None
        prompt = "Press a key combination with Ctrl, Alt or Super."
        dialog = Adw.MessageDialog(transient_for=self, heading=title, body=prompt)
        for response, label in (("cancel", "Cancel"), ("disable", "Disable"),
                                ("reset", "Restore Default"), ("save", "Set Shortcut")):
            dialog.add_response(response, label)
        dialog.set_response_enabled("save", False)

        def capture(_controller, keyval, _keycode, state):
            nonlocal selected
            mods = state & Gtk.accelerator_get_default_mod_mask()
            if not mods & (Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.ALT_MASK |
                           Gdk.ModifierType.SUPER_MASK) or not Gtk.accelerator_valid(keyval, mods):
                return False
            keyval = Gdk.keyval_to_lower(keyval)
            selected = Gtk.accelerator_name(keyval, mods)
            dialog.set_body(Gtk.accelerator_get_label(keyval, mods))
            dialog.set_response_enabled("save", True)
            return True

        def apply(_dialog, response):
            if response == "save" and not selected:
                return
            if response in ("save", "reset"):
                bindings = [selected] if response == "save" else backend.get_default_value(key).unpack()
                accelerators = {Gtk.accelerator_parse(binding) for binding in bindings}
                for other, name in SHORTCUTS:
                    if other != key and accelerators.intersection(map(Gtk.accelerator_parse, backend.get_strv(other))):
                        choose(self, "Shortcut already assigned", name)
                        return
            if response == "reset":
                backend.reset(key)
            elif response == "disable" or (response == "save" and selected):
                if not backend.set_strv(key, [selected] if response == "save" else []):
                    choose(self, "Could not change " + title, "This setting is locked.")

        capture_keys = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        capture_keys.connect("key-pressed", capture)
        dialog.add_controller(capture_keys)
        dialog.connect("response", apply)
        dialog.present()

    def privacy(self, group):
        schema = "org.gnome.desktop.privacy"
        self.switch(group, "Remember Recent Files", schema, "remember-recent-files")
        self.switch(group, "Disable Camera", schema, "disable-camera")
        self.switch(group, "Disable Microphone", schema, "disable-microphone")
        self.switch(group, "Location Services", "org.gnome.system.location", "enabled")
        self.alpha(group, "ALPHA Shield", "alpha-standard-shield.desktop")
        self.gnome(group, "GNOME Privacy", "privacy")

    def handlers(self, group, title, mime):
        item = row(title)
        group.add(item)

        def update(item):
            current = Gio.AppInfo.get_default_for_type(mime, False)
            item.set_subtitle(current.get_display_name() if current else "No default selected")

        def choose_handler(*_):
            apps = Gio.AppInfo.get_all_for_type(mime)
            if not apps:
                choose(self, title, "No applications are registered for this file type.")
                return
            picker = Gtk.DropDown.new_from_strings([app.get_display_name() for app in apps])
            current = Gio.AppInfo.get_default_for_type(mime, False)
            picker.set_selected(next((i for i, app in enumerate(apps) if current and app.equal(current)),
                                     Gtk.INVALID_LIST_POSITION))

            def apply():
                index = picker.get_selected()
                if index < len(apps):
                    try:
                        apps[index].set_as_default_for_type(mime)
                        update(item)
                    except GLib.Error as error:
                        choose(self, "Could not change " + title, error.message)

            dialog = choose(self, title, "Choose the application used to open these files.", apply)
            dialog.set_response_label("ok", "Set Default")
            dialog.set_extra_child(picker)
            def selected(*_):
                dialog.set_response_enabled("ok", picker.get_selected() < len(apps))
            picker.connect("notify::selected", selected)
            selected()

        button = Gtk.Button(label="Change…", valign=Gtk.Align.CENTER)
        button.connect("clicked", choose_handler)
        item.add_suffix(button)
        item.set_activatable_widget(button)
        Gio.AppInfoMonitor.get().connect_object("changed", update, item)
        update(item)

    def defaults(self, group):
        for title, mime in (("Email", "x-scheme-handler/mailto"),
                            ("Text Documents", "text/plain"), ("PDF Documents", "application/pdf"),
                            ("PNG Images", "image/png")):
            self.handlers(group, title, mime)
        self.gnome(group, "GNOME Apps", "applications",
                   "Web browser, email, calendar and media")

    def compatibility(self, group):
        self.alpha(group, "ALPHA Fusion", "alpha-standard-fusion.desktop",
                   "Review and open Windows, Android and Linux installers")
        self.alpha(group, "App Center", "alpha-standard-apps.desktop")
        for title, executable in (("Wine", "wine"), ("Waydroid", "waydroid"), ("Flatpak", "flatpak"),
                                  ("GDebi", "gdebi-gtk")):
            group.add(row(title, "Available" if shutil.which(executable) else "Unavailable"))
        for title, mime in INSTALLERS:
            self.handlers(group, title, mime)

    def system(self, group):
        os_release = platform.freedesktop_os_release()
        group.add(row("Operating System", os_release.get("PRETTY_NAME", platform.system())))
        group.add(row("Kernel", platform.release()))
        group.add(row("Architecture", platform.machine()))
        group.add(row("Hostname", platform.node()))
        self.alpha(group, "Hardware Center", "alpha-standard-hardware.desktop")
        self.gnome(group, "GNOME About", ("system", "about"))
        self.gnome(group, "All GNOME Settings")


def main():
    if not os.geteuid():
        raise SystemExit("Run as your desktop user")
    app = Adw.Application(application_id="org.alpha.Settings",
                          flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
    parser = argparse.ArgumentParser()
    parser.add_argument("--page", choices=[key for key, _, _ in SECTIONS])

    def activate(app, page=None):
        window = app.get_active_window() or Settings(app)
        if page:
            window.show_section(page)
        window.present()

    def command(app, invocation):
        try:
            args = parser.parse_args(invocation.get_arguments()[1:])
        except SystemExit as result:
            return result.code
        activate(app, args.page)
        return 0

    app.connect("activate", activate)
    app.connect("command-line", command)
    return app.run()


if __name__ == "__main__":
    raise SystemExit(main())
