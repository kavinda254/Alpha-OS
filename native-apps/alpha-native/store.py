"""ALPHA Store, a GTK front end for Flatpak and the ALPHA Fusion runtimes."""
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
import os
import shutil
from urllib.request import urlopen

from design import Adw, Gdk, Gio, GLib, Gtk, Window, box, btn, choose, label, scroll
from gi.repository import GdkPixbuf

import fusion
from store_backend import FlatpakStore

CATEGORIES = (
    ("All Categories", ""), ("Graphics", "Graphics"), ("Music and Video", "AudioVideo"),
    ("Productivity", "Office"), ("Games", "Game"), ("Development", "Development"),
    ("Education", "Education"), ("Internet", "Network"), ("Utilities", "Utility"),
    ("Science", "Science"), ("System", "System"),
)
FEATURED = ("org.gimp.GIMP", "org.inkscape.Inkscape", "org.libreoffice.LibreOffice",
            "org.videolan.VLC", "org.kde.krita", "org.mozilla.firefox")
PAGE_SIZE = 36


@dataclass
class Job:
    title: str
    run: object
    keys: frozenset
    cancel_running: bool = True
    cancellable: Gio.Cancellable = field(default_factory=Gio.Cancellable)
    state: str = "Queued"
    message: str = ""
    fraction: float | None = None
    widgets: tuple = ()


def screenshot(url):
    with urlopen(url, timeout=12) as source:
        if not source.geturl().startswith("https://"):
            raise ValueError("The screenshot server redirected to an unsupported URL.")
        limit = 4 * 1024 * 1024
        data = source.read(limit + 1)
    if len(data) > limit:
        raise ValueError("The screenshot is too large.")
    loader = GdkPixbuf.PixbufLoader()

    def constrain(decoder, width, height):
        scale = min(1, 800 / max(width, height))
        if scale < 1:
            decoder.set_size(max(1, int(width * scale)), max(1, int(height * scale)))

    loader.connect("size-prepared", constrain)
    loader.write(data)
    loader.close()
    return loader.get_pixbuf()


