"""Exercise the packaged Store window and its actual libflatpak transactions."""
from pathlib import Path
import os
import subprocess
import time

from store import Adw, Gio, GLib, Gtk, Job, Store

fixture = Path(os.environ["ALPHA_STORE_TEST_ROOT"])
app = Adw.Application(application_id="org.alpha.Store.Smoke", flags=Gio.ApplicationFlags.NON_UNIQUE)
assert app.register()
window = Store(app)
window.present()


def until(test):
    context = GLib.MainContext.default()
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        while context.pending():
            context.iteration(False)
        if test():
            return
        time.sleep(0.02)
    raise AssertionError([(job.title, job.state, job.message) for job in window.jobs])


def respond(response):
    dialog = next(item for item in Gtk.Window.list_toplevels() if isinstance(item, Adw.MessageDialog))
    dialog.response(response)


def labels(widget):
    if isinstance(widget, Gtk.Label):
        yield widget.get_text() or ""
    for child in widget:
        yield from labels(child)


until(lambda: not window.catalog_loading and not window.inventory_loading)
assert not window.catalog_errors, window.catalog_errors
assert not window.inventory_errors, window.inventory_errors
listing = next(app for app in window.apps if app.app_id == "org.alpha.StoreSmoke")
assert listing.categories == ("Utility",)
assert listing.description == "Metadata for the temporary Store test repository."
assert listing.screenshots == ("https://example.invalid/screenshot.png",)
assert window.backend.download_size(listing) > 0


def find(widget, cls):
    if isinstance(widget, cls):
        return widget
    for child in widget:
        if result := find(child, cls):
            return result
    return None


visible = lambda: window.content.get_visible_child()
search = find(visible(), Gtk.SearchEntry)
search.set_text("no such application")
until(lambda: "No matching applications" in list(labels(visible())))
search.set_text("Store Smoke Test")
until(lambda: "Store Smoke Test" in list(labels(visible())))
assert any("installation & removal" in text for text in labels(visible()))
categories = find(visible(), Gtk.DropDown)
categories.set_selected(4)  # Games
until(lambda: "No matching applications" in list(labels(visible())))
categories.set_selected(8)  # Utilities
until(lambda: "Store Smoke Test" in list(labels(visible())))
window.confirm_install(listing)
respond("ok")
install = window.active


def unexpected(*_):
    raise AssertionError("Cancelled queued operation started")


waiting = Job("Queued test operation", unexpected, frozenset({"cancel-test"}))
window.enqueue(waiting)
assert waiting.state == "Queued"
window.cancel_job(waiting)
until(lambda: install.state == "Completed" and not window.inventory_loading)
assert waiting.state == "Cancelled"
installed = next(item for item in window.inventory if item.ref == listing.ref)
window.navigate("Installed")
assert installed.name in labels(visible())

# Export a second commit to exercise detection and application of a real update.
(fixture / "app/files/new-version").write_text("Second test revision\n")
subprocess.run(["flatpak", "build-export", "--update-appstream", "--disable-sandbox",
                str(fixture / "repository"), str(fixture / "app"), "stable"], check=True)
window.navigate("Updates")
window.check_updates()
until(lambda: not window.updates_loading)
assert not window.update_errors, window.update_errors
assert installed.ref in [item.ref for item in window.updates], window.updates
window.confirm_update(installed)
respond("ok")
until(lambda: window.jobs[-1].state == "Completed" and not window.inventory_loading)
window.check_updates()
until(lambda: not window.updates_loading)
assert window.updates == [], window.updates

window.confirm_remove(installed)
respond("ok")
until(lambda: window.jobs[-1].state == "Completed" and not window.inventory_loading)
assert all(item.ref != installed.ref for item in window.inventory)
window.enqueue(Job("Remove unused test runtime", window.backend.prune, frozenset({"prune"})))
until(lambda: window.jobs[-1].state == "Completed" and not window.inventory_loading)
assert not window.inventory
window.navigate("Runtimes")
assert "Windows · Wine" in labels(visible())
assert "Android · Waydroid" in labels(visible())
window.close()
print("Packaged Store filtered AppStream metadata and installed, updated and removed a Flatpak and its unused runtime.")
