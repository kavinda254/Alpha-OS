#!/usr/bin/python3
"""ALPHA Fusion • local files only, no resident service."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

ROUTES = {
    ".exe": ("Wine", "wine"),
    ".msi": ("Wine MSI", "wine"),
    ".apk": ("Waydroid", "waydroid"),
    ".deb": ("APT", "pkexec", "/usr/bin/apt"),
    ".appimage": ("AppImage",),
    ".flatpak": ("Flatpak bundle", "flatpak"),
    ".flatpakref": ("Flatpak reference", "flatpak"),
}


def plan(file):
    path = Path(file).resolve(strict=True)
    ext = path.suffix.lower()
    if not path.is_file() or ext not in ROUTES:
        raise ValueError("Select a supported local application file.")
    label, *tools = ROUTES[ext]
    name = str(path)
    env = {}
    if ext in (".exe", ".msi"):
        key = hashlib.sha256(os.fsencode(path)).hexdigest()[:24]
        env["WINEPREFIX"] = str(Path.home()/".local/share/alpha/fusion"/key)
        args = ["wine", *(["msiexec", "/i"] if ext == ".msi" else []), name]
    elif ext == ".apk":
        args = ["waydroid", "app", "install", name]
    elif ext == ".deb":
        args = ["pkexec", "/usr/bin/apt", "install", "--", name]
    elif ext == ".appimage":
        args = [name]
    else:
        flag = "--bundle" if ext == ".flatpak" else "--from"
        args = ["flatpak", "install", "--user", flag, name]
    return label, tools, args, env


def android_session(run=subprocess.run, spawn=subprocess.Popen, sleep=time.sleep):
    def ready():
        status = run(["waydroid", "status"], capture_output=True, text=True, timeout=5)
        return any(line.split() == ["Session:", "RUNNING"] for line in status.stdout.splitlines())

    if ready():
        return
    proc = spawn(["waydroid", "session", "start"], start_new_session=True,
                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(30):
        sleep(1)
        if ready():
            return
        if proc.poll() not in (None, 0):
            break
    raise RuntimeError("Android session unavailable. Check Waydroid initialization and Wayland.")


def launch(file, confirm, run=subprocess.run, which=shutil.which):
    label, tools, args, env = plan(file)
    for tool in tools:
        if not which(tool):
            raise RuntimeError("Missing runtime: " + tool)
    if label == "AppImage" and not os.access(args[0], os.X_OK):
        raise RuntimeError("Review this file and grant execute permission first.")
    warning = {
        "Waydroid": "Starts an initialized Waydroid session if needed. ARM-only apps may fail.",
        "APT": "Package scripts can run as administrator.",
        "Flatpak reference": "May add a software source and download dependencies.",
    }.get(label, "Compatibility varies. This is not a security sandbox.")
    if not confirm(label, args[-1], warning):
        return False
    if label == "Waydroid":
        android_session()
    if env:
        Path(env["WINEPREFIX"]).mkdir(mode=0o700, parents=True, exist_ok=True)
    run(args, env={**os.environ, **env}, check=True, cwd=Path.home())
    return True


def main():
    import gi
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    def dialog(title, body, ask=False):
        box = Gtk.MessageDialog(text=title, message_type=Gtk.MessageType.WARNING,
                                buttons=Gtk.ButtonsType.CANCEL if ask else Gtk.ButtonsType.CLOSE)
        box.format_secondary_text(body)
        if ask:
            box.add_button("Continue", Gtk.ResponseType.OK)
            box.set_default_response(Gtk.ResponseType.CANCEL)
        result = box.run()
        box.destroy()
        while Gtk.events_pending():
            Gtk.main_iteration()
        return result == Gtk.ResponseType.OK

    if os.geteuid() == 0:
        sys.exit("Run Fusion as your desktop user.")
    if len(sys.argv) == 2:
        file = sys.argv[1]
    else:
        picker = Gtk.FileChooserNative.new("ALPHA Fusion", None, Gtk.FileChooserAction.OPEN,
                                           "Review", "Cancel")
        if picker.run() != Gtk.ResponseType.ACCEPT:
            return
        file = picker.get_filename()
        picker.destroy()
    try:
        launch(file, lambda label, path, note: dialog(
            "Install or run with " + label + "?", repr(path) + "\n\n" + note +
            "\nContinue only if you trust the source.", True))
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as exc:
        dialog("ALPHA Fusion", str(exc))


if __name__ == "__main__":
    main()
