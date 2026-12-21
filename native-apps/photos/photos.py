"""ALPHA Photos, a GTK4 viewer and nondestructive local image editor."""
from concurrent.futures import ThreadPoolExecutor
from dataclasses import replace
from datetime import datetime
import os
from pathlib import Path
import sys
import tempfile

import cairo
import gi

gi.require_version("GdkPixbuf", "2.0")
from design import Adw, Gdk, Gio, GLib, Gtk, Window, box
from photo_image import Edit, EXPORT_FORMATS, FORMATS, PreviewCache, browse, save
from settings_backend import desktop_app, set_wallpaper

APP_ID = "org.alpha.Photos"
FILES_ID = "org.alpha.Files.Native.desktop"


def display_name(path):
    return os.fsencode(path).decode(errors="replace")


class PhotosWindow(Window):
    def __init__(self, app):
        super().__init__(app, "Photos", sidebar=False)
        self.set_default_size(950, 670)
        self.paths = []
        self.index = 0
        self.photo = None
        self.edit = self.exported = Edit()
        self.zoom = None
        self.selection = self.drag_start = None
        self.cropping = self.loading = self.writing = self.closed = False
        self.slideshow = 0
        self.generation = 0
        self.pending = None
        self.worker = ThreadPoolExecutor(max_workers=1, thread_name_prefix="photos")
        self.cache = PreviewCache()

        self.title = Adw.WindowTitle(title="ALPHA Photos")
        self.head.set_title_widget(self.title)
        self.picture = Gtk.Picture(can_shrink=True, content_fit=Gtk.ContentFit.CONTAIN,
                                   hexpand=True, vexpand=True)
        self.canvas = Gtk.Overlay(child=self.picture)
        self.crop_outline = Gtk.DrawingArea()
        self.crop_outline.set_draw_func(self.draw_crop)
        self.canvas.add_overlay(self.crop_outline)
        self.crop_outline.set_visible(False)
        drag = Gtk.GestureDrag(button=1)
        drag.connect("drag-begin", self.begin_crop)
        drag.connect("drag-update", self.update_crop)
        drag.connect("drag-end", self.update_crop)
        self.crop_outline.add_controller(drag)

        self.viewport = Gtk.ScrolledWindow(hexpand=True, vexpand=True, child=self.canvas)
        self.viewport.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.NEVER)
        self.status = Adw.StatusPage(icon_name="image-x-generic-symbolic", title="Open an Image",
                                     description="Choose a file or drop it here.")
        self.stack = Gtk.Stack()
        self.stack.add_named(self.status, "status")
        self.stack.add_named(self.viewport, "image")
        self.toasts = Adw.ToastOverlay()

        actions = (
            ("open", self.choose_images, ["<Primary>o"]),
            ("folder", lambda: self.choose_images(folder=True), ["<Primary><Shift>o"]),
            ("previous", lambda: self.step(-1), ["Left", "Page_Up"]),
            ("next", lambda: self.step(1), ["Right", "Page_Down"]),
            ("zoom-out", lambda: self.change_zoom(0.8), ["<Primary>minus"]),
            ("zoom-in", lambda: self.change_zoom(1.25), ["<Primary>plus", "<Primary>equal"]),
            ("fit", self.fit, ["<Primary>0"]),
            ("rotate", self.rotate, ["<Primary>r"]),
            ("crop", self.start_crop, []),
            ("crop-apply", self.apply_crop, []),
            ("info", self.show_info, ["<Primary>i"]),
            ("reset", self.reset, []),
            ("save", self.save_as, ["<Primary><Shift>s"]),
            ("overwrite", self.confirm_overwrite, []),
            ("wallpaper", lambda: self.write("wallpaper"), []),
            ("reveal", self.reveal, []),
            ("fullscreen", self.toggle_fullscreen, ["F11"]),
            ("slideshow", self.toggle_slideshow, ["F5"]),
            ("escape", self.escape, ["Escape"]),
        )
        for name, callback, shortcuts in actions:
            action = Gio.SimpleAction.new(name, None)
            action.connect("activate", lambda *_, run=callback: run())
            self.add_action(action)
            app.set_accels_for_action("win." + name, shortcuts)

        self.head.pack_start(self.button("open", "Open Image", "document-open-symbolic"))
        self.slideshow_menu = Gio.Menu()
        view_menu = Gio.Menu()
        view_menu.append("Open Folder…", "win.folder")
        view_menu.append("Image Information", "win.info")
        view_menu.append("Show in ALPHA Files", "win.reveal")
        self.slideshow_menu.append("Start Slideshow", "win.slideshow")
        self.slideshow_menu.append("Fullscreen", "win.fullscreen")
        file_menu = Gio.Menu()
        file_menu.append("Save as New File…", "win.save")
        file_menu.append("Overwrite Original…", "win.overwrite")
        file_menu.append("Set as Wallpaper", "win.wallpaper")
        menu = Gio.Menu()
        for section in (view_menu, self.slideshow_menu, file_menu):
            menu.append_section(None, section)
        self.head.pack_end(Gtk.MenuButton(icon_name="open-menu-symbolic", menu_model=menu,
                                          tooltip_text="Photo Actions"))
        self.heading_position = Gtk.Label()
        navigation = box(self.button("previous", "Previous Image", "go-previous-symbolic"),
                         self.heading_position,
                         self.button("next", "Next Image", "go-next-symbolic"))
        zoom = box(self.button("zoom-out", "Zoom Out", "zoom-out-symbolic"),
                   self.button("fit", "Fit Image", "zoom-fit-best-symbolic"),
                   self.button("zoom-in", "Zoom In", "zoom-in-symbolic"), gap=2)
        self.adjustments = Gtk.MenuButton(icon_name="preferences-color-symbolic",
                                          tooltip_text="Image Adjustments")
        adjustment_view = Gtk.Popover()
        controls = box(vertical=True, pad=12, width_request=220)
        self.brightness = self.slider(controls, "Brightness")
        self.contrast = self.slider(controls, "Contrast")
        controls.append(self.button("reset", "Reset All Edits"))
        adjustment_view.set_child(controls)
        self.adjustments.set_popover(adjustment_view)
        editing = box(self.button("rotate", "Rotate Clockwise", "object-rotate-right-symbolic"),
                      self.button("crop", "Crop", "image-crop-symbolic"), self.adjustments, gap=2)
        self.bottom = Gtk.CenterBox(start_widget=navigation, end_widget=editing, center_widget=zoom)
        self.main.add_bottom_bar(self.bottom)

        self.crop_bar = Adw.Banner(title="Drag over the image to select a crop", revealed=False)
        self.crop_bar.set_button_label("Cancel")
        self.crop_bar.connect("button-clicked", lambda *_: self.cancel_crop())
        self.crop_apply = self.button("crop-apply", "Apply Crop")
        self.crop_apply.add_css_class("suggested-action")
        crop_tools = box(self.crop_bar, self.crop_apply, gap=6)
        self.crop_bar.set_hexpand(True)
        self.crop_apply.set_visible(False)
        self.fullscreen_bar = box(self.button("previous", "Previous Image", "go-previous-symbolic"),
                                  self.button("next", "Next Image", "go-next-symbolic"),
                                  self.button("fullscreen", "Exit Fullscreen", "view-restore-symbolic"),
                                  halign=Gtk.Align.END, valign=Gtk.Align.START, pad=8)
        self.fullscreen_bar.add_css_class("osd")
        body = Gtk.Overlay(child=box(crop_tools, self.stack, vertical=True, gap=0))
        body.add_overlay(self.fullscreen_bar)
        self.fullscreen_bar.set_visible(False)
        self.toasts.set_child(body)
        self.main.set_content(self.toasts)
        self.connect("notify::fullscreened", self.fullscreen_changed)
        self.connect("close-request", self.close_requested)
        drop = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
        drop.connect("drop", self.drop_files)
        self.add_controller(drop)
        self.update_actions()

    def button(self, name, title, icon=None):
        button = Gtk.Button(tooltip_text=title, action_name="win." + name)
        button.update_property([Gtk.AccessibleProperty.LABEL], [title])
        if icon:
            button.set_icon_name(icon)
        else:
            button.set_label(title)
        return button

    def slider(self, controls, title):
        adjustment = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, -80, 80, 1)
        adjustment.set_draw_value(True)
        adjustment.set_digits(0)
        adjustment.set_value_pos(Gtk.PositionType.RIGHT)
        adjustment.update_property([Gtk.AccessibleProperty.LABEL], [title])
        adjustment.connect("value-changed", self.adjust)
        controls.append(Gtk.Label(label=title, xalign=0))
        controls.append(adjustment)
        return adjustment

    @property
    def path(self):
        return self.paths[self.index] if self.paths else None

    @property
    def dirty(self):
        return self.edit not in (Edit(), self.exported)

    def update_actions(self):
        idle = not self.writing
        photo = self.photo is not None and idle and not self.cropping
        ready = photo and not self.loading
        for name, enabled in {
            "open": idle, "folder": idle, "previous": idle and self.index > 0 and not self.cropping,
            "next": idle and self.index + 1 < len(self.paths) and not self.cropping,
            "zoom-out": ready, "zoom-in": ready, "fit": ready, "rotate": ready,
            "crop": ready and not self.is_fullscreen(), "crop-apply": self.selection is not None,
            "info": photo, "reset": photo and self.edit != Edit(), "save": ready,
            "overwrite": ready and self.edit != Edit() and self.photo.can_overwrite
                         and EXPORT_FORMATS.get(self.path.suffix.lower()) == self.photo.format
                         and not self.path.is_symlink(),
            "wallpaper": ready, "reveal": self.path is not None and idle,
            "fullscreen": idle and not self.cropping, "slideshow": idle and len(self.paths) > 1
                           and not self.cropping,
        }.items():
            self.lookup_action(name).set_enabled(enabled)
        self.adjustments.set_sensitive(photo)
        self.heading_position.set_label(f"{self.index + 1} / {len(self.paths)}" if self.paths else "–")

    def message(self, title):
        toast = Adw.Toast.new(title)
        toast.set_use_markup(False)
        self.toasts.add_toast(toast)

    def submit(self, function, done, failed):
        self.generation += 1
        generation = self.generation
        if self.pending is not None:
            self.pending.cancel()
        self.pending = self.worker.submit(function)

        def completed(future):
            if not future.cancelled():
                GLib.idle_add(deliver, future)

        def deliver(future):
            if self.closed or generation != self.generation:
                return GLib.SOURCE_REMOVE
            self.pending = None
            try:
                result = future.result()
            except Exception as error:
                failed(error)
            else:
                done(result)
            return GLib.SOURCE_REMOVE

        self.pending.add_done_callback(completed)

    def discard(self, action):
        if not self.dirty:
            action()
            return
        dialog = Adw.MessageDialog(transient_for=self, heading="Discard Unsaved Edits?",
                                   body="Save a new file first to keep these edits.")
        dialog.add_response("cancel", "Keep Editing")
        dialog.add_response("discard", "Discard")
        dialog.set_response_appearance("discard", Adw.ResponseAppearance.DESTRUCTIVE)
        dialog.set_default_response("cancel")
        dialog.set_close_response("cancel")
        dialog.connect("response::discard", lambda *_: action())
        dialog.present()

    def choose_images(self, folder=False):
        dialog = Gtk.FileDialog(title="Open Folder" if folder else "Open Images")
        if self.path:
            dialog.set_initial_folder(Gio.File.new_for_path(str(self.path.parent)))
        if folder:
            dialog.select_folder(self, None, self.chosen, True)
        else:
            types = Gtk.FileFilter(name="Images")
            for extension in FORMATS:
                types.add_suffix(extension[1:])
            filters = Gio.ListStore.new(Gtk.FileFilter)
            filters.append(types)
            dialog.set_filters(filters)
            dialog.open_multiple(self, None, self.chosen, False)

    def chosen(self, dialog, result, folder):
        try:
            files = [dialog.select_folder_finish(result)] if folder else dialog.open_multiple_finish(result)
        except GLib.Error as error:
            if not error.matches(Gtk.dialog_error_quark(), Gtk.DialogError.DISMISSED):
                self.message(error.message)
            return
        self.open_files(files)

    def drop_files(self, _drop, files, _x, _y):
        return self.open_files(files.get_files())

    def open_files(self, files):
        if self.writing:
            return False
        paths = [file.get_path() for file in files]
        if not paths or any(path is None for path in paths):
            self.message("Choose local images or a locally mounted folder.")
            return False
        self.discard(lambda: self.load_collection([Path(path) for path in paths]))
        return True

    def load_collection(self, paths):
        self.stop_slideshow()
        self.paths, self.index = [], 0
        self.clear_image()
        self.show_status("Opening Images…")

        def opened(collection):
            self.paths, self.index = collection
            self.load_image()

        self.submit(lambda: browse(paths), opened,
                    lambda error: self.show_status("Could Not Open Folder", str(error)))

    def clear_image(self):
        self.photo = None
        self.edit = self.exported = Edit()
        self.sync_sliders()
        self.cancel_crop()
        self.fit()
        self.picture.set_paintable(None)

    def show_status(self, title, detail=""):
        self.stack.set_visible_child_name("status")
        self.status.set_title(title)
        self.status.set_description(GLib.markup_escape_text(detail))
        self.update_actions()

    def load_image(self):
        self.clear_image()
        self.title.set_title(display_name(self.path.name) if self.path else "ALPHA Photos")
        if not self.path:
            self.loading = False
            self.show_status("No Images Found", "Open a file or choose another folder.")
            return
        self.show_status("Loading Image…")
        self.picture.set_alternative_text(display_name(self.path.name))
        self.render()

    def render(self):
        path, edit, previous = self.path, self.edit, self.photo
        self.loading = True
        self.update_actions()

        def prepare():
            photo, base = self.cache.load(path)
            if previous and previous.version != photo.version:
                raise ValueError("The source changed on disk. Reopen it before editing.")
            image = edit.apply(base)
            return photo, image.size, image.mode, image.tobytes()

        def painted(result):
            self.loading = False
            self.photo, (width, height), mode, pixels = result
            color = Gdk.MemoryFormat.R8G8B8A8 if mode == "RGBA" else Gdk.MemoryFormat.R8G8B8
            texture = Gdk.MemoryTexture.new(width, height, color, GLib.Bytes.new(pixels),
                                            width * len(mode))
            self.picture.set_paintable(texture)
            self.stack.set_visible_child_name("image")
            self.update_actions()

        def failed(error):
            self.loading = False
            if self.photo:
                self.message(str(error))
                self.update_actions()
            else:
                self.show_status("Could Not Open Image", str(error))

        self.submit(prepare, painted, failed)

    def step(self, direction):
        target = self.index + direction
        if 0 <= target < len(self.paths):
            self.discard(lambda: self.move(target))

    def move(self, index):
        self.index = index
        self.load_image()

    def fit(self):
        self.zoom = None
        self.set_zoom_geometry(Gtk.Align.FILL, -1, -1, Gtk.PolicyType.NEVER)

    def change_zoom(self, factor):
        texture = self.picture.get_paintable()
        width, height = texture.get_width(), texture.get_height()
        fit_scale = min(self.viewport.get_width() / width, self.viewport.get_height() / height)
        if self.zoom is None and fit_scale <= 0:
            return
        current = self.zoom or fit_scale
        self.zoom = min(10240 / max(width, height), max(0.04, current * factor))
        self.set_zoom_geometry(Gtk.Align.CENTER, max(1, round(width * self.zoom)),
                               max(1, round(height * self.zoom)), Gtk.PolicyType.AUTOMATIC)

    def set_zoom_geometry(self, align, width, height, policy):
        self.canvas.set_halign(align)
        self.canvas.set_valign(align)
        self.canvas.set_size_request(width, height)
        self.viewport.set_policy(policy, policy)

    def rotate(self):
        self.stop_slideshow()
        self.fit()
        self.edit = replace(self.edit, turns=(self.edit.turns + 1) % 4)
        self.render()

    def sync_sliders(self):
        self.brightness.handler_block_by_func(self.adjust)
        self.contrast.handler_block_by_func(self.adjust)
        self.brightness.set_value(self.edit.brightness)
        self.contrast.set_value(self.edit.contrast)
        self.brightness.handler_unblock_by_func(self.adjust)
        self.contrast.handler_unblock_by_func(self.adjust)

    def adjust(self, _slider):
        if self.photo and not self.writing:
            self.stop_slideshow()
            self.edit = replace(self.edit, brightness=int(self.brightness.get_value()),
                                contrast=int(self.contrast.get_value()))
            self.render()

    def reset(self):
        self.edit = Edit()
        self.sync_sliders()
        self.fit()
        self.render()

    def start_crop(self):
        self.stop_slideshow()
        self.fit()
        self.cropping = True
        self.crop_outline.set_visible(True)
        self.crop_bar.set_revealed(True)
        self.crop_apply.set_visible(True)
        self.update_actions()

    def cancel_crop(self):
        self.cropping = False
        self.selection = self.drag_start = None
        self.crop_outline.set_visible(False)
        self.crop_bar.set_revealed(False)
        self.crop_apply.set_visible(False)
        self.update_actions()

    def image_bounds(self, width, height):
        texture = self.picture.get_paintable()
        scale = min(width / texture.get_width(), height / texture.get_height())
        drawn_width, drawn_height = texture.get_width() * scale, texture.get_height() * scale
        return (width - drawn_width) / 2, (height - drawn_height) / 2, drawn_width, drawn_height

    def begin_crop(self, _gesture, x, y):
        self.drag_start = (x, y)
        self.selection = None
        self.crop_outline.queue_draw()
        self.update_actions()

    def update_crop(self, _gesture, dx, dy):
        if self.drag_start is None:
            return
        offset_x, offset_y, width, height = self.image_bounds(self.crop_outline.get_width(),
                                                             self.crop_outline.get_height())
        if min(width, height) < 1:
            return
        x, y = self.drag_start
        def unit(value):
            return max(0, min(1, value))
        left, right = sorted((unit((x - offset_x) / width), unit((x + dx - offset_x) / width)))
        top, bottom = sorted((unit((y - offset_y) / height), unit((y + dy - offset_y) / height)))
        bounds = (left, top, right, bottom)
        if (right - left) * width >= 2 and (bottom - top) * height >= 2 and all(
                self.edit.crop(bounds).size(self.photo.size)):
            self.selection = bounds
        else:
            self.selection = None
        self.crop_outline.queue_draw()
        self.update_actions()

    def draw_crop(self, _area, context, width, height):
        if self.selection is None:
            return
        x, y, image_width, image_height = self.image_bounds(width, height)
        left, top, right, bottom = self.selection
        context.rectangle(x, y, image_width, image_height)
        context.rectangle(x + left * image_width, y + top * image_height,
                          (right - left) * image_width, (bottom - top) * image_height)
        context.set_fill_rule(cairo.FillRule.EVEN_ODD)
        context.set_source_rgba(0, 0, 0, 0.55)
        context.fill()
        context.rectangle(x + left * image_width, y + top * image_height,
                          (right - left) * image_width, (bottom - top) * image_height)
        context.set_source_rgb(1, 1, 1)
        context.set_line_width(1.5)
        context.stroke()

    def apply_crop(self):
        self.edit = self.edit.crop(self.selection)
        self.cancel_crop()
        self.render()

    def show_info(self):
        width, height = self.photo.size
        edited = self.edit.size(self.photo.size)
        size = GLib.format_size(self.photo.version[2])
        modified = datetime.fromtimestamp(self.photo.version[3] / 1e9).strftime("%x %X")
        dimensions = f"{width} × {height} pixels"
        if edited != self.photo.size:
            dimensions += f"\nEdited to {edited[0]} × {edited[1]} pixels"
        frames = "\nShowing the first frame or page" if self.photo.frames > 1 else ""
        dialog = Adw.MessageDialog(transient_for=self, heading=display_name(self.path.name),
                                   body=f"{self.photo.format} · {size}\n{dimensions}{frames}\n"
                                        f"Modified {modified}\n\n{display_name(self.path)}")
        dialog.add_response("close", "Close")
        dialog.set_close_response("close")
        dialog.present()

    def save_as(self):
        dialog = Gtk.FileDialog(title="Save as New File", accept_label="Save New File",
                                initial_name=display_name(self.path.stem) + "-edited.png",
                                initial_folder=Gio.File.new_for_path(str(self.path.parent)))
        dialog.save(self, None, self.destination_chosen, (self.path, self.photo, self.edit))

    def destination_chosen(self, dialog, result, snapshot):
        try:
            path = dialog.save_finish(result).get_path()
        except GLib.Error as error:
            if not error.matches(Gtk.dialog_error_quark(), Gtk.DialogError.DISMISSED):
                self.message(error.message)
            return
        if path is None:
            self.message("Choose a local destination.")
        elif not self.writing:
            self.write("new", Path(path), snapshot)

    def confirm_overwrite(self):
        snapshot = self.path, self.photo, self.edit
        dialog = Adw.MessageDialog(transient_for=self, heading="Overwrite Original?",
                                   body=f"Replace {display_name(self.path.name)} with the edited image?")
        dialog.add_response("cancel", "Cancel")
        dialog.add_response("overwrite", "Overwrite Original")
        dialog.set_response_appearance("overwrite", Adw.ResponseAppearance.DESTRUCTIVE)
        dialog.set_close_response("cancel")
        dialog.set_default_response("cancel")
        dialog.connect("response::overwrite", lambda *_: self.write("overwrite", snapshot[0], snapshot))
        dialog.present()

    def write(self, kind, destination=None, snapshot=None):
        if self.writing:
            return
        source, photo, edit = snapshot or (self.path, self.photo, self.edit)
        self.writing = True
        self.loading = False
        self.title.set_subtitle("Setting Wallpaper…" if kind == "wallpaper" else "Saving Image…")
        self.stop_slideshow()
        self.update_actions()

        def perform():
            if kind == "wallpaper":
                with tempfile.TemporaryDirectory(prefix="alpha-wallpaper-") as temp:
                    path = Path(temp) / "photo.jpg"
                    save(source, path, photo, edit)
                    set_wallpaper(path)
            else:
                save(source, destination, photo, edit, overwrite=kind == "overwrite")

        def done(_result):
            self.writing = False
            self.title.set_subtitle("")
            if kind == "overwrite" and source == self.path:
                self.load_image()
            elif kind == "new" and source == self.path:
                self.exported = edit
            self.update_actions()
            self.message({"new": "Saved a new image", "overwrite": "Original updated",
                          "wallpaper": "Wallpaper updated"}[kind])

        def failed(error):
            self.writing = False
            self.title.set_subtitle("")
            self.update_actions()
            self.message(str(error))

        self.submit(perform, done, failed)

    def reveal(self):
        files = desktop_app(FILES_ID)
        executable = GLib.find_program_in_path(files.get_executable()) if files else None
        if not executable:
            self.message("ALPHA Files is unavailable.")
            return
        try:
            Gio.Subprocess.new([executable, "--select", self.path.as_uri()], Gio.SubprocessFlags.NONE)
        except GLib.Error as error:
            self.message(error.message)

    def toggle_fullscreen(self):
        if self.is_fullscreen():
            self.stop_slideshow()
            self.unfullscreen()
        else:
            self.fullscreen()

    def fullscreen_changed(self, *_):
        fullscreen = self.is_fullscreen()
        self.main.set_reveal_top_bars(not fullscreen)
        self.main.set_reveal_bottom_bars(not fullscreen)
        self.fullscreen_bar.set_visible(fullscreen)
        if not fullscreen:
            self.stop_slideshow()
        self.update_actions()

    def toggle_slideshow(self):
        if self.slideshow:
            self.escape()
        else:
            self.discard(self.start_slideshow)

    def start_slideshow(self):
        if self.dirty:
            self.load_image()
        self.fullscreen()
        self.slideshow = GLib.timeout_add_seconds(4, self.advance_slideshow)
        self.slideshow_menu.remove(0)
        self.slideshow_menu.insert(0, "Stop Slideshow", "win.slideshow")
        self.update_actions()

    def advance_slideshow(self):
        if not self.loading:
            self.move((self.index + 1) % len(self.paths))
        return GLib.SOURCE_CONTINUE

    def stop_slideshow(self):
        if self.slideshow:
            GLib.source_remove(self.slideshow)
            self.slideshow = 0
            self.slideshow_menu.remove(0)
            self.slideshow_menu.insert(0, "Start Slideshow", "win.slideshow")
            self.update_actions()

    def escape(self):
        if self.cropping:
            self.cancel_crop()
        elif self.slideshow or self.is_fullscreen():
            self.stop_slideshow()
            self.unfullscreen()

    def shutdown(self):
        self.closed = True
        self.stop_slideshow()
        self.worker.shutdown(wait=False, cancel_futures=True)

    def close_requested(self, _window):
        if self.writing:
            self.message("Wait for the current save to finish.")
            return True
        if self.dirty:
            def close():
                self.shutdown()
                self.destroy()
            self.discard(close)
            return True
        self.shutdown()
        return False


def application():
    app = Adw.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_OPEN)

    def show(application, files=()):
        window = application.get_active_window()
        if not isinstance(window, PhotosWindow):
            window = PhotosWindow(application)
        window.present()
        if len(files):
            window.open_files(files)

    app.connect("activate", show)
    app.connect("open", lambda application, files, count, hint: show(application, files))
    return app


if __name__ == "__main__":
    raise SystemExit(application().run(sys.argv))
