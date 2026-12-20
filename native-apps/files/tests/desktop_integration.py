"""Resolve actual file MIME types and launch the packaged desktop handlers."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import zipfile

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gio, Gtk

HOME = Path.home()
ROOT = Path(os.environ["ALPHA_INTEGRATION_ROOT"])
sys.path.insert(0, str(ROOT/"usr/share/alpha-standard"))
from experience import Desktop

FUSION = "alpha-standard-fusion.desktop"
FILES = "org.alpha.Files.Native.desktop"


def command(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=5, **kwargs)


def wait(predicate, description):
    for _ in range(160):
        while Gtk.events_pending():
            Gtk.main_iteration_do(False)
        if value := predicate():
            return value
        time.sleep(.05)
    raise AssertionError(description)


def window(pattern):
    output = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", pattern],
                            capture_output=True, text=True)
    return next(iter(output.stdout.splitlines()), None)


def file_types():
    pe = bytearray(256)
    pe[:2] = b"MZ"
    pe[60] = 64
    pe[64:70] = b"PE\x00\x00\x64\x86"
    (HOME/"Review EXE.exe").write_bytes(pe)
    (HOME/"Review MSI.msi").write_bytes(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + bytes(504))
    with zipfile.ZipFile(HOME/"Review APK.apk", "w") as apk:
        apk.writestr("AndroidManifest.xml", "<manifest/>")
    shutil.copyfile(os.environ["ALPHA_FUSION_DEB"], HOME/"Review DEB.deb")
    appimage = bytearray(Path("/usr/bin/true").read_bytes())
    appimage[8:11] = b"AI\x02"
    (HOME/"Review AppImage.AppImage").write_bytes(appimage)
    (HOME/"Review Flatpak.flatpak").write_bytes(b"\0" * 128)
    (HOME/"Review Flatpakref.flatpakref").write_text(
        "[Flatpak Ref]\nName=org.alpha.Fixture\nBranch=stable\n"
        "Url=https://example.invalid/repo/\nIsRuntime=false\n")
    for path in sorted(HOME.glob("Review *")):
        yield path


def associations():
    for path in file_types():
        document = Gio.File.new_for_path(str(path))
        mime = document.query_info("standard::content-type", Gio.FileQueryInfoFlags.NONE, None).get_content_type()
        handler = Gio.AppInfo.get_default_for_type(mime, False)
        assert handler and handler.get_id() == FUSION, (path.suffix, mime)
        command("gio", "open", str(path), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        review = wait(lambda: window("^ALPHA Fusion · " + path.stem), "Fusion review for " + path.name)
        command("xdotool", "windowfocus", "--sync", review, "key", "Escape")
        wait(lambda: not window("^ALPHA Fusion · " + path.stem), "Fusion cancellation")
        assert path.exists() and not os.access(path, os.X_OK)
        print(path.suffix, mime, "opened Fusion review and cancelled", flush=True)


def find_button(widget, title):
    if isinstance(widget, Gtk.Button) and widget.get_label() == title:
        return widget
    if isinstance(widget, Gtk.Container):
        for child in widget.get_children():
            if button := find_button(child, title):
                return button
    return None


def browse():
    # Use the packaged file unchanged and register a disposable fallback for this profile.
    fallback = Path(os.environ["XDG_DATA_HOME"])/"applications/org.gnome.Nautilus.desktop"
    fallback.parent.mkdir(parents=True)
    fallback.write_text("[Desktop Entry]\nType=Application\nName=Fixture fallback\n"
                        "Exec=/usr/bin/true %U\nMimeType=inode/directory;\n")
    old = Gio.DesktopAppInfo.new(fallback.name)
    old.set_as_default_for_type("inode/directory")
    native = Gio.DesktopAppInfo.new(FILES)
    assert native and native.get_icon().to_string() == "org.alpha.Files.Native"
    native.launch([Gio.File.new_for_path(str(HOME))], None)
    shell = wait(lambda: window("^ALPHA Files$"), "Files launcher window")
    folder = HOME/"GNOME Association Folder"
    folder.mkdir()
    # The critical file-operation gates are run before this opt-in in the disposable profile.
    native.set_as_default_for_type("inode/directory")
    command("gio", "open", str(folder), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)

    def navigated():
        command("xdotool", "windowfocus", "--sync", shell, "key", "ctrl+l", "ctrl+a", "ctrl+c")
        return clipboard.wait_for_text() == str(folder)

    wait(navigated, "GIO opened the selected directory through the packaged Files")
    command("xdotool", "key", "Escape")
    old.set_as_default_for_type("inode/directory")
    assert Gio.AppInfo.get_default_for_type("inode/directory", False).get_id() == old.get_id()
    print("Folder launcher and GNOME directory association opened the correct folder", flush=True)

    selected = HOME/"ALPHA Search Fixture"/"phase13-selection.txt"
    selected.parent.mkdir()
    selected.write_text("Selected from ALPHA Search\n")
    search = Desktop("Search")
    search.show_all()
    search.query.set_text(selected.name)
    reveal = wait(lambda: find_button(search, "Show in Files"), "ALPHA Search returned the fixture")
    reveal.clicked()
    assert not search.status.get_text(), search.status.get_text()
    search.destroy()

    def file_selected():
        command("xdotool", "windowfocus", "--sync", shell, "key", "ctrl+c")
        return clipboard.wait_for_uris() == [selected.as_uri()]

    wait(file_selected, "ALPHA Search selected the result in Files")
    print("ALPHA Search selected a real file in the packaged Files window", flush=True)


def desktop_controls():
    themes = Desktop("Themes")
    accent = next(widget for widget in themes.body.get_children() if isinstance(widget, Gtk.ComboBoxText))
    accent.set_active_id("royal")
    assert themes.options.get_string("files-accent") == "royal"
    themes.destroy()

    shield = Desktop("Shield")
    assert find_button(shield, "Unlock…").get_sensitive()
    assert not find_button(shield, "Open in Files").get_sensitive()
    shield.destroy()
    print("ALPHA Themes changed the Files accent and Shield showed its locked state", flush=True)


if __name__ == "__main__":
    wm = subprocess.Popen(["openbox"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        associations()
        browse()
        desktop_controls()
    finally:
        wm.terminate()
        wm.wait()