class Store(Window):
    def __init__(self, app, backend=None):
        super().__init__(app, "Store")
        self.backend = backend or FlatpakStore()
        self.workers = ThreadPoolExecutor(max_workers=3, thread_name_prefix="alpha-store")
        self.read_cancel = Gio.Cancellable()
        self.closed = False
        self.connect("close-request", self.closing)
        self.toasts = Adw.ToastOverlay()
        self.main.set_content(self.toasts)
        self.head.pack_end(btn("Open local installer in ALPHA Fusion", self.open_fusion, "folder-open-symbolic"))
        self.content = Gtk.Stack()
        self.toasts.set_child(self.content)
        self.builders = {
            "Discover": self.discover, "Installed": self.installed_page, "Updates": self.updates_page,
            "Downloads": self.downloads_page, "Runtimes": self.runtimes_page,
        }
        for name, icon in zip(self.builders, ("system-search", "computer", "software-update-available",
                                             "folder-download", "applications-system")):
            self.nav(name, icon + "-symbolic", lambda name=name: self.navigate(name))
        self.page = "Discover"
        self.detail_app = None
        self.query = ""
        self.category = 0
        self.limit = PAGE_SIZE
        self.apps = ()
        self.remotes = ()
        self.catalog_loading = False
        self.catalog_errors = []
        self.catalog_listing = None
        self.refresh_repos = None
        self.inventory = None
        self.inventory_loading = False
        self.inventory_errors = []
        self.inventory_pending = False
        self.updates = None
        self.update_errors = []
        self.updates_loading = False
        self.update_generation = 0
        self.android = None
        self.android_error = ""
        self.android_loading = False
        self.jobs = []
        self.active = None
        self.image = None
        self.detail_cancel = None
        self.detail_actions = None
        self.side.get_first_child().set_active(True)
        self.load_catalog()
        self.load_inventory()

    def closing(self, *_):
        if self.active or any(job.state == "Queued" for job in self.jobs):
            self.navigate("Downloads")
            self.toast("Wait for the queue or cancel its downloads before closing.")
            return True
        self.closed = True
        self.read_cancel.cancel()
        self.cancel_details()
        self.workers.shutdown(wait=False, cancel_futures=True)
        return False

    def submit(self, fn, complete):
        future = self.workers.submit(fn)

        def deliver():
            if not self.closed:
                try:
                    result = future.result()
                except Exception as error:
                    complete(None, getattr(error, "message", str(error)))
                else:
                    complete(result, None)
            return GLib.SOURCE_REMOVE

        future.add_done_callback(lambda _: GLib.idle_add(deliver))
        return future

    def toast(self, message):
        if message:
            self.toasts.add_toast(Adw.Toast.new(message))

    def navigate(self, page):
        self.cancel_details()
        self.detail_app = None
        self.detail_actions = None
        self.page = page
        for button, name in zip(self.side, self.builders):
            button.set_active(name == page)
        self.render()
        if page == "Runtimes" and self.android is None:
            self.load_android()

    def cancel_details(self):
        if self.detail_cancel:
            self.detail_cancel.cancel()
            self.detail_cancel = None
        if self.image:
            self.image.cancel()
            self.image = None

    def set_page(self, child):
        old = self.content.get_visible_child()
        self.content.add_child(child)
        self.content.set_visible_child(child)
        if old is not None:
            self.content.remove(old)

    def render(self):
        if self.detail_app is None:
            self.set_page(self.builders[self.page]())

    def redraw(self, *pages):
        if self.page in pages:
            self.render()

    def load_catalog(self, refresh=False):
        if self.catalog_loading:
            return
        self.catalog_loading = True
        self.update_discover()

        def done(result, error):
            self.catalog_loading = False
            if error:
                self.catalog_errors = [error]
            else:
                self.apps, self.remotes, self.catalog_errors = result
            self.update_discover()

        self.submit(lambda: self.backend.catalog(refresh, self.read_cancel), done)

    def load_inventory(self):
        if self.inventory_loading:
            self.inventory_pending = True
            return
        self.inventory_loading = True

        def done(result, error):
            self.inventory_loading = False
            if error:
                self.inventory_errors = [error]
            else:
                self.inventory, self.inventory_errors = result
            if self.inventory_pending:
                self.inventory_pending = False
                self.load_inventory()
            self.refresh_detail_actions()
            self.redraw("Installed", "Runtimes")

        self.submit(lambda: self.backend.installed(cancellable=self.read_cancel), done)

    def check_updates(self):
        if self.updates_loading:
            return
        self.updates_loading = True
        generation = self.update_generation
        self.redraw("Updates")

        def done(result, error):
            self.updates_loading = False
            if generation == self.update_generation:
                if error:
                    self.update_errors = [error]
                else:
                    self.updates, self.update_errors = result
            self.redraw("Updates")

        self.submit(lambda: self.backend.installed(updates=True, cancellable=self.read_cancel), done)

    def discover(self):
        toolbar = box(pad=12)
        search = Gtk.SearchEntry(hexpand=True, placeholder_text="Search applications")
        search.set_text(self.query)
        category = Gtk.DropDown.new_from_strings([name for name, _ in CATEGORIES])
        category.set_selected(self.category)
        refresh = btn("Refresh repositories", lambda: self.load_catalog(True), "view-refresh-symbolic")
        refresh.set_sensitive(not self.catalog_loading)
        toolbar.append(search)
        toolbar.append(category)
        toolbar.append(refresh)
        listing = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18)
        self.catalog_listing = listing
        self.refresh_repos = refresh
        results = scroll(listing)

        def filter_apps(*_):
            self.query = search.get_text()
            self.category = category.get_selected()
            self.limit = PAGE_SIZE
            self.fill_catalog(listing)
            results.get_vadjustment().set_value(0)

        search.connect("search-changed", filter_apps)
        category.connect("notify::selected", filter_apps)
        self.fill_catalog(listing)
        return box(toolbar, results, vertical=True, gap=0)

    def update_discover(self):
        if self.page != "Discover" or self.detail_app is not None:
            return
        if self.catalog_listing is None:
            self.render()
        else:
            self.refresh_repos.set_sensitive(not self.catalog_loading)
            self.fill_catalog(self.catalog_listing)

    def fill_catalog(self, listing):
        while child := listing.get_first_child():
            listing.remove(child)
        for message in self.catalog_errors:
            listing.append(label(message, wrap=True, margin_start=14, margin_end=14))
        if not self.remotes:
            if self.catalog_loading:
                listing.append(label("Loading repositories…", margin_start=14))
            else:
                listing.append(btn("Enable Flathub…", self.offer_flathub))
            return
        if not any(name == "flathub" for _, name in self.remotes):
            listing.append(btn("Enable Flathub…", self.offer_flathub))
        category = CATEGORIES[self.category][1]
        words = self.query.casefold().split()
        eligible = [app for app in self.apps if (not category or category in app.categories)
                    and all(word in f"{app.name} {app.app_id} {app.summary}".casefold() for word in words)]
        eligible.sort(key=lambda app: (app.name.casefold(), app.scope != "user", app.remote, app.ref))
        if not words and not category:
            featured = {}
            for app in eligible:
                if app.app_id in FEATURED:
                    featured.setdefault(app.app_id, app)
            if featured:
                section = self.group("Featured Applications")
                for app_id in FEATURED:
                    if app_id in featured:
                        self.app_row(section, featured[app_id])
                listing.append(section)
        section = self.group("Applications")
        if not eligible:
            self.add_row(section, "Loading applications…" if self.catalog_loading else "No matching applications")
        for app in eligible[:self.limit]:
            self.app_row(section, app)
        if len(eligible) > self.limit:
            def more():
                self.limit += PAGE_SIZE
                self.fill_catalog(listing)
            self.add_row(section, f"{len(eligible)} matches", buttons=[("Show More", more)])
        listing.append(section)

    @staticmethod
    def group(title):
        return Adw.PreferencesGroup(title=title, margin_start=16, margin_end=16, margin_bottom=12)

    def add_row(self, group, title, subtitle="", buttons=()):
        row = Adw.ActionRow(use_markup=False)
        row.set_title(title)
        row.set_subtitle(subtitle)
        for text, callback in buttons:
            button = btn(text, callback)
            button.set_valign(Gtk.Align.CENTER)
            row.add_suffix(button)
            if len(buttons) == 1:
                row.set_activatable_widget(button)
        group.add(row)
        return row

    @staticmethod
    def source(app):
        return f"{app.remote or 'Local'} · {'For this user' if app.scope == 'user' else 'System-wide'}"

    def app_row(self, group, app):
        row = self.add_row(group, app.name, " · ".join(filter(None, (app.summary, self.source(app)))),
                           buttons=[("Details", lambda: self.show_app(app))])
        if app.icon:
            icon = Gtk.Image.new_from_gicon(Gio.FileIcon.new(Gio.File.new_for_path(str(app.icon))))
        else:
            icon = Gtk.Image.new_from_icon_name("application-x-executable-symbolic")
        icon.set_pixel_size(32)
        row.add_prefix(icon)

    def show_app(self, app):
        self.cancel_details()
        self.detail_app = app
        cancellable = Gio.Cancellable()
        self.detail_cancel = cancellable
        detail = box(vertical=True, gap=14, pad=18)
        detail.append(box(btn("Back to applications", lambda: self.navigate("Discover"), "go-previous-symbolic"),
                          label(app.name, "title-1", wrap=True)))
        detail.append(label(self.source(app) + " · " + app.ref.split("/")[-1], "dim-label", wrap=True))
        if app.summary:
            detail.append(label(app.summary, "title-3", wrap=True))
        size = label("Checking download size…", wrap=True)
        detail.append(size)
        self.detail_actions = box()
        self.refresh_detail_actions()
        detail.append(self.detail_actions)

        def loaded(value, error):
            if not cancellable.is_cancelled():
                size.set_text("Download size unavailable" if error or value is None
                              else f"{GLib.format_size(value)} download for the app. Runtimes may add to this.")

        self.submit(lambda: self.backend.download_size(app, cancellable), loaded)
        if app.screenshots:
            image = Gtk.Picture(can_shrink=True, content_fit=Gtk.ContentFit.CONTAIN, height_request=260)
            status = label("", "dim-label")
            index = 0

            def show(delta=0):
                nonlocal index
                index = (index + delta) % len(app.screenshots)
                if self.image:
                    self.image.cancel()
                image.set_paintable(None)
                status.set_text(f"Loading screenshot {index + 1} of {len(app.screenshots)}…")
                shown = index
                request = object()
                image.request = request

                def received(pixbuf, error):
                    if cancellable.is_cancelled() or image.request is not request:
                        return
                    if error:
                        status.set_text("Screenshot unavailable")
                    else:
                        image.set_paintable(Gdk.Texture.new_for_pixbuf(pixbuf))
                        status.set_text(f"Screenshot {shown + 1} of {len(app.screenshots)}")

                self.image = self.submit(lambda: screenshot(app.screenshots[shown]), received)

            detail.append(image)
            controls = box(status)
            if len(app.screenshots) > 1:
                controls.append(btn("Previous screenshot", lambda: show(-1), "go-previous-symbolic"))
                controls.append(btn("Next screenshot", lambda: show(1), "go-next-symbolic"))
            detail.append(controls)
            show()
        if app.description:
            detail.append(label(app.description, wrap=True, selectable=True))
        self.set_page(scroll(detail))

    def refresh_detail_actions(self):
        controls = self.detail_actions
        app = self.detail_app
        if controls is None:
            return
        while child := controls.get_first_child():
            controls.remove(child)
        installed = next((item for item in self.inventory or ()
                          if (item.scope, item.ref) == (app.scope, app.ref)), None)
        if installed:
            controls.append(btn("Open", lambda: self.open_installed(installed)))
            controls.append(btn("Remove…", lambda: self.confirm_remove(installed)))
        elif self.inventory is not None:
            controls.append(btn("Install…", lambda: self.confirm_install(app)))
        else:
            controls.append(label("Reading installed applications…" if self.inventory_loading
                                  else "Could not read installed applications.", wrap=True))

    def installed_page(self):
        section = self.group("Installed Flatpak Applications")
        self.add_row(section, "Refresh installed applications", buttons=[("Refresh", self.load_inventory)])
        for error in self.inventory_errors:
            self.add_row(section, error)
        apps = [item for item in self.inventory or () if item.is_app]
        if not apps:
            self.add_row(section, "Reading installed apps…" if self.inventory_loading else "No Flatpak apps installed")
        for item in apps:
            self.add_row(section, item.name, f"{item.version} · {self.source(item)} · {GLib.format_size(item.size)}",
                         buttons=[("Open", lambda item=item: self.open_installed(item)),
                                  ("Remove…", lambda item=item: self.confirm_remove(item))])
        self.add_row(section, "Local Linux, Windows or Android installer",
                     buttons=[("ALPHA Fusion", self.open_fusion)])
        return scroll(section)

    def updates_page(self):
        section = self.group("Flatpak Updates")
        self.add_row(section, "Checking for updates…" if self.updates_loading else "Check configured repositories",
                     buttons=[] if self.updates_loading else [("Check", self.check_updates)])
        for error in self.update_errors:
            self.add_row(section, error)
        if self.updates == []:
            self.add_row(section, "No updates available")
        for item in self.updates or ():
            self.add_row(section, item.name, self.source(item),
                         buttons=[("Update…", lambda item=item: self.confirm_update(item))])
        return scroll(section)

    def confirm_install(self, app):
        choose(self, f"Install {app.name}?", self.source(app),
               lambda: self.queue_transaction("install", app))

    def confirm_remove(self, item):
        choose(self, f"Remove {item.name}?", "The app will be uninstalled. Its saved data will be kept.",
               lambda: self.queue_transaction("remove", item))

    def confirm_update(self, item):
        choose(self, f"Update {item.name}?", self.source(item),
               lambda: self.queue_transaction("update", item))

    def queue_transaction(self, action, item):
        self.enqueue(Job(f"{action.title()} {item.name}",
                         lambda cancel, report: self.backend.transact(item.scope, action, [item], cancel, report),
                         frozenset({(item.scope, item.ref)})))

    def offer_flathub(self):
        choose(self, "Enable Flathub?", "Add the signed Flathub repository for this account.",
               lambda: self.enqueue(Job("Enable Flathub", self.backend.add_flathub,
                                        frozenset({"flathub"}), cancel_running=False)))

    def enqueue(self, job):
        if any(job.keys & previous.keys for previous in self.jobs
               if previous.state in ("Queued", "Running", "Cancelling")):
            self.toast("That operation is already in the queue.")
            return
        self.jobs.append(job)
        self.navigate("Downloads")
        self.start_job()

    def downloads_page(self):
        section = self.group("Download Queue")
        if not self.jobs:
            self.add_row(section, "No queued downloads")
        for job in self.jobs:
            row = self.add_row(section, job.title, job.message or job.state, buttons=[
                ("Cancel", lambda job=job: self.cancel_job(job))
            ] if job.state == "Queued" or (job.state == "Running" and job.cancel_running) else [])
            bar = Gtk.ProgressBar(width_request=125, valign=Gtk.Align.CENTER)
            row.add_suffix(bar)
            job.widgets = row, bar
            self.update_job(job)
        return scroll(section)

    def update_job(self, job):
        if not job.widgets:
            return
        row, bar = job.widgets
        row.set_subtitle(job.message or job.state)
        bar.set_visible(job.state in ("Running", "Cancelling"))
        if job.fraction is None:
            bar.pulse()
        else:
            bar.set_fraction(min(1, max(0, job.fraction)))

    def start_job(self):
        if self.active:
            return
        job = next((item for item in self.jobs if item.state == "Queued"), None)
        if job is None:
            return
        self.active = job
        job.state = "Running"
        self.redraw("Downloads")

        def pulse():
            if self.active is not job:
                return GLib.SOURCE_REMOVE
            if job.fraction is None and self.page == "Downloads":
                self.update_job(job)
            return GLib.SOURCE_CONTINUE

        GLib.timeout_add(180, pulse)

        def progress(fraction, message):
            def update():
                if self.active is job and job.state == "Running":
                    job.fraction, job.message = fraction, message
                    self.update_job(job)
            GLib.idle_add(update)

        def done(_, error):
            job.state = "Cancelled" if error and job.cancellable.is_cancelled() else ("Failed" if error else "Completed")
            job.message = error or ""
            self.active = None
            self.update_generation += 1
            self.updates = None
            self.update_errors = []
            if "flathub" in job.keys and not error:
                self.load_catalog(True)
            if any(isinstance(key, tuple) and key[0] == "android" for key in job.keys):
                self.load_android()
            self.load_inventory()
            finished = [item for item in self.jobs if item.state not in ("Queued", "Running", "Cancelling")]
            if len(finished) > 25:
                self.jobs.remove(finished[0])
            self.redraw("Downloads", "Updates")
            self.start_job()

        self.submit(lambda: job.run(job.cancellable, progress), done)

    def cancel_job(self, job):
        if job.state == "Queued":
            job.state = "Cancelled"
        elif job.state == "Running" and job.cancel_running:
            job.state = "Cancelling"
            job.message = ""
            job.cancellable.cancel()
        self.redraw("Downloads")
        self.start_job()

    def start_process(self, argv, environment=None):
        try:
            # Use a subprocess instead of importing GTK3 Fusion into the GTK4 process.
            # Communicate asynchronously so child processes are reaped while Store runs.
            launcher = Gio.SubprocessLauncher.new(Gio.SubprocessFlags.NONE)
            for key, value in (environment or {}).items():
                launcher.setenv(key, value, True)
            proc = launcher.spawnv(argv)

            def exited(child, result):
                if self.closed:
                    return
                try:
                    child.wait_check_finish(result)
                except GLib.Error as error:
                    self.toast(error.message)
                self.load_inventory()
                if self.page == "Runtimes":
                    self.load_android()

            proc.wait_check_async(None, exited)
        except GLib.Error as error:
            self.toast(error.message)

    def open_fusion(self):
        self.start_process(["/usr/bin/python3", "-B", fusion.__file__])

    def open_installed(self, item):
        self.submit(lambda: self.backend.launch(item), lambda _value, error: self.toast(error))

    def load_android(self):
        if self.android_loading or not shutil.which("waydroid"):
            return
        self.android_loading = True
        self.redraw("Runtimes")

        def done(result, error):
            self.android_loading = False
            self.android = result
            self.android_error = error or ""
            self.redraw("Runtimes")

        self.submit(fusion.android_apps, done)

    def run_android(self, title, callback, key):
        def run(_cancel, report):
            report(None, title)
            callback()

        self.enqueue(Job(title, run, frozenset({("android", key)}), cancel_running=False))

    def runtimes_page(self):
        contents = box(vertical=True, gap=12, pad=10)
        flatpak = self.group("Flatpak Runtimes")
        self.add_row(flatpak, "Remove unused user runtimes", buttons=[
            ("Review…", lambda: choose(self, "Remove unused Flatpak runtimes?",
                                        "Flatpak identifies runtimes no installed application currently needs.",
                                        lambda: self.enqueue(Job("Remove unused runtimes", self.backend.prune,
                                                                 frozenset({"prune"})))))
        ])
        for item in self.inventory or ():
            if not item.is_app:
                self.add_row(flatpak, item.name, f"{item.version} · {self.source(item)} · {GLib.format_size(item.size)}")
        contents.append(flatpak)

        linux = self.group("Local Linux Applications")
        self.add_row(linux, "Debian packages, AppImages and Flatpak files",
                     buttons=[("ALPHA Fusion", self.open_fusion)])
        contents.append(linux)

        windows = self.group("Windows · Wine")
        wine = shutil.which("wine")
        try:
            prefixes = fusion.wine_prefixes() if wine else []
        except OSError as error:
            self.add_row(windows, str(error))
            prefixes = []
        self.add_row(windows, "Install or run a local EXE or MSI" if wine else "Wine is unavailable",
                     buttons=[("ALPHA Fusion", self.open_fusion)] if wine else [])
        if wine and not prefixes:
            self.add_row(windows, "No initialized Fusion Wine prefixes")
        for title, prefix in prefixes:
            self.add_row(windows, title, prefix.name, buttons=[
                ("Manage…", lambda prefix=prefix: self.manage_wine(prefix))
            ])
        contents.append(windows)

        android = self.group("Android · Waydroid")
        if shutil.which("waydroid"):
            self.add_row(android, "Start or initialize the Android session", buttons=[
                ("Start", lambda: self.run_android("Start Android", fusion.android_session, "session")),
                ("Refresh", self.load_android),
            ])
            self.add_row(android, "Install a local APK", buttons=[("ALPHA Fusion", self.open_fusion)])
            if self.android_error:
                self.add_row(android, self.android_error)
            if self.android_loading:
                self.add_row(android, "Reading the Android session…")
            if self.android:
                status, apps = self.android
                self.add_row(android, status, buttons=[
                    ("Stop", lambda: self.run_android("Stop Android",
                                                       lambda: fusion.runtime_command("waydroid", "session", "stop"),
                                                       "session"))
                ] if apps or any(line.split() == ["Session:", "RUNNING"] for line in status.splitlines()) else [])
                for app_id, name in apps:
                    self.add_android_row(android, app_id, name)
        else:
            self.add_row(android, "Waydroid is unavailable")
        contents.append(android)
        return scroll(contents)

    def manage_wine(self, prefix):
        try:
            args, environment = fusion.wine_management_command(prefix)
        except (OSError, ValueError) as error:
            self.toast(str(error))
        else:
            self.start_process(args, environment)

    def add_android_row(self, group, app_id, name):
        def remove():
            choose(self, f"Remove {name}?", "Waydroid may delete this application's data.",
                   lambda: self.run_android(f"Remove {name}", lambda: fusion.android_remove(app_id), app_id))

        self.add_row(group, name, app_id, buttons=[
            ("Open", lambda: self.start_process(["waydroid", "app", "launch", app_id])),
            ("Remove…", remove),
        ])


def main():
    if not os.geteuid():
        raise SystemExit("Run ALPHA Store as your desktop user.")
    app = Adw.Application(application_id="org.alpha.Store")

    def activate(application):
        window = application.get_active_window() or Store(application)
        window.present()

    app.connect("activate", activate)
    return app.run()


if __name__ == "__main__":
    raise SystemExit(main())
