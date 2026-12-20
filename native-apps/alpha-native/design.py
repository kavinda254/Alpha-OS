"""Shared ALPHA GTK4 components. Desktop settings are inherited unless overridden."""

import os, json, threading
from pathlib import Path
import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Gtk, Gdk, GLib, Gio, Adw, Pango

V = Gtk.Orientation.VERTICAL
config = Path(GLib.get_user_config_dir()) / "alpha/native.json"


def read_config():
    try:
        return json.loads(config.read_text())
    except (OSError, ValueError):
        return {}


def save(**values):
    config.parent.mkdir(parents=True, exist_ok=True)
    GLib.file_set_contents(str(config), json.dumps(read_config() | values).encode())


def box(*items, vertical=False, gap=8, pad=0, **kw):
    w = Gtk.Box(
        orientation=V if vertical else Gtk.Orientation.HORIZONTAL, spacing=gap, **kw
    )
    for edge in ("start", "end", "top", "bottom"):
        getattr(w, "set_margin_" + edge)(pad)
    for item in items:
        w.append(item)
    return w


def label(text="", style="", **kw):
    w = Gtk.Label(label=text, xalign=0, **kw)
    if style:
        w.add_css_class(style)
    return w


def btn(title, action, icon=None):
    w = Gtk.Button(tooltip_text=title)
    if icon:
        w.set_icon_name(icon)
    else:
        w.set_label(title)
    w.update_property([Gtk.AccessibleProperty.LABEL], [title])
    w.connect("clicked", lambda *_: action())
    return w


def scroll(child):
    return Gtk.ScrolledWindow(child=child, vexpand=True, hexpand=True)


def choose(win, title, detail, action=None):
    d = Adw.MessageDialog(transient_for=win, heading=title, body=detail)
    d.add_response("cancel", "Cancel" if action else "Close")
    d.set_default_response("cancel")
    if action:
        d.add_response("ok", "Continue")
        d.connect("response", lambda _, r: action() if r == "ok" else None)
    d.present()
    return d


def work(win, fn, done=lambda x: None, finish=lambda: None):
    def deliver(value, error):
        try:
            if error:
                choose(win, "Could not complete", str(error))
            else:
                done(value)
        finally:
            finish()
        return False

    def run():
        try:
            value = fn()
        except Exception as e:
            GLib.idle_add(deliver, None, e)
        else:
            GLib.idle_add(deliver, value, None)

    threading.Thread(target=run, daemon=True).start()


def shortcut(w, key, action):
    c = Gtk.ShortcutController()
    c.add_shortcut(
        Gtk.Shortcut.new(
            Gtk.ShortcutTrigger.parse_string(key),
            Gtk.CallbackAction.new(lambda *_: (action(), True)[1]),
        )
    )
    w.add_controller(c)


class Window(Adw.ApplicationWindow):
    def __init__(self, app, title, *, sidebar=True):
        super().__init__(
            application=app,
            title="ALPHA " + title,
            default_width=1100,
            default_height=730,
        )
        self.head = Adw.HeaderBar()
        self.head.pack_end(
            btn("Appearance", self.preferences, "preferences-system-symbolic")
        )
        self.main = Adw.ToolbarView()
        self.main.add_top_bar(self.head)
        if sidebar:
            self.side = box(vertical=True, gap=4, pad=12, width_request=174)
            sidebar_view = Adw.ToolbarView()
            sidebar_view.add_top_bar(
                Adw.HeaderBar(title_widget=label("ALPHA   /   " + title, "heading"))
            )
            sidebar_view.set_content(scroll(self.side))
            self.split = Adw.OverlaySplitView(
                sidebar=sidebar_view,
                content=self.main,
                min_sidebar_width=205,
                max_sidebar_width=224,
            )
            self.set_content(self.split)
            self.head.pack_start(btn("Navigation", self.toggle, "sidebar-show-symbolic"))
            bp = Adw.Breakpoint.new(Adw.BreakpointCondition.parse("max-width: 780sp"))
            bp.add_setter(self.split, "collapsed", True)
            self.add_breakpoint(bp)
        else:
            self.set_content(self.main)
        self.set_size_request(360, 320)
        self.css = Gtk.CssProvider()
        Gtk.StyleContext.add_provider_for_display(self.get_display(), self.css, 600)
        self.style()

    def toggle(self):
        self.split.set_show_sidebar(not self.split.get_show_sidebar())

    def style(self):
        prefs = read_config()
        manager = Adw.StyleManager.get_default()
        manager.set_color_scheme(
            getattr(Adw.ColorScheme, prefs.get("theme", "DEFAULT"))
        )
        dark = manager.get_dark()
        accent = prefs.get("accent", "#0088FF")
        if accent not in ("#0088FF", "#29D2F5", "#0033DD"):
            accent = "#0088FF"
        square = (
            "windowcontrols button, windowcontrols button image {border-radius: 0;}"
            if prefs.get("square")
            else ""
        )
        css = f"""
        @define-color accent_bg_color {accent};
        @define-color window_bg_color {'#080F25' if dark else '#F5F8FF'};
        @define-color card_bg_color {'#111827' if dark else '#FFFFFF'};
        .tile {{background: @card_bg_color; border-radius: 18px; padding: 16px;
         box-shadow: 0 2px 6px alpha(black,.08);}}
        .nav {{padding: 10px; border-radius: 10px;}}
        .nav:checked {{background: alpha({accent},.22);}}
        .metric {{font-weight: 700; font-size: 21px;}}
        {square}"""
        self.css.load_from_data(css.encode())
        self.set_opacity(0.95 if prefs.get("glass") else 1)
        gtk = Gtk.Settings.get_default()
        gtk.reset_property("gtk-enable-animations")
        if prefs.get("reduce"):
            gtk.set_property("gtk-enable-animations", False)

    def preferences(self):
        body = box(vertical=True)

        def change(k, v):
            save(**{k: v})
            self.style()

        for k, items in [
            ("theme", ["DEFAULT", "FORCE_LIGHT", "FORCE_DARK"]),
            ("accent", ["#0088FF", "#0033DD", "#29D2F5"]),
        ]:
            body.append(
                box(
                    *(
                        btn(
                            t.replace("FORCE_", "").title(),
                            lambda t=t, k=k: change(k, t),
                        )
                        for t in items
                    )
                )
            )
        for k, title in [
            ("glass", "Translucent window"),
            ("reduce", "Reduce motion"),
            ("square", "Square window controls"),
        ]:
            w = Gtk.CheckButton(label=title, active=read_config().get(k, False))
            w.connect("toggled", lambda w, k=k: change(k, w.get_active()))
            body.append(w)
        choose(self, "Appearance", "").set_extra_child(body)

    def nav(self, name, icon, fn):
        w = Gtk.ToggleButton(
            child=box(
                Gtk.Image(icon_name=icon),
                label(name, ellipsize=Pango.EllipsizeMode.END),
                gap=12,
            )
        )
        w.add_css_class("flat")
        w.add_css_class("nav")

        def click(*_):
            for item in self.side:
                if isinstance(item, Gtk.ToggleButton):
                    item.set_active(item == w)
            if self.split.get_collapsed():
                self.split.set_show_sidebar(False)
            fn()

        w.connect("clicked", click)
        self.side.append(w)
        return w


def start(cls):
    if not os.geteuid():
        raise SystemExit("Run as your desktop user")
    app = Adw.Application(application_id="org.alpha." + cls.__name__)
    app.connect("activate", lambda app: (app.get_active_window() or cls(app)).present())
    app.run([])
