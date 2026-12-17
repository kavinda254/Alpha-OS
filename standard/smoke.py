"""Run with xvfb-run and system Python after staging a temporary desktop."""
from pathlib import Path
from tempfile import TemporaryDirectory
import subprocess
import sys

from stage import stage

with TemporaryDirectory() as folder:
    root = Path(folder)
    (root/"usr").mkdir()
    stage(root)
    share = root/"usr/share"
    subprocess.run(["desktop-file-validate", *(share/"applications").glob("*.desktop")], check=True)
    sys.path.insert(0, str(share/"alpha-standard"))
    import center
    import alpha_power
    import gi
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk, GLib

    for key in center.ACTIONS:
        win = center.window(key)
        win.show_all()
        GLib.timeout_add(100, win.destroy)
        Gtk.main()
        print("Opened", key)
    GLib.timeout_add(750, Gtk.main_quit)
    alpha_power.main()
    print("Opened Boost")
