from design import *
from metrics import Sampler, NA, size, rate, command, control, ps, key
from collections import defaultdict, deque
import subprocess, time

pages = {
    "Overview": "view-grid",
    "Applications": "applications-other",
    "Processes": "view-list",
    "Performance": "utilities-system-monitor",
    "Startup applications": "system-run",
    "Services": "preferences-system",
    "Network": "network-wired",
    "Hardware": "computer",
    "Power": "battery",
    "Settings": "emblem-system",
}


def format_value(k, n):
    if n is None:
        return NA
    if k in ("Network", "Disk"):
        return rate(n)
    if k == "Uptime":
        return f"{n//3600}h {n//60%60}m"
    if k == "Applications":
        return str(n)
    return f"{n:.1f}" + (" °C" if k == "CPU temperature" else "%")


def startup():
    folder = Path(GLib.get_user_config_dir()) / "autostart"
    return sorted(
        p
        for p in folder.glob("*.desktop*")
        if p.name.endswith((".desktop", ".desktop.disabled"))
        and p.is_file()
        and not p.is_symlink()
    )


def toggle_startup(p):
    if p not in startup():
        raise ValueError("Entry changed")
    dest = p.with_suffix("") if p.suffix == ".disabled" else Path(str(p) + ".disabled")
    Gio.File.new_for_path(str(p)).move(
        Gio.File.new_for_path(str(dest)),
        Gio.FileCopyFlags.NOFOLLOW_SYMLINKS,
        None,
        None,
    )


