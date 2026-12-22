"""Exercise packaged Settings, GTK controls, and real Gio settings writes."""
import os
from pathlib import Path
import subprocess
import time

from settings import Adw, Gdk, Gio, GLib, Gtk, Settings, SECTIONS
from settings_backend import ALPHA, BACKGROUND, BLUETOOTH, INTERFACE, WIFI, desktop_app, set_wallpaper, settings


def iterate_until(predicate):
    context = GLib.MainContext.default()
    for _ in range(250):
        while context.pending():
            context.iteration(False)
        if predicate():
            return
        time.sleep(.02)
    raise AssertionError("Desktop change did not reach the settings backend")


def descendants(widget):
    yield widget
    child = widget.get_first_child()
    while child:
        yield from descendants(child)
        child = child.get_next_sibling()


def control(window, title):
    return next(w for w in descendants(window.pages.get_visible_child())
                if isinstance(w, Adw.PreferencesRow) and w.get_title() == title)


session_bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def change_switch(window, page, title, schema, key):
    window.show_section(page)
    backend = settings(schema)
    assert backend is not None, f"Missing GSettings schema: {schema}.{key}"
    old = backend.get_boolean(key)
    switch = control(window, title)
    assert switch.get_active() == old, title
    switch.set_active(not old)
    iterate_until(lambda: backend.get_boolean(key) != old)
    assert switch.get_active() != old, title


def radio_service(radio, initial):
    _, interface, path, key, inverted, available, hardware = radio
    bus = session_bus
    bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                  "RequestName", GLib.Variant("(su)", (interface, 0)), None,
                  Gio.DBusCallFlags.NONE, 2000, None)
    values = {key: initial, hardware: not inverted}
    if available:
        values[available] = 1 if available == "RadioFlags" else True
    properties = []
    for name in values:
        kind = "u" if name == "RadioFlags" else "b"
        mode = "readwrite" if name == key else "read"
        properties.append(f'<property name="{name}" type="{kind}" access="{mode}"/>')
    properties = "".join(properties)
    xml = Gio.DBusNodeInfo.new_for_xml(f'<node><interface name="{interface}">{properties}</interface></node>')

    def read(_connection, _sender, _path, _interface, name):
        return GLib.Variant("u" if name == "RadioFlags" else "b", values[name])

    def write(connection, _sender, _path, _interface, name, value):
        values[name] = value.unpack()
        connection.emit_signal(None, path, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                               GLib.Variant("(sa{sv}as)", (interface, {name: value}, [])))
        return True

    bus.register_object(path, xml.interfaces[0], None, read, write)
    return values


def default_handlers(window):
    for i in (1, 2):
        path = Path(os.environ["XDG_DATA_HOME"]) / f"applications/org.alpha.SettingsFixture{i}.desktop"
        path.write_text(f"[Desktop Entry]\nType=Application\nName=Settings Fixture {i}\n"
                        "Exec=/usr/bin/true %f\nMimeType=text/plain;application/x-msi;\n")
    subprocess.run(["update-desktop-database", str(path.parent)], check=True)
    original = Gio.DesktopAppInfo.new("org.alpha.SettingsFixture1.desktop")
    for page, title, mime in (("defaults", "Text Documents", "text/plain"),
                              ("compatibility", "Windows MSI", "application/x-msi")):
        original.set_as_default_for_type(mime)
        window.show_section(page)
        item = control(window, title)
        item.get_activatable_widget().emit("clicked")
        dialog = next(w for w in Gtk.Window.list_toplevels() if isinstance(w, Adw.MessageDialog))
        picker = dialog.get_extra_child()
        model = picker.get_model()
        picker.set_selected(next(i for i in range(model.get_n_items()) if model.get_string(i) == "Settings Fixture 2"))
        dialog.response("ok")
        assert Gio.AppInfo.get_default_for_type(mime, False).get_id() == "org.alpha.SettingsFixture2.desktop"


def wallpaper_check():
    from gi.repository import GdkPixbuf
    image = Path.home() / "fixture image.png"
    pixels = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, False, 8, 32, 32)
    pixels.fill(0x33AAEEFF)
    pixels.savev(str(image), "png", [], [])
    settings(BACKGROUND).set_string("picture-options", "none")
    target = set_wallpaper(image)
    image.unlink()
    assert target.is_file()
    for key in ("picture-uri", "picture-uri-dark"):
        result = subprocess.check_output(["gsettings", "get", BACKGROUND, key], text=True)
        assert result.strip() == repr(target.as_uri()), (key, result)
    assert settings(BACKGROUND).get_string("picture-options") == "zoom"
    image.write_text("Corrupt image")
    try:
        set_wallpaper(image)
    except GLib.Error:
        assert settings(BACKGROUND).get_string("picture-uri") == target.as_uri()
    else:
        raise AssertionError("Invalid wallpaper was accepted")


