"""Exercise the extracted Debian package with real shell processes and clipboard."""
import os
from pathlib import Path
import shlex
import subprocess
import time

import gi

from terminal import Adw, Gio, GLib, Gtk, TerminalWindow, Vte, command_line, local_directory
import terminal_preferences as preferences

gi.require_version("GdkX11", "4.0")
from gi.repository import GdkX11


def eventually(test, name):
    context = GLib.MainContext.default()
    deadline = time.monotonic() + 7
    while time.monotonic() < deadline:
        while context.pending():
            context.iteration(False)
        if test():
            return
        time.sleep(0.015)
    raise AssertionError(name)


def feed(pane, text):
    pane.terminal.feed_child(text.encode())


def output(pane):
    stream = Gio.MemoryOutputStream.new_resizable()
    pane.terminal.write_contents_sync(stream, Vte.WriteFlags.DEFAULT, None)
    stream.close(None)
    return stream.steal_as_bytes().get_data().decode(errors="replace")


def response(value):
    dialog = next(widget for widget in Gtk.Window.list_toplevels() if isinstance(widget, Adw.MessageDialog))
    dialog.response(value)
    # Emitting a response programmatically does not dismiss the modal window.
    dialog.destroy()


fixture = Path(os.environ["ALPHA_TERMINAL_TEST_ROOT"])
directory = fixture / "folder with spaces"
directory.mkdir()
subdirectory = directory / "other folder"
subdirectory.mkdir()
app = Adw.Application(application_id="org.alpha.Terminal", flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
app.connect("command-line", command_line)
assert app.register()
window = TerminalWindow(app)
pane = window.new_tab(str(directory))
window.present()
eventually(lambda: pane.pid, "first shell started")
feed(pane, f"cd {shlex.quote(str(subdirectory))}; printf '%s\\n' alpha-needle alpha-needle\n")
eventually(lambda: pane.cwd() == str(subdirectory) and output(pane).splitlines().count("alpha-needle") >= 2,
           "shell moved and printed output")
assert local_directory("file://not-this-host/tmp") is None
assert local_directory(subdirectory.as_uri()) == str(subdirectory)
window.toggle_search(True)
window.find_entry.set_text("ALPHA-NEEDLE")
assert window.search()
assert window.search()
assert window.search(False)
window.toggle_search(False)

pane.terminal.select_all()
window.copy()
clipboard = window.get_clipboard()
text = []
clipboard.read_text_async(None, lambda source, result: text.append(source.read_text_finish(result)))
eventually(lambda: text and "alpha-needle" in text[0], "VTE copied selection")
paste_result = fixture / "pasted"
feed(pane, "printf '%s' '")
clipboard.set("alpha-pasted-literal")
window.paste()
eventually(lambda: "alpha-pasted-literal" in output(pane), "clipboard reached active shell")
feed(pane, f"' > {shlex.quote(str(paste_result))}\n")
eventually(lambda: paste_result.exists() and paste_result.read_text() == "alpha-pasted-literal",
           "pasted text was accepted by the shell")

right = window.split_pane(Gtk.Orientation.HORIZONTAL)
below = window.split_pane(Gtk.Orientation.VERTICAL)
eventually(lambda: right.pid and below.pid, "both split shell processes ready")
assert right.cwd() == below.cwd() == pane.cwd() == str(subdirectory)
assert len({pane.pid, right.pid, below.pid}) == 3
assert len(window.current_tab().panes) == 3
closed_pid = below.pid
window.close_pane()
response("ok")
assert below.disposed and len(window.current_tab().panes) == 2
eventually(lambda: not Path(f"/proc/{closed_pid}").exists(), "closed pane's shell was reaped")

target = fixture / "opened"
desktop = Path(os.environ["XDG_DATA_HOME"]) / "applications/org.alpha.Files.Native.desktop"
launcher = fixture / "files-capture"
launcher.write_text("#!/bin/sh\nprintf '%s' \"$1\" > \"$ALPHA_TERMINAL_TEST_ROOT/opened\"\n")
launcher.chmod(0o755)
desktop.write_text(f"[Desktop Entry]\nType=Application\nName=ALPHA Files integration test\n"
                   f"Exec={launcher} %U\n")
window.open_files()
eventually(target.exists, "ALPHA Files desktop action invoked")
assert target.read_text() in (str(subdirectory), subdirectory.as_uri())

# Launch the actual package entry point from a second process, through GApplication.
marker = fixture / "cli-result"
proc = subprocess.Popen(["alpha-terminal", "--working-directory", str(directory), "--",
                         "/bin/sh", "-c", 'printf "%s" "$PWD" > "$1"', "sh", str(marker)],
                        cwd=fixture)
eventually(lambda: proc.poll() is not None and marker.exists(), "packaged command-line activation")
assert proc.returncode == 0 and marker.read_text() == str(directory)
assert window.tabs.get_n_pages() == 2
command_pane = window.active_pane()
eventually(lambda: not command_pane.live, "completed command remains available")
window.close_pane()
assert window.tabs.get_n_pages() == 1

# GTK dispatches the configured accelerator through the window's VTE-focused controller.
rebound = preferences.accelerator("<Control><Shift>y")
shortcuts = window.prefs["shortcuts"] | {"new-tab": rebound}
assert window.change_preferences(theme="ALPHA Light", font="Monospace 13", transparency=True, shortcuts=shortcuts)
assert preferences.read()["shortcuts"]["new-tab"] == rebound
assert window.get_opacity() < 1 and pane.terminal.get_font().get_size() == 13 * 1024
window_id = str(GdkX11.X11Surface.get_xid(window.get_surface()))
subprocess.run(["xdotool", "windowactivate", window_id], check=True)
window.active_pane().terminal.grab_focus()
eventually(lambda: window.is_active() and window.active_pane().terminal.has_focus(), "terminal has keyboard focus")
subprocess.run(["xdotool", "key", "--clearmodifiers", "ctrl+shift+y"], check=True)
eventually(lambda: window.tabs.get_n_pages() == 2, "rebound keyboard shortcut opened a tab")
assert window.active_pane().cwd() == str(subdirectory)
window.tabs.close_page(window.tabs.get_selected_page())
response("cancel")
assert window.tabs.get_n_pages() == 2
window.tabs.close_page(window.tabs.get_selected_page())
response("close")
assert window.tabs.get_n_pages() == 1
window.close()
response("ok")
print("Packaged ALPHA Terminal passed tabs, split PTYs, search, clipboard, live cwd, Files launch, preferences and shortcuts.")