class Monitor(Window):
    def __init__(self, app):
        super().__init__(app, "Monitor")
        self.history = defaultdict(lambda: deque(maxlen=90))
        self.values, self.details, self.rows = {}, {}, []
        self.sampler = Sampler()
        self.apps = {
            a.get_executable().split("/")[-1]: a
            for a in Gio.AppInfo.get_all()
            if a.should_show() and a.get_executable()
        }
        self.seconds = read_config().get("interval", 2)
        self.head.pack_end(
            btn("Compact monitor", self.compact, "view-restore-symbolic")
        )
        self.buttons = {
            name: self.nav(name, icon + "-symbolic", lambda n=name: self.page(n))
            for name, icon in pages.items()
        }
        self.buttons["Overview"].set_active(True)
        self.mini = None
        self.page("Overview")
        GLib.idle_add(self.tick)

    def compact(self):
        if not self.mini:
            self.mini = Adw.Window(
                transient_for=self,
                title="ALPHA Monitor",
                default_width=300,
                hide_on_close=True,
            )
            self.mini_text = label("Sampling…", "heading")
            self.mini.set_content(
                box(Adw.HeaderBar(), self.mini_text, vertical=True, pad=12)
            )
        self.mini.present()

    def tick(self):
        hidden = not self.get_mapped() or bool(
            self.get_surface().get_state() & Gdk.ToplevelState.MINIMIZED
        )

        def next_tick():
            GLib.timeout_add_seconds(10 if hidden else self.seconds, self.tick)

        if hidden and not (self.mini and self.mini.get_visible()):
            next_tick()
        else:
            work(self, self.sampler.sample, self.update, next_tick)
        return False

    def update(self, data):
        self.values, self.details, self.rows = data
        self.values["Applications"] = len(
            {r[0] for r in self.rows if r[0] in self.apps}
        )
        for k, v in self.values.items():
            self.history[k].append(v)
        for k, (value, area) in self.cards.items():
            value.set_text(format_value(k, self.values[k]))
            area.queue_draw()
        if self.mini:
            self.mini_text.set_text(
                "    ".join(
                    k + " " + format_value(k, self.values[k]) for k in ["CPU", "Memory"]
                )
            )
        if self.section in ("Applications", "Processes"):
            self.populate()
        if self.info:
            self.info.set_text(self.details.get(self.metric, NA))

    def card(self, k, large=False):
        value = label(format_value(k, self.values.get(k)), "metric")
        area = Gtk.DrawingArea(content_height=185 if large else 56, hexpand=True)

        def draw(_, cr, w, h):
            samples = list(self.history[k])
            if not samples:
                return
            limit = (
                max([n for n in samples if n is not None] + [1])
                if k in ("Network", "Disk", "Uptime", "Applications")
                else 100
            )
            cr.set_source_rgba(0.46, 0.56, 0.72, 0.18)
            for y in (0.25, 0.5, 0.75):
                cr.move_to(0, h * y)
                cr.line_to(w, h * y)
            cr.stroke()
            cr.set_line_width(2.4)
            points = False
            for i, n in enumerate(samples):
                if n is None:
                    points = False
                    continue
                x = i * w / max(14, len(samples) - 1)
                y = h - 2 - (h - 4) * n / limit
                (cr.line_to if points else cr.move_to)(x, y)
                points = True
            import cairo

            gradient = cairo.LinearGradient(0, 0, w, 0)
            gradient.add_color_stop_rgb(0, 0, 0.42, 1)
            gradient.add_color_stop_rgb(1, 0.05, 0.78, 0.9)
            cr.set_source(gradient)
            cr.stroke()

        area.set_draw_func(draw)
        self.cards[k] = (value, area)
        w = Gtk.Button(
            child=box(
                label(
                    "Applications · matched" if k == "Applications" else k, "heading"
                ),
                value,
                area,
                vertical=True,
            )
        )
        w.add_css_class("tile")
        w.connect(
            "clicked",
            lambda *_: self.page(
                "Applications" if k == "Applications" else "Performance", k
            ),
        )
        return w

    def page(self, name, metric="CPU"):
        self.section = name
        self.buttons[name].set_active(True)
        for n, w in self.buttons.items():
            if n != name:
                w.set_active(False)
        self.cards = {}
        self.info = None
        body = box(label(name, "title-1"), vertical=True, pad=20, gap=14)
        self.main.set_content(scroll(body))
        if name == "Overview":
            flow = Gtk.FlowBox(
                selection_mode=Gtk.SelectionMode.NONE,
                max_children_per_line=3,
                min_children_per_line=1,
                homogeneous=True,
                row_spacing=6,
                column_spacing=6,
            )
            for k in (
                "CPU",
                "Memory",
                "GPU",
                "Disk",
                "Network",
                "CPU temperature",
                "Battery",
                "Uptime",
                "Applications",
            ):
                flow.append(self.card(k))
            body.append(flow)
        elif name in ("Performance", "Network", "Power", "Hardware"):
            self.metric = {
                "Network": "Network",
                "Power": "Battery",
                "Hardware": "GPU",
            }.get(name, metric)
            body.append(
                box(
                    *(
                        btn(k, lambda k=k: self.page("Performance", k))
                        for k in ("CPU", "Memory", "GPU", "Disk", "Network", "Battery")
                    )
                )
            )
            body.append(self.card(self.metric, True))
            self.info = label(
                self.details.get(self.metric, NA), wrap=True, selectable=True
            )
            body.append(self.info)
            if name == "Power":
                mode = label("ALPHA Boost")
                body.append(mode)
                work(
                    self,
                    lambda: command("powerprofilesctl", "get"),
                    lambda m: mode.set_text(
                        "ALPHA Boost   "
                        + {
                            "power-saver": "Eco",
                            "balanced": "Balanced",
                            "performance": "Turbo",
                        }.get(m, NA)
                    ),
                )
                body.append(
                    btn(
                        "Open Boost",
                        lambda: subprocess.Popen(
                            ["gtk-launch", "alpha-standard-power"]
                        ),
                    )
                )
        elif name in ("Applications", "Processes"):
            self.query = Gtk.SearchEntry(
                placeholder_text="Search name, type, PID or status"
            )
            self.query.connect("search-changed", lambda *_: self.populate())
            body.append(self.query)
            self.tree = Gtk.TreeView()
            self.model = Gtk.TreeStore(
                str, int, float, float, float, str, str, object, Gio.Icon
            )
            self.tree.set_model(self.model)
            for i, title in enumerate(
                ("Name", "PID", "CPU", "RAM", "Disk/s", "Status", "Type")
            ):
                col = Gtk.TreeViewColumn(title)
                if i == 0:
                    icon = Gtk.CellRendererPixbuf()
                    col.pack_start(icon, False)
                    col.add_attribute(icon, "gicon", 8)
                cell = Gtk.CellRendererText()
                col.pack_start(cell, True)

                def render(col, cell, m, it, _, i=i):
                    v = m.get_value(it, i)
                    if i in (2, 3, 4):
                        v = NA if v < 0 else (f"{v:.1f}%" if i == 2 else size(v))
                    cell.set_property("text", str(v))

                col.set_cell_data_func(cell, render, None)
                col.set_sort_column_id(i)
                self.tree.append_column(col)
            body.append(scroll(self.tree))
            body.append(
                box(
                    *(
                        btn(t, lambda t=t: self.action(t))
                        for t in (
                            "Properties",
                            "Location",
                            "Lower priority",
                            "End task",
                        )
                    )
                )
            )
            self.populate()
        elif name == "Services":
            result = label("Reading systemd…", selectable=True)
            body.append(result)
            work(
                self,
                lambda: command(
                    "systemctl",
                    "list-units",
                    "--all",
                    "--type=service",
                    "--no-pager",
                    "--plain",
                ),
                result.set_text,
            )
        elif name == "Startup applications":
            body.append(label("Personal startup entries"))
            for p in startup():
                body.append(
                    btn(
                        ("Enable   " if p.suffix == ".disabled" else "Disable   ")
                        + p.name,
                        lambda p=p: choose(
                            self,
                            "Change startup?",
                            str(p),
                            lambda: work(
                                self,
                                lambda: toggle_startup(p),
                                lambda _: self.page(name),
                            ),
                        ),
                    )
                )
            if not startup():
                body.append(label("No personal entries"))
        elif name == "Settings":

            def interval(n):
                self.seconds = n
                save(interval=n)

            body.append(
                box(
                    label("Refresh"),
                    *(btn(f"{n} s", lambda n=n: interval(n)) for n in [1, 2, 5, 10]),
                )
            )
            body.append(btn("Appearance", self.preferences))

            def export():
                p = Path.home() / f"alpha-diagnostics-{time.time_ns()}.json"
                with p.open("x") as f:
                    json.dump([self.values, self.details], f, indent=2)
                return p

            body.append(
                btn(
                    "Export diagnostics",
                    lambda: work(
                        self, export, lambda p: choose(self, "Report saved", str(p))
                    ),
                )
            )

    def selected(self):
        m, it = self.tree.get_selection().get_selected()
        return m[it][7] if it else None

    def populate(self):
        m = self.model
        selected = self.selected()
        expanded = set()
        self.tree.map_expanded_rows(
            lambda _, path, *args: expanded.add(m[path][7]), None
        )
        m.clear()
        search = self.query.get_text().casefold()
        rows = {
            r[1]: r
            for r in self.rows
            if search in " ".join(map(str, r[:3] + r[6:8])).casefold()
        }
        nodes = {}

        def add(pid):
            if pid in nodes:
                return nodes[pid]
            r = rows[pid]
            nodes[pid] = None
            parent = add(r[2]) if r[2] in rows else None
            app = self.apps.get(r[0])
            if self.section == "Applications" and not app and not parent:
                return
            icon = (
                app.get_icon()
                if app
                else Gio.ThemedIcon.new("application-x-executable")
            )
            it = m.append(
                parent, [*(v if v is not None else -1 for v in r[:2] + r[3:]), icon]
            )
            nodes[pid] = it
            if r[-1] == selected:
                self.tree.get_selection().select_iter(it)
            return it

        for pid in rows:
            add(pid)
        for pid, it in nodes.items():
            if it and rows[pid][-1] in expanded:
                self.tree.expand_to_path(m.get_path(it))

    def action(self, title):
        identity = self.selected()
        if not identity:
            return choose(self, "Select a process", "")

        def inspect():
            p = ps.Process(identity[0])
            if key(p) != identity:
                raise ValueError("Selection changed")
            return p.name(), p.exe(), p.nice()

        def show(result):
            name, path, nice = result
            if title == "Location":
                return Gio.AppInfo.launch_default_for_uri(
                    Path(path).parent.as_uri(), None
                )
            choose(
                self,
                title,
                f"{name}   ·   PID {identity[0]}\n{path}\nNice {nice}\nProcess GPU and network   {NA}",
                (
                    None
                    if title == "Properties"
                    else lambda: work(
                        self, lambda: control(identity, title == "Lower priority")
                    )
                ),
            )

        work(self, inspect, show)


if __name__ == "__main__":
    start(Monitor)