wifi = radio_service(WIFI, False)
bluetooth = radio_service(BLUETOOTH, True)
desktop = desktop_app("gnome-background-panel.desktop")
root = Path(os.environ["ALPHA_SETTINGS_ROOT"])
assert desktop.get_filename() == str(root / "usr/local/share/applications/gnome-background-panel.desktop")
assert desktop.get_executable() == str(root / "usr/local/bin/alpha-background-settings")
assert desktop_app("org.alpha.Settings.desktop")
app = Adw.Application(application_id="org.alpha.Settings.Smoke", flags=Gio.ApplicationFlags.NON_UNIQUE)
assert app.register()
window = Settings(app)
window.present()
for name, _, _ in SECTIONS:
    window.show_section(name)

for page, title, schema, key in (
    ("desktop", "Hot Corner", INTERFACE, "enable-hot-corners"),
    ("desktop", "Animations", INTERFACE, "enable-animations"),
    ("desktop", "ALPHA Island", ALPHA, "island"),
    ("display", "Night Light", "org.gnome.settings-daemon.plugins.color", "night-light-enabled"),
    ("sound", "System Sounds", "org.gnome.desktop.sound", "event-sounds"),
    ("accessibility", "High Contrast", "org.gnome.desktop.a11y.interface", "high-contrast"),
    ("privacy", "Remember Recent Files", "org.gnome.desktop.privacy", "remember-recent-files"),
):
    change_switch(window, page, title, schema, key)

window.show_section("appearance")
style = control(window, "Style")
style.set_selected(next(i for i in range(style.get_model().get_n_items()) if style.get_model().get_string(i) == "Dark"))
iterate_until(lambda: settings(INTERFACE).get_string("color-scheme") == "prefer-dark")

window.show_section("display")
control(window, "Text Size").set_selected(2)
iterate_until(lambda: settings(INTERFACE).get_double("text-scaling-factor") == 1.25)
window.show_section("power")
control(window, "Screen Blank").set_selected(3)
iterate_until(lambda: settings("org.gnome.desktop.session").get_uint("idle-delay") == 900)

for page, title, values, radio in (("wifi", "Wi-Fi", wifi, WIFI),
                                    ("bluetooth", "Bluetooth", bluetooth, BLUETOOTH)):
    window.show_section(page)
    switch = control(window, title)
    iterate_until(switch.get_sensitive)
    assert not switch.get_active()
    switch.set_active(True)
    iterate_until(lambda: values[radio[3]] is (not radio[4]))
    iterate_until(switch.get_sensitive)
    assert switch.get_active()

window.show_section("keyboard")
edit = control(window, "Open ALPHA Files").get_activatable_widget()

def shortcut_dialog():
    edit.emit("clicked")
    return next(w for w in Gtk.Window.list_toplevels() if isinstance(w, Adw.MessageDialog))

dialog = shortcut_dialog()
controllers = dialog.observe_controllers()
keys = next(controller for controller in controllers if isinstance(controller, Gtk.EventControllerKey)
            and controller.get_propagation_phase() == Gtk.PropagationPhase.CAPTURE)
assert keys.emit("key-pressed", Gdk.KEY_k, 0, Gdk.ModifierType.CONTROL_MASK)
dialog.response("save")
iterate_until(lambda: settings(ALPHA).get_strv("open-files") == ["<Control>k"])
shortcut_dialog().response("disable")
iterate_until(lambda: settings(ALPHA).get_strv("open-files") == [])
shortcut_dialog().response("reset")
iterate_until(lambda: settings(ALPHA).get_strv("open-files") == ["<Super>e"])
wm = settings("org.gnome.desktop.wm.keybindings")
assert wm.set_strv("activate-window-menu", ["<Control>k"])
dialog = shortcut_dialog()
keys = next(controller for controller in dialog.observe_controllers()
            if isinstance(controller, Gtk.EventControllerKey)
            and controller.get_propagation_phase() == Gtk.PropagationPhase.CAPTURE)
assert keys.emit("key-pressed", Gdk.KEY_k, 0, Gdk.ModifierType.CONTROL_MASK)
dialog.response("save")
iterate_until(lambda: any(isinstance(item, Adw.MessageDialog)
                          and item.get_heading() == "Shortcut already assigned"
                          for item in Gtk.Window.list_toplevels()))
assert settings(ALPHA).get_strv("open-files") == ["<Super>e"]

default_handlers(window)
wallpaper_check()
window.destroy()
print("Packaged ALPHA Settings opened every page and changed GNOME settings, MIME defaults and both radio fixtures.")
