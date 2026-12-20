"""ALPHA Terminal with one local VTE child per pane."""
import argparse
import os
from pathlib import Path
import re
import socket
import sys
from urllib.parse import urlsplit

import gi

from design import Adw, Gdk, Gio, GLib, Gtk, Pango, Window, box, btn, choose, label

gi.require_version("Vte", "3.91")
from gi.repository import Vte

import terminal_preferences as preferences

PCRE2_CASELESS = 0x00000008
PCRE2_MULTILINE = 0x00000400
LOCAL_HOSTS = {"", "localhost", socket.gethostname().casefold()}
FILES_ID = "org.alpha.Files.Native.desktop"


def color(text):
    rgba = Gdk.RGBA()
    rgba.parse(text)
    return rgba


def shell():
    preferred = os.environ.get("SHELL", "")
    return preferred if os.path.isabs(preferred) and os.path.isfile(preferred) and os.access(preferred, os.X_OK) else "/bin/sh"


def local_directory(uri):
    if not uri:
        return None
    try:
        parsed = urlsplit(uri)
        if parsed.scheme == "file" and parsed.netloc.casefold() in LOCAL_HOSTS:
            path = Gio.File.new_for_uri(uri).get_path()
            if path and os.path.isdir(path):
                return path
    except ValueError:
        pass
    return None


class Pane(Gtk.Box):
    def __init__(self, window, tab, directory):
        super().__init__(orientation=Gtk.Orientation.HORIZONTAL, hexpand=True, vexpand=True)
        self.window = window
        self.tab = tab
        self.initial_directory = directory
        self.pid = None
        self.live = True
        self.disposed = False
        self.search_text = ""
        self.cancellable = Gio.Cancellable()
        self.terminal = Vte.Terminal(hexpand=True, vexpand=True)
        self.terminal.set_scrollback_lines(5000)
        self.terminal.set_mouse_autohide(True)
        self.terminal.set_scroll_on_keystroke(True)
        self.terminal.search_set_wrap_around(True)
        self.terminal.set_size(16, 4)
        self.append(self.terminal)
        self.append(Gtk.Scrollbar(orientation=Gtk.Orientation.VERTICAL,
                                  adjustment=self.terminal.get_vadjustment()))
        self.terminal.connect("notify::has-focus", self.focus_changed)
        self.terminal.connect("notify::current-directory-uri", lambda *_: window.update_title(self))
        self.terminal.connect("child-exited", self.child_exited)
        self.apply_style()

    def spawn(self, args):
        self.terminal.spawn_async(Vte.PtyFlags.DEFAULT, self.initial_directory, args,
                                  None, GLib.SpawnFlags.SEARCH_PATH, None, None, 15000,
                                  self.cancellable, self.spawned, None)

    def spawned(self, _terminal, pid, error, _data):
        if self.disposed:
            return
        if error is not None:
            self.live = False
            self.terminal.set_input_enabled(False)
            message = f"Could not start the terminal: {error.message}\r\n"
            self.terminal.feed(message.encode())
        elif self.live:
            self.pid = pid

    def child_exited(self, _terminal, status):
        self.live = False
        self.pid = None
        if self.disposed:
            return
        self.terminal.set_input_enabled(False)
        # Keep completed command output available, including an exit status.
        try:
            code = os.waitstatus_to_exitcode(status)
            message = f"Process exited with status {code}"
        except ValueError:
            message = "Process exited"
        self.terminal.feed(f"\r\n[{message}]\r\n".encode())

    def focus_changed(self, terminal, _property):
        if terminal.has_focus() and not self.disposed:
            self.tab.active = self
            self.window.update_title(self)

    def cwd(self):
        if self.pid:
            try:
                path = os.readlink(f"/proc/{self.pid}/cwd")
                if os.path.isdir(path):
                    return path
            except OSError:
                pass
        return local_directory(self.terminal.get_current_directory_uri()) or (
            self.initial_directory if os.path.isdir(self.initial_directory) else str(Path.home())
        )

    def apply_style(self):
        prefs = self.window.prefs
        theme = prefs["theme"]
        if theme == "System":
            theme = "ALPHA Dark" if Adw.StyleManager.get_default().get_dark() else "ALPHA Light"
        foreground, background, palette = preferences.PALETTES[theme]
        self.terminal.set_colors(color(foreground), color(background), [color(value) for value in palette])
        self.terminal.set_font(Pango.FontDescription.from_string(prefs["font"]))

    def stop(self):
        if self.disposed:
            return
        self.disposed = True
        self.cancellable.cancel()
        # Let VTE dispose of the widget, close the PTY and reap the child.
        while child := self.get_first_child():
            self.remove(child)
        self.terminal = None


