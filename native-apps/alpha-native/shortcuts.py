"""GNOME shortcut conflict checks and opt-in custom bindings."""
from design import Gio, Gtk
from settings_backend import desktop_app

MEDIA = "org.gnome.settings-daemon.plugins.media-keys"
CUSTOM = MEDIA + ".custom-keybinding"
CUSTOM_BASE = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/"
SCHEMAS = (
    MEDIA,
    "org.gnome.shell.keybindings",
    "org.gnome.desktop.wm.keybindings",
    "org.gnome.mutter.keybindings",
    "org.gnome.mutter.wayland.keybindings",
    "org.alpha.desktop",
)
BINDINGS = {
    "Monitor": ("<Control><Shift>Escape", ("org.alpha.Monitor.Native", "org.alpha.Monitor")),
    "Files": ("<Super>e", ("org.alpha.Files.Native", "org.alpha.Files")),
    "Settings": ("<Super>i", ("org.alpha.Settings",)),
    "Terminal": ("<Control><Alt>t", ("org.alpha.Terminal",)),
}


def equivalent(left, right):
    parsed = Gtk.accelerator_parse(left)
    return parsed[0] and parsed == Gtk.accelerator_parse(right)


def custom(path):
    return Gio.Settings.new_with_path(CUSTOM, path)


def conflicts(binding, *, ignore=None):
    source = Gio.SettingsSchemaSource.get_default()
    if not source:
        return
    for name in SCHEMAS:
        schema = source.lookup(name, True)
        if not schema:
            continue
        settings = Gio.Settings.new_full(schema, None, None)
        for key in schema.list_keys():
            if (name, key) == ignore:
                continue
            value = settings.get_value(key)
            kind = value.get_type_string()
            bindings = value.unpack() if kind == "as" else [value.unpack()] if kind == "s" else ()
            if any(equivalent(candidate, binding) for candidate in bindings):
                yield f"{name}.{key}"
    if source.lookup(MEDIA, True) and source.lookup(CUSTOM, True):
        for path in Gio.Settings.new(MEDIA).get_strv("custom-keybindings"):
            item = custom(path)
            if equivalent(item.get_string("binding"), binding):
                yield item.get_string("name") or path


def register(name):
    binding, candidates = BINDINGS[name]
    source = Gio.SettingsSchemaSource.get_default()
    if not source or not all(source.lookup(schema, True) for schema in (MEDIA, CUSTOM)):
        raise ValueError("GNOME custom shortcuts are unavailable.")
    occupied = list(conflicts(binding))
    if occupied:
        raise ValueError("Already assigned to " + ", ".join(occupied))

    app_id = next((candidate for candidate in candidates if desktop_app(candidate + ".desktop")), None)
    if app_id is None:
        raise ValueError(f"ALPHA {name} is unavailable.")
    name_key = "custom-keybindings"
    media = Gio.Settings.new(MEDIA)
    paths = media.get_strv(name_key)
    path = f"{CUSTOM_BASE}alpha-{name.lower()}/"
    item = custom(path)
    updates = {"command": f"gtk-launch {app_id}", "binding": binding, "name": f"ALPHA {name}"}
    if path in paths or any(item.get_string(key) for key in updates):
        raise ValueError("An existing shortcut already uses this settings path.")
    if not media.is_writable(name_key) or not all(item.is_writable(key) for key in updates):
        raise PermissionError("Desktop shortcuts are locked.")

    item.delay()
    if not all(item.set_string(key, value) for key, value in updates.items()):
        item.revert()
        raise PermissionError("Desktop shortcuts are locked.")
    paths = media.get_strv(name_key)
    if path in paths:
        item.revert()
        raise ValueError("Desktop shortcuts changed during setup.")
    item.apply()
    if not media.set_strv(name_key, [*paths, path]):
        for key in updates:
            item.reset(key)
        item.apply()
        raise PermissionError("Desktop shortcuts are locked.")
    Gio.Settings.sync()
