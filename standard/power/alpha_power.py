#!/usr/bin/python3
"""ALPHA OS Standard 2.0 power settings. Run as the desktop user."""
import subprocess
import os

MODES = {"power-saver": "Power Saver", "balanced": "Balanced",
         "performance": "Performance"}


def run(*args):
    result = subprocess.run(["powerprofilesctl", *args], capture_output=True,
                            text=True, timeout=5, env={**os.environ, "LC_ALL": "C"})
    if result.returncode:
        raise RuntimeError(result.stderr.strip() or "Power service unavailable")
    return result.stdout.strip()


def available(output):
    return {line.lstrip(" *").strip()[:-1] for line in output.splitlines()
            if line.lstrip(" *").strip() in {key + ":" for key in MODES}}


def select(mode, command=run):
    if mode not in MODES or mode not in available(command("list")):
        raise ValueError("This power mode is unavailable.")
    command("set", mode)
    if command("get") != mode:
        raise RuntimeError("The system did not keep the selected mode.")


def main():
    import gi
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk, Gdk, GLib
    from concurrent.futures import ThreadPoolExecutor

    pool = ThreadPoolExecutor(max_workers=1)
    window = Gtk.Window(title="ALPHA OS · Power")
    window.set_border_width(24)
    window.set_default_size(380, 300)
    window.connect("destroy", Gtk.main_quit)
    css = Gtk.CssProvider()
    css.load_from_data(b"""
        window { background: #10152f; color: #f8f9ff; }
        button { background: #20294e; color: #f8f9ff; padding: 10px; }
        button:hover { background: #2365bd; }
        button:disabled { color: #99ceff; }
        #heading { color: #68eff4; font-size: 22px; }
    """)
    Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), css, 600)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
    window.add(box)
    heading = Gtk.Label(label="Power mode", name="heading")
    box.add(heading)
    status = Gtk.Label(wrap=True, max_width_chars=42, selectable=True)
    box.add(status)
    buttons = {key: Gtk.Button(label=name) for key, name in MODES.items()}
    refresh = Gtk.Button(label="Refresh")

    def finish(future):
        refresh.set_sensitive(True)
        try:
            supported, current = future.result()
        except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as exc:
            status.set_text(str(exc))
            return False
        status.set_text("Active · " + MODES.get(current, current))
        for key, button in buttons.items():
            button.set_sensitive(key in supported and key != current)
            button.set_label(MODES[key] + ("" if key in supported else " · unavailable"))
        return False

    def update(widget=None, mode=None):
        for button in [refresh, *buttons.values()]:
            button.set_sensitive(False)
        status.set_text("Checking power settings…")

        def work():
            if mode:
                select(mode)
            return available(run("list")), run("get")

        pool.submit(work).add_done_callback(lambda f: GLib.idle_add(finish, f))

    for key, button in buttons.items():
        box.add(button)
        button.connect("clicked", update, key)
    refresh.connect("clicked", update)
    box.add(refresh)
    window.show_all()
    update()
    Gtk.main()


if __name__ == "__main__":
    main()