class Tab(Gtk.Box):
    def __init__(self):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.panes = []
        self.active = None
        self.page = None

    @staticmethod
    def detach(widget):
        parent = widget.get_parent()
        if isinstance(parent, Gtk.Paned):
            if parent.get_start_child() == widget:
                parent.set_start_child(None)
                return parent.set_start_child
            parent.set_end_child(None)
            return parent.set_end_child
        parent.remove(widget)
        return parent.append

    def add(self, pane, orientation):
        if self.active is None:
            self.append(pane)
        else:
            original = self.active
            size = original.get_width() if orientation == Gtk.Orientation.HORIZONTAL else original.get_height()
            attach = self.detach(original)
            split = Gtk.Paned(orientation=orientation, wide_handle=True, vexpand=True, hexpand=True)
            split.set_start_child(original)
            split.set_end_child(pane)
            split.set_resize_start_child(True)
            split.set_resize_end_child(True)
            attach(split)
            if size > 1:
                split.set_position(size // 2)
        self.panes.append(pane)
        self.active = pane

    def remove_pane(self, pane):
        divider = pane.get_parent()
        other = divider.get_end_child() if divider.get_start_child() == pane else divider.get_start_child()
        self.detach(other)
        self.detach(pane)
        self.detach(divider)(other)
        self.panes.remove(pane)
        self.active = self.panes[0] if self.active == pane else self.active


class TerminalWindow(Window):
    def __init__(self, app):
        self.prefs = preferences.read()
        super().__init__(app, "Terminal", sidebar=False)
        self.tabs = Adw.TabView()
        self.tabs.set_shortcuts(Adw.TabViewShortcuts.NONE)
        self.tabs.connect("notify::selected-page", self.selected)
        self.tabs.connect("close-page", self.request_tab_close)
        self.tabs.connect("page-detached", self.page_detached)
        self.connect("close-request", self.request_window_close)
        self.closing = False

        bar = Adw.TabBar(view=self.tabs, autohide=False)
        self.main.add_top_bar(bar)
        self.new_tab_button = btn("New Tab", self.new_tab, "tab-new-symbolic")
        self.head.pack_start(self.new_tab_button)
        self.head.pack_end(btn("Search Output", self.toggle_search, "system-search-symbolic"))
        self.menu = Gtk.MenuButton(icon_name="open-menu-symbolic", tooltip_text="Terminal Actions")
        self.head.pack_end(self.menu)

        self.find_entry = Gtk.SearchEntry(placeholder_text="Find in this pane", hexpand=True)
        self.find_entry.connect("search-changed", lambda *_: self.search())
        self.find_entry.connect("activate", lambda *_: self.search())
        self.find_entry.connect("stop-search", lambda *_: self.toggle_search(False))
        self.find_status = label("", "dim-label")
        find = box(self.find_entry, self.find_status,
                   btn("Previous Match", lambda: self.search(False), "go-up-symbolic"),
                   btn("Next Match", self.search, "go-down-symbolic"),
                   btn("Close Search", lambda: self.toggle_search(False), "window-close-symbolic"), pad=6)
        self.find_bar = Gtk.Revealer(child=find)
        self.main.add_top_bar(self.find_bar)
        self.main.set_content(self.tabs)
        self.actions = {
            "new-tab": self.new_tab, "split-right": lambda: self.split_pane(Gtk.Orientation.HORIZONTAL),
            "split-down": lambda: self.split_pane(Gtk.Orientation.VERTICAL),
            "close-pane": self.close_pane, "next-pane": self.next_pane,
            "previous-tab": self.tabs.select_previous_page, "next-tab": self.tabs.select_next_page,
            "search": self.toggle_search, "copy": self.copy, "paste": self.paste, "open-files": self.open_files,
        }
        model = Gio.Menu()
        for action, (title, _) in preferences.SHORTCUTS.items():
            self.add_command(action, self.actions[action])
            model.append(title, "win." + action)
        self.add_command("preferences", self.preferences)
        model.append("Preferences", "win.preferences")
        self.menu.set_menu_model(model)
        # Handle configured shortcuts before VTE can consume their keystrokes.
        keys = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        keys.connect("key-pressed", self.on_key)
        self.add_controller(keys)
        Adw.StyleManager.get_default().connect_object("notify::dark", self.desktop_style_changed, self)

    @staticmethod
    def desktop_style_changed(window, _property):
        window.style()
        for tab in window.all_tabs():
            for pane in tab.panes:
                pane.apply_style()

    def style(self):
        super().style()
        self.set_opacity(0.90 if self.prefs["transparency"] else 1)

    def all_tabs(self):
        return [self.tabs.get_nth_page(i).get_child() for i in range(self.tabs.get_n_pages())]

    def current_tab(self):
        page = self.tabs.get_selected_page()
        return page.get_child() if page else None

    def active_pane(self):
        tab = self.current_tab()
        return tab.active if tab else None

    def new_tab(self, directory=None, args=None):
        current = self.active_pane()
        directory = directory or (current.cwd() if current else str(Path.home()))
        tab = Tab()
        pane = Pane(self, tab, directory)
        tab.add(pane, None)
        tab.page = self.tabs.append(tab)
        self.tabs.set_selected_page(tab.page)
        self.update_title(pane)
        pane.spawn(args or [shell()])
        pane.terminal.grab_focus()
        return pane

    def split_pane(self, orientation):
        tab = self.current_tab()
        if tab is None:
            return None
        pane = Pane(self, tab, tab.active.cwd())
        self.new_tab_button.grab_focus()
        tab.add(pane, orientation)
        pane.spawn([shell()])
        pane.terminal.grab_focus()
        return pane

    def selected(self, *_):
        pane = self.active_pane()
        if pane:
            pane.terminal.grab_focus()
            self.update_title(pane)
            if self.find_bar.get_reveal_child():
                self.search()

    def update_title(self, pane):
        if pane.disposed or pane.tab.page is None or pane != pane.tab.active:
            return
        directory = pane.cwd()
        home = str(Path.home())
        title = "~" if directory == home else Path(directory).name or directory
        pane.tab.page.set_title(title)
        # TabPage tooltips support markup.
        pane.tab.page.set_tooltip(GLib.markup_escape_text(os.fsdecode(directory)))
        if pane == self.active_pane():
            self.set_title(f"{title} — ALPHA Terminal")

    def close_pane(self):
        pane = self.active_pane()
        if pane is None:
            return
        if len(pane.tab.panes) == 1:
            self.tabs.close_page(pane.tab.page)
        elif pane.live:
            choose(self, "Close this pane?", "Its running shell or command will end.", lambda: self.finish_pane(pane))
        else:
            self.finish_pane(pane)

    def finish_pane(self, pane):
        if pane.disposed:
            return
        self.new_tab_button.grab_focus()
        pane.stop()
        pane.tab.remove_pane(pane)
        self.selected()

    def request_tab_close(self, view, page):
        tab = page.get_child()

        def finish(approved):
            if approved:
                if tab == self.current_tab():
                    self.new_tab_button.grab_focus()
                for pane in tab.panes:
                    pane.stop()
            view.close_page_finish(page, approved)

        if not any(pane.live for pane in tab.panes):
            finish(True)
        else:
            dialog = Adw.MessageDialog(transient_for=self, heading="Close this tab?",
                                        body="Its running shells and commands will end.")
            dialog.add_response("cancel", "Cancel")
            dialog.add_response("close", "Close Tab")
            dialog.set_response_appearance("close", Adw.ResponseAppearance.DESTRUCTIVE)
            dialog.set_default_response("cancel")
            dialog.set_close_response("cancel")
            dialog.connect("response", lambda _, response: finish(response == "close"))
            dialog.present()
        return True

    def page_detached(self, *_):
        if not self.tabs.get_n_pages() and not self.closing:
            self.close()

    def request_window_close(self, *_):
        panes = [pane for tab in self.all_tabs() for pane in tab.panes]
        if not self.closing and any(pane.live for pane in panes):
            def finish():
                self.closing = True
                self.close()
            choose(self, "Close ALPHA Terminal?", "All running shells and commands in this window will end.", finish)
            return True
        self.closing = True
        self.new_tab_button.grab_focus()
        for pane in panes:
            pane.stop()
        return False

    def next_pane(self):
        tab = self.current_tab()
        if tab:
            index = tab.panes.index(tab.active)
            tab.panes[(index + 1) % len(tab.panes)].terminal.grab_focus()

    def toggle_search(self, visible=None):
        visible = not self.find_bar.get_reveal_child() if visible is None else visible
        self.find_bar.set_reveal_child(visible)
        if visible:
            self.find_entry.grab_focus()
        elif pane := self.active_pane():
            pane.terminal.grab_focus()

    def search(self, forward=True):
        pane = self.active_pane()
        if pane is None:
            return False
        text = self.find_entry.get_text()
        if text != pane.search_text:
            pattern = Vte.Regex.new_for_search(re.escape(text), -1, PCRE2_MULTILINE | PCRE2_CASELESS) if text else None
            pane.terminal.search_set_regex(pattern, 0)
            pane.search_text = text
        if not text:
            self.find_status.set_text("")
            return False
        found = pane.terminal.search_find_next() if forward else pane.terminal.search_find_previous()
        self.find_status.set_text("" if found else "No match")
        return found

    def copy(self):
        if (pane := self.active_pane()) and pane.terminal.get_has_selection():
            pane.terminal.copy_clipboard_format(Vte.Format.TEXT)

    def paste(self):
        if pane := self.active_pane():
            pane.terminal.paste_clipboard()

    def open_files(self):
        pane = self.active_pane()
        if pane is None:
            return
        directory = Gio.File.new_for_path(pane.cwd())
        context = self.get_display().get_app_launch_context()
        try:
            files = Gio.DesktopAppInfo.new(FILES_ID)
        except TypeError:
            files = None
        try:
            if files and files.launch([directory], context):
                return
        except GLib.Error:
            pass
        try:
            Gio.AppInfo.launch_default_for_uri(directory.get_uri(), context)
        except GLib.Error as error:
            choose(self, "Could not open the current folder", error.message)

    def add_command(self, name, callback):
        action = Gio.SimpleAction.new(name, None)
        action.connect("activate", lambda *_: callback())
        self.add_action(action)

    def on_key(self, _controller, keyval, _keycode, state):
        modifiers = state & Gtk.accelerator_get_default_mod_mask()
        if not modifiers:
            return False
        key = Gtk.accelerator_name(Gdk.keyval_to_lower(keyval), modifiers)
        for action, binding in self.prefs["shortcuts"].items():
            if binding and key == binding:
                self.activate_action("win." + action, None)
                return True
        return False

    def change_preferences(self, **values):
        updated = self.prefs | values
        try:
            preferences.save(updated)
        except (OSError, GLib.Error) as error:
            choose(self, "Could not save terminal preferences", str(error))
            return False
        self.prefs = updated
        self.style()
        for tab in self.all_tabs():
            for pane in tab.panes:
                pane.apply_style()
        return True

    def preferences(self):
        dialog = Adw.PreferencesWindow(transient_for=self, modal=True, title="Terminal Preferences")
        appearance = Adw.PreferencesPage(title="Appearance", icon_name="preferences-desktop-theme-symbolic")
        group = Adw.PreferencesGroup(title="Terminal Appearance")
        appearance.add(group)
        theme = Adw.ComboRow(title="Color Theme", model=Gtk.StringList.new(preferences.THEMES))
        theme.set_selected(preferences.THEMES.index(self.prefs["theme"]))
        theme.connect("notify::selected", lambda row, _: self.change_preferences(theme=preferences.THEMES[row.get_selected()]))
        group.add(theme)
        font = Gtk.FontButton(font=self.prefs["font"], valign=Gtk.Align.CENTER, use_font=True)
        font.connect("font-set", lambda button: self.change_preferences(font=button.get_font()))
        font_row = Adw.ActionRow(title="Font")
        font_row.add_suffix(font)
        font_row.set_activatable_widget(font)
        group.add(font_row)
        transparency = Adw.SwitchRow(title="Translucent Window", active=self.prefs["transparency"])
        transparency.connect("notify::active", lambda row, _: self.change_preferences(transparency=row.get_active()))
        group.add(transparency)
        dialog.add(appearance)

        keys = Adw.PreferencesPage(title="Shortcuts", icon_name="input-keyboard-symbolic")
        group = Adw.PreferencesGroup(title="Terminal Shortcuts")
        for action, (title, _) in preferences.SHORTCUTS.items():
            row = Adw.ActionRow(title=title)
            edit = btn("Edit…", lambda action=action, row=row: self.edit_shortcut(dialog, action, row))
            edit.set_valign(Gtk.Align.CENTER)
            row.add_suffix(edit)
            row.set_activatable_widget(edit)
            group.add(row)
            self.show_key(row, action)
        keys.add(group)
        dialog.add(keys)
        dialog.present()

    def show_key(self, row, action):
        key = self.prefs["shortcuts"][action]
        _, value, modifiers = Gtk.accelerator_parse(key)
        row.set_subtitle(Gtk.accelerator_get_label(value, modifiers) if key else "Unassigned")

    def edit_shortcut(self, parent, action, row):
        selected = ""
        dialog = Adw.MessageDialog(transient_for=parent, heading=row.get_title(),
                                    body="Press a shortcut with Ctrl, Alt or Super.")
        for response, title in (("cancel", "Cancel"), ("clear", "Disable"),
                                ("reset", "Restore Default"), ("save", "Set Shortcut")):
            dialog.add_response(response, title)
        dialog.set_response_enabled("save", False)

        def capture(_controller, keyval, _code, state):
            nonlocal selected
            proposed = preferences.accelerator(Gtk.accelerator_name(
                keyval, state & Gtk.accelerator_get_default_mod_mask()))
            if not proposed:
                return False
            selected = proposed
            _, key, modifiers = Gtk.accelerator_parse(selected)
            dialog.set_body(Gtk.accelerator_get_label(key, modifiers))
            dialog.set_response_enabled("save", True)
            return True

        def apply(_dialog, response):
            if response == "cancel":
                return
            key = {"clear": "", "reset": preferences.defaults()[action], "save": selected}.get(response, "")
            shortcuts = self.prefs["shortcuts"]
            conflict = next((name for name, previous in shortcuts.items()
                             if name != action and key and previous == key), None)
            if conflict:
                choose(parent, "Shortcut already assigned", preferences.SHORTCUTS[conflict][0])
            elif self.change_preferences(shortcuts=shortcuts | {action: key}):
                self.show_key(row, action)

        controller = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        controller.connect("key-pressed", capture)
        dialog.add_controller(controller)
        dialog.set_close_response("cancel")
        dialog.connect("response", apply)
        dialog.present()


def command_line(app, invocation):
    parser = argparse.ArgumentParser(prog="alpha-terminal")
    parser.add_argument("--working-directory", metavar="PATH")
    args = invocation.get_arguments()[1:]
    delim = next((i for i, argument in enumerate(args) if argument in ("--", "-e")), len(args))
    command = args[delim + 1:]
    try:
        options = parser.parse_args(args[:delim])
        if delim < len(args) and not command:
            parser.error("a command is required after -- or -e")
    except SystemExit as result:
        return result.code
    cwd = os.fsdecode(invocation.get_cwd()) if invocation.get_cwd() else str(Path.home())
    if options.working_directory:
        cwd = os.path.abspath(os.path.join(cwd, os.path.expanduser(options.working_directory)))
    if not os.path.isdir(cwd):
        print(f"alpha-terminal: cannot open directory {cwd!r}", file=sys.stderr)
        return 1
    window = next((item for item in app.get_windows() if isinstance(item, TerminalWindow)), None)
    if window is None:
        window = TerminalWindow(app)
    window.new_tab(cwd, command)
    window.present()
    return 0


def main():
    app = Adw.Application(application_id="org.alpha.Terminal", flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
    app.connect("command-line", command_line)
    return app.run(sys.argv)


if __name__ == "__main__":
    raise SystemExit(main())
