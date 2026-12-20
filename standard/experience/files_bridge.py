"""Desktop file manager navigation and GSConnect handoff."""
import os
from pathlib import Path
import stat

from gi.repository import Gio, GLib

FILES_ID = "org.alpha.Files.Native.desktop"
DIRECTORY = "inode/directory"
CONNECT_ID = "org.gnome.Shell.Extensions.GSConnect"
CONNECT_PATH = "/" + CONNECT_ID.replace(".", "/")
DEVICE_INTERFACE = CONNECT_ID + ".Device"


def desktop_app(app_id):
    try:
        return Gio.DesktopAppInfo.new(app_id)
    except TypeError:
        return None


def open_folder(folder, selected=None):
    """Prefer native Files from ALPHA tools and use the existing manager as fallback."""
    location = Gio.File.new_for_path(os.fspath(folder))
    native = desktop_app(FILES_ID)
    source = Gio.SettingsSchemaSource.get_default()
    schema = source.lookup("org.alpha.desktop", True) if source else None
    fallback = (Gio.Settings.new_full(schema, None, None).get_string("files-fallback")
                if schema and schema.has_key("files-fallback") else "")
    handlers = [native, Gio.AppInfo.get_default_for_type(DIRECTORY, False),
                desktop_app(fallback) if fallback else None,
                desktop_app("nemo.desktop"), desktop_app("org.gnome.Nautilus.desktop")]
    tried = set()
    for app in handlers:
        if app is None or app.get_id() in tried:
            continue
        tried.add(app.get_id())
        try:
            if selected is not None and app.get_id() == FILES_ID:
                Gio.Subprocess.new([app.get_executable(), "--select", "--",
                                    os.fspath(selected)], Gio.SubprocessFlags.NONE)
                return
            if app.launch([location], None):
                return
        except GLib.Error:
            continue
    raise RuntimeError("A file manager could not be started.")


def open_result(path):
    uri = path.as_uri()
    if path.suffix.lower() in {".exe", ".msi", ".apk", ".deb", ".appimage", ".flatpak", ".flatpakref"}:
        app = desktop_app("alpha-standard-fusion.desktop")
        if app is None:
            raise ValueError("ALPHA Fusion is unavailable.")
        app.launch([Gio.File.new_for_uri(uri)], None)
    else:
        Gio.AppInfo.launch_default_for_uri(uri, None)


def regular_stamp(path):
    data = path.lstat()
    if not stat.S_ISREG(data.st_mode):
        raise ValueError("Send a local regular file.")
    return data.st_dev, data.st_ino, data.st_size, data.st_mtime_ns, data.st_ctime_ns


def phone_devices():
    session = Gio.bus_get_sync(Gio.BusType.SESSION)
    owner, = session.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus",
                               "org.freedesktop.DBus", "GetNameOwner",
                               GLib.Variant("(s)", (CONNECT_ID,)), None,
                               Gio.DBusCallFlags.NO_AUTO_START, 1500, None).unpack()
    objects, = session.call_sync(owner, CONNECT_PATH, "org.freedesktop.DBus.ObjectManager",
                                 "GetManagedObjects", None, None,
                                 Gio.DBusCallFlags.NO_AUTO_START, 1500, None).unpack()
    devices = []
    for path, interfaces in objects.items():
        if len(devices) == 16:
            break
        props = interfaces.get(DEVICE_INTERFACE, {})
        if props.get("Paired") and props.get("Connected") and share_enabled(session, owner, path):
            devices.append((str(props.get("Name") or "Phone"), path))
    return session, owner, sorted(devices)


def share_enabled(session, owner, path):
    try:
        state, = session.call_sync(owner, path, "org.gtk.Actions", "Describe",
                                   GLib.Variant("(s)", ("shareFile",)), None,
                                   Gio.DBusCallFlags.NO_AUTO_START, 1500, None).unpack()
        return state[0] and state[1] == "(sb)"
    except GLib.Error:
        return False


def send_phone(session, owner, path, file, stamp):
    if regular_stamp(file) != stamp:
        raise ValueError("The file changed. Select it again in Files.")
    if not share_enabled(session, owner, path):
        raise ValueError("The phone is no longer available for sharing.")
    arguments = GLib.Variant("(sava{sv})", (
        "shareFile", [GLib.Variant("(sb)", (Path(file).as_uri(), False))], {},
    ))
    session.call_sync(owner, path, "org.gtk.Actions", "Activate", arguments, None,
                      Gio.DBusCallFlags.NO_AUTO_START, 5000, None)
