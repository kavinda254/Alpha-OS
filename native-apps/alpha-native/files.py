"""ALPHA Files. GIO locations with virtualized GTK directory models."""

import subprocess, sys, time, stat, datetime
from collections import deque
from design import *
import storage
from metrics import size

sys.path.append(str(Path(__file__).resolve().parents[2] / "standard/tools"))
sys.path.append("/usr/share/alpha-standard")
import fusion


def local(f):
    if f is None or not f.get_path():
        raise ValueError("Choose a local file or mounted directory")
    return Path(f.get_path())


def as_file(p):
    return Gio.File.new_for_path(str(p))


def drag(widget, get):
    source = Gtk.DragSource(actions=Gdk.DragAction.COPY)

    def prepare(*_):
        files = get()
        if files:
            return Gdk.ContentProvider.new_for_value(Gdk.FileList.new_from_list(files))

    source.connect("prepare", prepare)
    widget.add_controller(source)


def drop(widget, fn):
    dest = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
    dest.connect("drop", lambda _, value, x, y: (fn(value.get_files()), True)[1])
    widget.add_controller(dest)


def filtered(info, query, hidden, tags):
    if not hidden and info.get_is_hidden():
        return False
    for token in query.casefold().split():
        field, _, value = token.partition(":")
        if field == "ext" and value:
            ok = info.get_name().casefold().endswith("." + value)
        elif field == "type" and value:
            ok = value in (info.get_content_type() or "")
        elif field == "tag" and value:
            ok = value in tags.casefold()
        elif field == "min" and value.isdecimal():
            ok = info.get_size() >= int(value)
        elif field == "after" and value:
            date = info.get_modification_date_time()
            ok = date and date.format("%F") >= value
        else:
            ok = token in info.get_display_name().casefold()
        if not ok:
            return False
    return True


