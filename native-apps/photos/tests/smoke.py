"""Exercise the packaged Photos application under GTK with synthetic images."""
import os
from pathlib import Path
import time

from PIL import Image
from photos import Adw, Gio, GLib, Gtk, application
from settings_backend import BACKGROUND, settings


def until(message, condition):
    deadline = time.monotonic() + 8
    context = GLib.MainContext.default()
    while time.monotonic() < deadline:
        while context.pending():
            context.iteration(False)
        if condition():
            return
        time.sleep(0.01)
    raise AssertionError(message)


root = Path(os.environ["ALPHA_PHOTOS_TEST_ROOT"])
images = root / "images"
images.mkdir()
first, second, broken = (images / name for name in ("01 first.png", "02.jpg", "03.png"))
Image.new("RGBA", (180, 120), (120, 90, 70, 190)).save(first)
Image.new("RGB", (200, 100), "blue").save(second)
broken.write_bytes(b"incomplete image")
original = first.read_bytes()
app = application()
assert app.register()
app.activate()
win = app.get_active_window()
assert win.status.get_title() == "Open an Image"
desktop = next(item for item in Gio.AppInfo.get_all_for_type("image/png")
               if item.get_id() == "org.alpha.Photos.desktop")
assert desktop.launch([Gio.File.new_for_path(str(first))], None)
until("open from registered Files MIME handler", lambda: win.photo is not None)
assert win.path == first and win.paths == [first, second, broken]


def action(name):
    operation = win.lookup_action(name)
    assert operation.get_enabled(), name
    operation.activate(None)


def dialog():
    return next(item for item in Gtk.Window.get_toplevels()
                if isinstance(item, Adw.MessageDialog) and item.get_visible())


def respond(response):
    visible = dialog()
    visible.response(response)
    visible.destroy()


action("next")
until("next photo loaded", lambda: win.photo is not None and win.path == second)
action("next")
until("decode failure visible", lambda: win.status.get_title() == "Could Not Open Image")
action("previous")
until("recovered after decode failure", lambda: win.photo is not None and win.path == second)
action("previous")
until("back to first image", lambda: win.photo is not None and win.path == first)
action("info")
assert "180 × 120" in dialog().get_body()
respond("close")
until("allocated image viewport", lambda: win.viewport.get_width() > 10 and win.viewport.get_height() > 10)
action("zoom-in")
assert win.zoom is not None
zoomed = win.zoom
action("zoom-out")
assert win.zoom < zoomed
action("fit")
assert win.zoom is None
action("fullscreen")
until("fullscreen requested", win.is_fullscreen)
action("fullscreen")
until("fullscreen exited", lambda: not win.is_fullscreen())
action("slideshow")
until("slideshow advanced", lambda: win.photo is not None and win.path == second)
action("escape")
until("slideshow exited", lambda: not win.is_fullscreen() and not win.slideshow)
action("previous")
until("select original", lambda: win.photo is not None and win.path == first)
action("reveal")
until("Files received selected file", lambda: (root / "files-arguments").exists())
assert (root / "files-arguments").read_text().splitlines() == ["--select", first.as_uri()]

action("rotate")
until("rotated preview", lambda: not win.loading and win.picture.get_paintable().get_width() == 120)
action("crop")
until("allocated crop canvas", lambda: win.crop_outline.get_height() > 0)
x, y, width, height = win.image_bounds(win.crop_outline.get_width(), win.crop_outline.get_height())
win.begin_crop(None, x, y)
win.update_crop(None, width / 2, height / 2)
action("crop-apply")
until("crop applied", lambda: not win.loading)
assert win.edit.size(win.photo.size) == (60, 90)
win.brightness.set_value(20)
win.contrast.set_value(10)
until("adjusted preview", lambda: not win.loading)
action("next")
respond("cancel")
assert win.path == first and win.dirty

destination = images / "new.webp"
win.write("new", destination)
until("new file written", lambda: not win.writing)
assert first.read_bytes() == original and not win.dirty
with Image.open(destination) as saved:
    assert saved.size == (60, 90) and saved.mode == "RGBA"
action("wallpaper")
until("wallpaper saved", lambda: not win.writing)
background = settings(BACKGROUND)
uri = background.get_string("picture-uri")
assert background.get_string("picture-uri-dark") == uri
wallpaper = Path(Gio.File.new_for_uri(uri).get_path())
assert wallpaper.is_relative_to(Path(os.environ["XDG_DATA_HOME"]))
with Image.open(wallpaper) as saved:
    assert saved.size == (60, 90)
action("overwrite")
respond("cancel")
assert first.read_bytes() == original
action("overwrite")
respond("overwrite")
until("original overwritten and reopened",
      lambda: not win.writing and not win.loading and win.photo is not None)
assert first.read_bytes() != original and win.photo.size == (60, 90)
win.close()
until("window closed", lambda: win.closed)
print("ALPHA Photos GTK smoke passed")
