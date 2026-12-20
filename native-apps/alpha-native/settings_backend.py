"""Settings backends shared by the ALPHA Settings pages."""
from pathlib import Path
import shutil
import tempfile

from gi.repository import GdkPixbuf, Gio, GLib

BACKGROUND = "org.gnome.desktop.background"
INTERFACE = "org.gnome.desktop.interface"
ALPHA = "org.alpha.desktop"

WIFI = (Gio.BusType.SYSTEM, "org.freedesktop.NetworkManager", "/org/freedesktop/NetworkManager",
        "WirelessEnabled", False, "RadioFlags", "WirelessHardwareEnabled")
BLUETOOTH = (Gio.BusType.SESSION, "org.gnome.SettingsDaemon.Rfkill", "/org/gnome/SettingsDaemon/Rfkill",
             "BluetoothAirplaneMode", True, "BluetoothHasAirplaneMode", "BluetoothHardwareAirplaneMode")


def settings(schema_id):
    source = Gio.SettingsSchemaSource.get_default()
    schema = source.lookup(schema_id, True) if source else None
    return Gio.Settings.new_full(schema, None, None) if schema else None


def desktop_app(app_id):
    try:
        return Gio.DesktopAppInfo.new(app_id)
    except TypeError:
        return None


def set_wallpaper(filename):
    """Keep a private local copy so removable media and moved files stay usable."""
    source = Path(filename)
    image = Gio.File.new_for_path(str(source))
    info = image.query_info("standard::type,standard::size", Gio.FileQueryInfoFlags.NONE, None)
    if info.get_file_type() != Gio.FileType.REGULAR or info.get_size() > 64 * 1024 * 1024:
        raise ValueError("Choose a local image up to 64 MB.")
    background = settings(BACKGROUND)
    keys = ["picture-uri", "picture-uri-dark"]
    if not background or not all(background.is_writable(key) for key in keys):
        raise PermissionError("Wallpaper settings are locked.")

    directory = Path(GLib.get_user_data_dir()) / "alpha" / "wallpapers"
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    # Store the original format, including formats GNOME recognizes by extension.
    with tempfile.NamedTemporaryFile(prefix="wallpaper-", suffix=source.suffix, dir=directory,
                                     delete=False) as output:
        target = Path(output.name)
    try:
        with source.open("rb") as original, target.open("wb") as copy:
            shutil.copyfileobj(original, copy, length=256 * 1024)
        # Probe a small thumbnail and keep the image in its original resolution on disk.
        GdkPixbuf.Pixbuf.new_from_file_at_scale(str(target), 128, 128, True)
        background.delay()
        changes = [(key, target.as_uri()) for key in keys]
        if background.get_string("picture-options") == "none":
            changes.append(("picture-options", "zoom"))
        if not all(background.set_string(key, value) for key, value in changes):
            background.revert()
            raise PermissionError("Wallpaper settings are locked.")
        background.apply()
        Gio.Settings.sync()
    except Exception:
        target.unlink(missing_ok=True)
        raise
    return target


def radio_value(proxy, radio):
    _, _, _, key, inverted, available, hardware = radio

    def property_value(name):
        item = proxy.get_cached_property(name)
        return item.unpack() if item is not None else None

    value = property_value(key)
    present = property_value(available)
    if available == "RadioFlags" and present is not None:
        present = bool(present & 1)  # NM_RADIO_FLAG_WLAN_AVAILABLE
    if value is None or present is False:
        return None, "Radio unavailable"
    blocked = property_value(hardware) == inverted
    return value != inverted, "Disabled by a hardware switch" if blocked else ""


def set_radio(proxy, radio, enabled, callback):
    _, interface, _, key, inverted, _, _ = radio
    proxy.call("org.freedesktop.DBus.Properties.Set",
               GLib.Variant("(ssv)", (interface, key, GLib.Variant("b", enabled != inverted))),
               Gio.DBusCallFlags.NONE, 5000, None, callback)