class Pane(Gtk.Box):
    def __init__(self, win, folder):
        super().__init__(orientation=V, spacing=8, hexpand=True, vexpand=True)
        self.win = win
        self.past, self.future = [], []
        self.folder = None
        self.address = Gtk.Entry(hexpand=True, placeholder_text="Location")
        self.address.connect(
            "activate",
            lambda entry: self.go(
                Gio.File.new_for_commandline_arg(os.path.expanduser(entry.get_text()))
            ),
        )
        self.append(
            box(
                btn(
                    "Back",
                    lambda: self.history(self.past, self.future),
                    "go-previous-symbolic",
                ),
                btn(
                    "Forward",
                    lambda: self.history(self.future, self.past),
                    "go-next-symbolic",
                ),
                btn("Up", lambda: self.go(self.folder.get_parent()), "go-up-symbolic"),
                self.address,
                btn("Refresh", self.reload, "view-refresh-symbolic"),
            )
        )
        self.crumbs = box()
        self.append(self.crumbs)
        self.search = Gtk.SearchEntry(
            placeholder_text="Search   ·   ext:png   type:image   min:1024   after:2026-01-01   tag:blue"
        )
        self.append(self.search)
        self.directory = Gtk.DirectoryList.new(
            "standard::*,time::modified,trash::orig-path", None
        )
        self.directory.connect("notify::error", self.status)
        self.filter = Gtk.CustomFilter.new(
            lambda i, *_: filtered(
                i,
                self.search.get_text(),
                win.hidden,
                win.tags.get(i.get_attribute_object("standard::file").get_uri(), ""),
            )
        )
        self.search.connect("search-changed", lambda *_: self.refilter())
        model = Gtk.FilterListModel.new(self.directory, self.filter)

        def compare(a, b, *_):
            def sort_key(f):
                return (
                    f.get_file_type() != Gio.FileType.DIRECTORY,
                    f.get_display_name().casefold(),
                )

            x, y = sort_key(a), sort_key(b)
            return (x > y) - (x < y)

        ordered = Gtk.SortListModel.new(model, Gtk.CustomSorter.new(compare))
        ordered.set_incremental(True)
        self.selection = Gtk.MultiSelection.new(ordered)
        self.selection.connect("items-changed", self.status)
        self.selection.connect("selection-changed", lambda *_: self.activate())
        self.area = scroll(None)
        self.append(self.area)
        self.count = label("", "caption")
        self.append(self.count)
        self.view()
        self.go(folder)
        focus = Gtk.EventControllerFocus()
        focus.connect("enter", lambda *_: self.activate())
        self.add_controller(focus)
        drop(self, lambda files: win.guard(lambda: win.enqueue(files, self.folder)))

    def activate(self):
        self.win.active = self
        for pane in self.win.panes():
            if pane == self:
                pane.count.add_css_class("accent")
            else:
                pane.count.remove_css_class("accent")

    def status(self, *_):
        err = self.directory.get_error()
        self.count.set_text(
            err.message if err else f"{self.selection.get_n_items()} items"
        )

    def refilter(self):
        self.filter.changed(Gtk.FilterChange.DIFFERENT)

    def history(self, src, dst):
        if src:
            dst.append(self.folder)
            self.go(src.pop(), False)

    def reload(self):
        self.directory.set_file(None)
        self.go(self.folder, False)

    def go(self, f, record=True):
        if f is None:
            return
        if record and self.folder:
            self.past.append(self.folder)
            self.future.clear()
        self.folder = f
        self.address.set_text(f.get_parse_name())
        self.search.set_text("")
        self.directory.set_file(f)
        self.status()
        while self.crumbs.get_first_child():
            self.crumbs.remove(self.crumbs.get_first_child())
        path = []
        while f and len(path) < 3:
            path.append(f)
            f = f.get_parent()
        for part in reversed(path):
            b = btn(part.get_basename() or "/", lambda p=part: self.go(p))
            b.set_child(
                label(
                    part.get_basename() or "/",
                    ellipsize=Pango.EllipsizeMode.MIDDLE,
                    max_width_chars=16,
                )
            )
            b.add_css_class("flat")
            self.crumbs.append(b)
        parent = self.get_parent()
        if parent:
            self.win.title_tab(parent)

    def selected(self):
        selected = self.selection.get_selection()
        return [
            self.selection.get_item(selected.get_nth(i)).get_attribute_object(
                "standard::file"
            )
            for i in range(selected.get_size())
        ]

    def view(self):
        grid = self.win.mode == "Grid"
        details = self.win.mode == "Details"
        factory = Gtk.SignalListItemFactory()

        def setup(_, item):
            icon = Gtk.Image(
                pixel_size=(
                    self.win.pixels
                    if grid
                    else (20 if self.win.mode == "Compact" else 32)
                )
            )
            name = Gtk.Label(
                ellipsize=Pango.EllipsizeMode.MIDDLE,
                hexpand=True,
                max_width_chars=15 if grid else 40,
                xalign=0.5 if grid else 0,
            )
            desc = label("", "caption", visible=details)
            item.widgets = (icon, name, desc)
            item.set_child(
                box(
                    icon,
                    name,
                    desc,
                    vertical=grid,
                    pad=3 if self.win.mode == "Compact" else 9,
                )
            )

        def bind(_, item):
            i = item.get_item()
            icon, name, desc = item.widgets
            icon.set_from_gicon(i.get_icon() or Gio.ThemedIcon.new("text-x-generic"))
            tag = self.win.tags.get(
                i.get_attribute_object("standard::file").get_uri(), ""
            )
            name.set_text(i.get_display_name() + ("   • " + tag if tag else ""))
            if details:
                date = i.get_modification_date_time()
                desc.set_text(
                    size(i.get_size()) + "    " + (date.format("%F %R") if date else "")
                )

        factory.connect("setup", setup)
        factory.connect("bind", bind)
        w = (Gtk.GridView if grid else Gtk.ListView).new(self.selection, factory)
        w.connect("activate", lambda _, index: self.win.guard(lambda: self.open(index)))
        drag(w, self.selected)
        shortcut(w, "space", lambda: self.win.guard(self.win.peek))
        for key, fn in self.win.keys.items():
            shortcut(w, key, lambda fn=fn: self.win.guard(fn))
        self.area.set_child(w)

    def open(self, index):
        info = self.selection.get_item(index)
        f = info.get_attribute_object("standard::file")
        if info.get_file_type() == Gio.FileType.DIRECTORY:
            self.go(f)
        elif Path(info.get_name()).suffix.lower() in fusion.ROUTES:
            subprocess.Popen(["/usr/bin/python3", fusion.__file__, str(local(f))])
        else:
            Gio.AppInfo.launch_default_for_uri(f.get_uri(), None)


