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
    ".deb": ("GDebi", "gdebi-gtk"),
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
        args = ["gdebi-gtk", name]
    elif ext == ".appimage":
        args = [name]
    else:
        flag = "--bundle" if ext == ".flatpak" else "--from"
        args = ["flatpak", "install", "--user", "--noninteractive", flag, name]
    return label, tools, args, env


def android_session(run=subprocess.run, spawn=subprocess.Popen, sleep=time.sleep):
    def ready():
        status = run(["waydroid", "status"], capture_output=True, text=True, timeout=5)
        return any(line.split() == ["Session:", "RUNNING"] for line in status.stdout.splitlines())

    if not os.environ.get("WAYLAND_DISPLAY"):
        raise RuntimeError("Sign in to GNOME on Wayland to run Android apps.")
    if not Path("/var/lib/waydroid/waydroid.cfg").is_file():
        run(["pkexec", "/usr/bin/waydroid", "init"], check=True)
        run(["pkexec", "/usr/bin/systemctl", "start", "waydroid-container.service"], check=True)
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
    if not os.geteuid():
        raise PermissionError("Run Fusion as your desktop user.")
    label, tools, args, env = plan(file)

    def snapshot():
        details = Path(args[-1]).stat(follow_symlinks=False)
        return (details.st_dev, details.st_ino, details.st_size,
                details.st_mtime_ns, details.st_ctime_ns)

    reviewed = snapshot()
    missing = [tool for tool in tools if not which(tool)]
    if confirm is None:
        if missing:
            raise RuntimeError("Missing runtime: " + missing[0])
        raise ValueError("Review and confirmation are required.")

    warning = {
        "AppImage": "Grants owner execute permission if needed. The application can access files available to your account.",
        "Flatpak bundle": "Installs for this user. Missing runtimes may require a trusted remote.",
        "Waydroid": "Initializes Android if needed and starts Waydroid. ARM-only apps may fail.",
        "GDebi": "Package scripts can run as administrator.",
        "Flatpak reference": "May add a software source and download dependencies.",
    }.get(label, "Wine uses a separate prefix. The application can access files available to your account.")
    if missing:
        warning += "\nMissing runtime: " + missing[0]
    if not confirm(label, args[-1], warning):
        return False
    if missing:
        raise RuntimeError("Missing runtime: " + missing[0])
    if snapshot() != reviewed or Path(file).resolve(strict=True) != Path(args[-1]):
        raise ValueError("The installer changed during review. Open it again to review the current file.")
    if label == "AppImage" and not os.access(args[0], os.X_OK):
        path = Path(args[0])
        path.chmod((path.stat().st_mode & 0o777) | 0o100)
    if label == "Waydroid":
        android_session()
    if env:
        Path(env["WINEPREFIX"]).mkdir(mode=0o700, parents=True, exist_ok=True)
    if label.startswith("Flatpak"):
        result = run(args, env=os.environ.copy(), cwd=Path.home(), text=True, capture_output=True)
        if result.returncode:
            raise RuntimeError(result.stderr[-800:] or "Flatpak installation failed.")
    else:
        run(args, env={**os.environ, **env}, check=True, cwd=Path.home())
    return True


def main():
    import gi
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk, GLib

    def dialog(title, body, ask=False):
        box = Gtk.MessageDialog(title=title, text=title, message_type=Gtk.MessageType.WARNING,
                                buttons=Gtk.ButtonsType.CANCEL if ask else Gtk.ButtonsType.CLOSE)
        box.format_secondary_text(body)
        if ask:
            if ask != "missing":
                box.add_button(ask, Gtk.ResponseType.OK)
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
        completed = launch(file, lambda label, path, note: dialog(
            "ALPHA Fusion · " + Path(path).name,
            f"{Path(path).suffix.upper()}   ·   {GLib.format_size(Path(path).stat().st_size)}   ·   {label}\n"
            + "Local source   " + repr(path) + "\nSignature   Unverified\n\n" + note +
            "\nContinue only if you trust the source.",
            "missing" if "Missing runtime:" in note else
            ("Run Application" if label in ("Wine", "AppImage") else "Install")))
        if completed and Path(file).suffix.lower().startswith(".flatpak"):
            dialog("Flatpak installation completed", "Open the application from the GNOME app grid.")
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as exc:
        dialog("ALPHA Fusion", str(exc))


if __name__ == "__main__":
    main()