class Files(Window):
    def __init__(self, app):
        super().__init__(app, "Files")
        self.hidden = False
        self.mode = "Grid"
        self.pixels = 56
        self.tags = read_config().get("tags", {})
        self.clip = []
        self.queue = deque()
        self.undo = []
        self.shelf = None
        self.tabs = Gtk.Notebook(scrollable=True, vexpand=True)
        self.tabs.connect(
            "switch-page",
            lambda _, page, i: setattr(self, "active", page.get_first_child()),
        )
        self.progress = Gtk.ProgressBar(
            show_text=True, hexpand=True, ellipsize=Pango.EllipsizeMode.END
        )
        self.transfer = box(
            self.progress,
            btn("Pause / resume", self.pause),
            btn("Cancel", lambda: self.queue[0].cancel.set()),
        )
        self.transfer.set_visible(False)
        self.keys = {
            "<Control>c": lambda: self.copy(False),
            "<Control>x": lambda: self.copy(True),
            "<Control>v": self.paste,
            "F2": self.rename,
            "Delete": self.trash,
            "<Control>h": self.show_hidden,
            "<Control>z": self.revert,
        }
        actions = {
            "New folder": lambda: self.create(True),
            "New file": lambda: self.create(False),
            "Rename / batch": self.rename,
            "Trash": self.trash,
            "Restore": self.restore,
            "Delete permanently": self.delete,
            "Undo move / rename": self.revert,
            "Properties": self.properties,
            "Copy path": lambda: self.get_clipboard().set(self.one().get_parse_name()),
            "SHA256": self.checksum,
            "Tag selection": self.tag,
            "Favorite folder": self.favorite,
            "Hidden files": self.show_hidden,
            "Open terminal": lambda: subprocess.Popen(
                [
                    "gnome-terminal",
                    "--working-directory",
                    str(local(self.active.folder)),
                ]
            ),
            "Terminal panel": self.terminal,
            "Compress": lambda: self.archive(False),
            "Extract": lambda: self.archive(True),
            "Find duplicates": lambda: self.analysis(True),
            "Storage usage": lambda: self.analysis(False),
            "ALPHA Connect": lambda: subprocess.Popen(
                ["gtk-launch", "alpha-standard-connect"]
            ),
            "ALPHA Search": lambda: subprocess.Popen(
                ["gtk-launch", "alpha-standard-search"]
            ),
            "ALPHA Shield": lambda: subprocess.Popen(
                ["gtk-launch", "alpha-standard-shield"]
            ),
        }
        menu = Gtk.MenuButton(
            icon_name="open-menu-symbolic", tooltip_text="File actions"
        )
        pop = Gtk.Popover()

        def call(fn):
            pop.popdown()
            self.guard(fn)

        options = scroll(
            box(
                *(btn(name, lambda fn=fn: call(fn)) for name, fn in actions.items()),
                vertical=True,
            )
        )
        options.set_min_content_height(380)
        options.set_min_content_width(240)
        pop.set_child(options)
        menu.set_popover(pop)
        self.head.pack_end(menu)
        self.head.pack_start(
            btn("New tab", lambda: self.tab(self.active.folder), "tab-new-symbolic")
        )
        self.head.pack_start(btn("Dual panes", self.dual, "view-dual-symbolic"))
        toolbar = box()
        for title, icon, fn in [
            ("Copy", "edit-copy", lambda: self.copy(False)),
            ("Cut", "edit-cut", lambda: self.copy(True)),
            ("Paste", "edit-paste", self.paste),
            ("Peek", "view-reveal", self.peek),
            ("Drop", "folder-download", self.shelf_window),
        ]:
            toolbar.append(btn(title, lambda fn=fn: self.guard(fn), icon + "-symbolic"))
        toolbar.append(label("", hexpand=True))
        modes = Gtk.DropDown.new_from_strings(["Grid", "List", "Compact", "Details"])
        modes.connect(
            "notify::selected",
            lambda w, _: self.layout(w.get_selected_item().get_string()),
        )
        toolbar.append(modes)
        for delta, ico in ((-8, "out"), (8, "in")):
            toolbar.append(
                btn(
                    "Zoom " + ico,
                    lambda d=delta: self.layout(self.mode, d),
                    "zoom-" + ico + "-symbolic",
                )
            )
        self.content = box(toolbar, self.tabs, self.transfer, vertical=True, pad=10)
        self.main.set_content(self.content)
        self.tab(as_file(Path.home()))
        self.volumes = Gio.VolumeMonitor.get()
        self.sidebar()
        for event in ("mount-added", "mount-removed"):
            self.volumes.connect(event, lambda *_: self.sidebar())
        shortcut(self, "<Control>t", lambda: self.tab(self.active.folder))
        shortcut(self, "<Control>l", lambda: self.active.address.grab_focus())
        shortcut(self, "F5", lambda: self.active.reload())
        self.connect("close-request", self.closing)

    def closing(self, *_):
        if self.queue:
            choose(
                self,
                "Transfers active",
                "Finish or cancel queued transfers before closing.",
            )
            return True
        return False

    def guard(self, action):
        try:
            action()
        except Exception as e:
            choose(self, "Files", str(e))

    def sidebar(self):
        while self.side.get_first_child():
            self.side.remove(self.side.get_first_child())

        def place(title, icon, f):
            return self.nav(title, icon + "-symbolic", lambda: self.active.go(f))

        place("Home", "user-home", as_file(Path.home())).set_active(True)
        place("Recent", "document-open-recent", Gio.File.new_for_uri("recent:///"))
        for n, icon in [
            ("Desktop", "user-desktop"),
            ("Documents", "folder-documents"),
            ("Downloads", "folder-download"),
            ("Pictures", "folder-pictures"),
            ("Music", "folder-music"),
            ("Videos", "folder-videos"),
        ]:
            key = (
                "DIRECTORY_" + n.upper().removesuffix("S")
                if n == "Downloads"
                else "DIRECTORY_" + n.upper()
            )
            path = GLib.get_user_special_dir(getattr(GLib.UserDirectory, key))
            place(n, icon, as_file(path or Path.home() / n))
        place("Trash", "user-trash", Gio.File.new_for_uri("trash:///"))
        self.side.append(label("   Locations", "caption"))
        place("Computer", "drive-harddisk", as_file("/"))
        place("Network", "network-workgroup", Gio.File.new_for_uri("network:///"))
        for mount in self.volumes.get_mounts():
            place(mount.get_name(), "drive-removable-media", mount.get_root())
        for uri in read_config().get("favorites", []):
            f = Gio.File.new_for_uri(uri)
            place(f.get_basename(), "starred", f)

    def panes(self):
        page = self.tabs.get_nth_page(self.tabs.get_current_page())
        return list(page) if page else []

    def title_tab(self, page):
        if self.tabs.page_num(page) >= 0:
            title = page.get_first_child().folder.get_basename() or "/"
            tab = box(
                label(title, ellipsize=Pango.EllipsizeMode.END, max_width_chars=18),
                btn(
                    "Close tab",
                    lambda: (
                        self.tabs.remove_page(self.tabs.page_num(page))
                        if self.tabs.get_n_pages() > 1
                        else self.close()
                    ),
                    "window-close-symbolic",
                ),
            )
            self.tabs.set_tab_label(page, tab)

    def tab(self, folder):
        page = box(Pane(self, folder))
        index = self.tabs.append_page(page, None)
        self.title_tab(page)
        self.tabs.set_tab_reorderable(page, True)
        self.tabs.set_current_page(index)
        self.active = page.get_first_child()

    def dual(self):
        panes = self.panes()
        page = panes[0].get_parent()
        if len(panes) == 1:
            page.append(Pane(self, panes[0].folder))
        else:
            page.remove(panes[1])
        self.active = panes[0]

    def layout(self, mode, delta=0):
        self.mode = mode
        self.pixels = min(128, max(24, self.pixels + delta))
        for p in self.panes():
            p.view()

    def show_hidden(self):
        self.hidden = not self.hidden
        for p in self.panes():
            p.refilter()

    def selection(self):
        files = self.active.selected()
        if not files:
            raise ValueError("Select files first")
        return files

    def one(self):
        return self.selection()[0]

    def copy(self, move):
        self.clip = self.selection()
        self.move = move
        self.active.count.set_text(
            f"{len(self.clip)} ready to " + ("move" if move else "copy")
        )

    def paste(self):
        if self.clip:
            self.enqueue(self.clip, self.active.folder, self.move)
            if self.move:
                self.clip = []

    def enqueue(self, files, dest, move=False):
        job = storage.Transfer([local(f) for f in files], local(dest), move)
        self.queue.append(job)
        if len(self.queue) == 1:
            self.run_queue()

    def run_queue(self):
        self.transfer.set_visible(bool(self.queue))
        if not self.queue:
            return
        job = self.queue[0]

        def report():
            if not self.queue or self.queue[0] != job:
                return False
            self.progress.set_fraction(min(1, job.done / max(1, job.total)))
            elapsed = time.monotonic() - job.started if job.started else 0
            speed = job.done / elapsed if elapsed else 0
            left = max(0, job.total - job.done)
            text = (
                "Paused"
                if job.paused.is_set()
                else ("Moving" if job.move else "Copying")
            )
            text += f"   ·   {len(self.queue)} queued   ·   {job.count}/{job.files} files   ·   {size(left)} left   ·   {size(speed)}/s"
            if speed and elapsed > 2 and not job.paused.is_set():
                text += f"   ·   ~{int(left/speed)}s"
            self.progress.set_text(text)
            return True

        def finish():
            self.queue.popleft()
            if job.move:
                self.undo.extend(job.completed)
            self.run_queue()

        report()
        GLib.timeout_add(130, report)
        work(self, job.run, finish=finish)

    def pause(self):
        flag = self.queue[0].paused
        if flag.is_set():
            flag.clear()
        else:
            flag.set()

    def prompt(self, title, default, fn):
        entry = Gtk.Entry(text=default)
        d = choose(self, title, "", lambda: self.guard(lambda: fn(entry.get_text())))
        d.set_extra_child(entry)
        entry.grab_focus()

    def create(self, folder):
        root = local(self.active.folder)

        def make(name):
            p = storage.child(root, name)
            work(self, lambda: p.mkdir() if folder else p.touch(exist_ok=False))

        self.prompt("New folder" if folder else "New file", "", make)

    def rename(self):
        paths = [local(f) for f in self.selection()]

        def change(name):
            if not name:
                raise ValueError("Enter a name")
            pairs = [
                (
                    p,
                    storage.child(
                        p.parent,
                        name if len(paths) == 1 else f"{name}-{i:03d}{p.suffix}",
                    ),
                )
                for i, p in enumerate(paths, 1)
            ]

            def apply():
                for p, target in pairs:
                    storage.rename(p, target)
                    self.undo.append((p, target, target.lstat().st_ino))

            work(self, apply)

        self.prompt(
            "Rename" if len(paths) == 1 else "Batch prefix · adds -001, -002…",
            paths[0].name if len(paths) == 1 else "",
            change,
        )

    def revert(self):
        if not self.undo:
            raise ValueError("No moves to undo")
        source, target, ino = self.undo[-1]

        def run():
            if target.lstat().st_ino != ino:
                raise ValueError("File changed")
            storage.rename(target, source)
            self.undo.pop()

        choose(self, "Undo move?", f"{target} → {source}", lambda: work(self, run))

    def trash(self):
        files = self.selection()
        choose(
            self,
            "Move to Trash?",
            f"{len(files)} selected",
            lambda: work(self, lambda: [as_file(local(f)).trash(None) for f in files]),
        )

    def restore(self):
        files = self.selection()

        def run():
            for f in files:
                if not f.has_uri_scheme("trash"):
                    raise ValueError("Select entries inside Trash")
                src = f.query_info(
                    "trash::orig-path", Gio.FileQueryInfoFlags.NOFOLLOW_SYMLINKS, None
                ).get_attribute_byte_string("trash::orig-path")
                if not src:
                    raise ValueError("Original location unavailable")
                f.move(as_file(src), Gio.FileCopyFlags.NOFOLLOW_SYMLINKS, None, None)

        choose(
            self,
            "Restore to original location?",
            f"{len(files)} selected",
            lambda: work(self, run),
        )

    def delete(self):
        files = self.selection()

        def remove():
            for f in files:
                if not f.is_native() and not f.has_uri_scheme("trash"):
                    raise ValueError("Unsupported location")
                f.delete(None)

        choose(
            self,
            "Permanently delete?",
            "Cannot be undone. Files and empty folders only.\n"
            + "\n".join(f.get_parse_name() for f in files),
            lambda: work(self, remove),
        )

    def properties(self):
        p = local(self.one())

        def show(s):
            text = f"{p}\n{size(s.st_size)}   ·   {stat.filemode(s.st_mode)}\n{datetime.datetime.fromtimestamp(s.st_mtime)}"
            d = choose(self, "Properties", text)
            if not stat.S_ISLNK(s.st_mode) and s.st_uid == os.getuid():

                def change(mode):
                    if len(mode) != 3 or not all(i in "01234567" for i in mode):
                        raise ValueError("Enter three octal digits")

                    def apply():
                        fd = os.open(p, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
                        try:
                            if not os.path.samestat(os.fstat(fd), s):
                                raise ValueError("Selection changed")
                            os.fchmod(fd, int(mode, 8))
                        finally:
                            os.close(fd)

                    choose(
                        self,
                        "Change permissions?",
                        str(p) + " → " + mode,
                        lambda: work(self, apply),
                    )

                d.set_extra_child(
                    btn(
                        "Permissions",
                        lambda: self.prompt(
                            "Unix mode", f"{s.st_mode&511:03o}", change
                        ),
                    )
                )

        work(self, p.lstat, show)

    def checksum(self):
        p = local(self.one())
        work(
            self,
            lambda: storage.digest(p),
            lambda result: choose(self, "SHA256", p.name).set_extra_child(
                Gtk.Entry(text=result, editable=False)
            ),
        )

    def tag(self):
        files = self.selection()

        def update(tag):
            for f in files:
                self.tags[f.get_uri()] = tag
            save(tags=self.tags)
            self.active.reload()

        self.prompt("Label or tag", "", update)

    def favorite(self):
        uris = read_config().get("favorites", [])
        uri = self.active.folder.get_uri()
        if uri in uris:
            uris.remove(uri)
        else:
            uris.append(uri)
        save(favorites=uris)
        self.sidebar()

    def archive(self, extract):
        paths = [str(local(f)) for f in self.selection()]
        subprocess.Popen(["file-roller", "--extract" if extract else "--add", *paths])

    def analysis(self, dup):
        folder = local(self.active.folder)

        def show(results):
            body = box(vertical=True)
            if dup:
                for paths in results[:40]:
                    body.append(
                        label("\n".join(map(str, paths)), wrap=True, selectable=True)
                    )
            else:
                for name, length in results:
                    body.append(label(name + "   " + size(length)))
                    body.append(Gtk.LevelBar(value=length / max(1, results[0][1])))
            area = scroll(body)
            area.set_min_content_height(320)
            choose(
                self,
                "Duplicate groups" if dup else "Storage usage",
                "Up to 40 results · readable files only" if results else "No results",
            ).set_extra_child(area)

        work(self, lambda: storage.analyze(folder, dup), show)

    def terminal(self):
        if getattr(self, "term", None):
            self.term.set_visible(not self.term.get_visible())
            return
        gi.require_version("Vte", "3.91")
        from gi.repository import Vte

        folder = str(local(self.active.folder))
        t = Vte.Terminal()
        t.set_size(60, 10)
        t.spawn_async(
            0,
            folder,
            ["/bin/bash"],
            None,
            GLib.SpawnFlags.DEFAULT,
            None,
            None,
            -1,
            None,
            None,
            None,
        )
        self.term = t
        self.content.append(t)

        def ended(*_):
            self.content.remove(t)
            self.term = None

        t.connect("child-exited", ended)

    def peek(self):
        p = local(self.one())

        def inspect():
            s = p.lstat()
            summary = (
                f"{p.name}    ·    {size(s.st_size)}    ·    {stat.filemode(s.st_mode)}"
            )
            if not stat.S_ISREG(s.st_mode):
                return summary, "metadata", None
            with storage.regular(p) as stream:
                data = stream.read(65536)
            kind = Gio.content_type_guess(None, data)[0]
            if (
                kind in ("image/png", "image/jpeg", "image/webp", "image/gif")
                and s.st_size <= 16 * 1024**2
            ):
                from gi.repository import GdkPixbuf

                return (
                    summary,
                    "image",
                    GdkPixbuf.Pixbuf.new_from_file_at_scale(str(p), 540, 400, True),
                )
            if kind == "application/pdf":
                data = subprocess.check_output(
                    ["pdftotext", "-f", "1", "-l", "1", str(p), "-"], timeout=5
                )[:65536]
            elif kind.startswith(("audio/", "video/")):
                return summary, "media", str(p)
            elif kind == "application/zip" and s.st_size < 16 * 1024**2:
                import zipfile

                with zipfile.ZipFile(p) as archive:
                    return summary, "text", "\n".join(archive.namelist()[:150])[:65536]
            elif b"\x00" in data:
                return summary, "metadata", None
            return summary, "text", data.decode("utf8", "replace")

        def display(result):
            summary, kind, data = result
            d = choose(self, "ALPHA Peek", summary)
            if kind == "image":
                d.set_extra_child(Gtk.Picture.new_for_pixbuf(data))
            elif kind == "media":
                video = Gtk.Video.new_for_filename(data)
                video.set_autoplay(False)
                video.set_size_request(440, 260)
                d.set_extra_child(video)
            elif kind == "text":
                area = scroll(
                    label(
                        data,
                        selectable=True,
                        wrap=True,
                        wrap_mode=Pango.WrapMode.WORD_CHAR,
                    )
                )
                area.set_min_content_width(430)
                area.set_min_content_height(280)
                d.set_extra_child(area)

        work(self, inspect, display)

    def shelf_window(self):
        if not self.shelf:
            self.shelf = Adw.Window(
                transient_for=self,
                hide_on_close=True,
                title="ALPHA Drop",
                default_width=380,
                default_height=320,
            )
            self.items = box(vertical=True, pad=10)
            content = box(
                Adw.HeaderBar(),
                label("Drop files here   ·   Drag out to copy", "heading"),
                scroll(self.items),
                vertical=True,
                pad=10,
            )
            self.shelf.set_content(content)
            drop(content, self.shelve)
        self.shelve(self.active.selected())
        self.shelf.present()

    def shelve(self, files):
        for f in files:
            row = box(
                Gtk.Image(icon_name="text-x-generic-symbolic"),
                label(
                    f.get_basename(), hexpand=True, ellipsize=Pango.EllipsizeMode.MIDDLE
                ),
            )
            row.append(
                btn(
                    "Remove from shelf",
                    lambda row=row: self.items.remove(row),
                    "window-close-symbolic",
                )
            )
            drag(row, lambda f=f: [f])
            self.items.append(row)


if __name__ == "__main__":
    start(Files)
