"""ALPHA Player using GTK, Libadwaita and GStreamer."""
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from design import Adw, Gdk, Gio, GLib, Gtk, Pango, Window, box, btn, label
from library import (Library, MAX_QUEUE, PLAYLIST_SUFFIXES, display, export_playlist,
                     load_playlist, local_file, media_version, subtitle_uri)
from mpris import Mpris, NO_TRACK, PATH, ROOT
from playback import MAX_RATE, MIN_RATE, Playback

APP_ID = "org.alpha.Player"
MIME_TYPES = ["audio/flac", "audio/mpeg", "audio/ogg", "audio/opus", "audio/wav", "audio/x-wav",
              "audio/mp4", "audio/webm", "video/mp4", "video/mpeg", "video/ogg", "video/webm",
              "video/x-matroska", "video/quicktime", "audio/x-mpegurl", "application/vnd.apple.mpegurl"]
PIP_TITLE = "ALPHA Player · Picture-in-Picture"


def clock(microseconds):
    minutes, seconds = divmod(max(0, microseconds) // 1_000_000, 60)
    return f"{minutes // 60}:{minutes % 60:02}:{seconds:02}" if minutes >= 60 else f"{minutes}:{seconds:02}"


class PlayerWindow(Window):
    def __init__(self, app, *, state_path=None, audio_sink=None):
        super().__init__(app, "Player")
        self.set_default_size(1050, 660)
        self.library = Library(state_path or Path(GLib.get_user_state_dir()) / "alpha/player.json")
        self.playback = Playback(self.playback_event, self.frame, audio_sink)
        self.version = None
        self.subtitle = None
        self.external_subtitle = False
        self.subtitle_cache = None
        self.software = False
        self.pip = self.pip_picture = self.pip_play = None
        self.seek_timer = 0
        self.checkpoint_elapsed = 0
        self.error = ""
        self.closed = False
        self.mpris = None

        self.title = Adw.WindowTitle(title="ALPHA Player")
        self.head.set_title_widget(self.title)
        self.side.append(box(self.action_button("append", "Add Media", "list-add-symbolic"),
                             self.action_button("up", "Move Selected Up", "go-up-symbolic"),
                             self.action_button("down", "Move Selected Down", "go-down-symbolic"),
                             self.action_button("remove", "Remove Selected", "list-remove-symbolic")))
        self.queue_list = Gtk.ListBox(selection_mode=Gtk.SelectionMode.SINGLE,
                                      activate_on_single_click=False)
        self.queue_list.add_css_class("boxed-list")
        self.queue_list.connect("row-activated", lambda _list, row: self.load(row.get_index()))
        self.queue_list.connect("row-selected", lambda *_: self.update_actions())
        self.side.append(self.queue_list)

        self.picture = Gtk.Picture(can_shrink=True, content_fit=Gtk.ContentFit.CONTAIN,
                                   hexpand=True, vexpand=True, alternative_text="Video")
        self.status = Adw.StatusPage(icon_name="multimedia-player-symbolic", title="Open Media",
                                     description="Choose a video, music file, or playlist.")
        self.stack = Gtk.Stack(hexpand=True, vexpand=True)
        self.stack.add_named(self.status, "status")
        self.stack.add_named(self.picture, "video")
        self.toast = Adw.ToastOverlay(child=self.stack)
        self.main.set_content(self.toast)

        self.time_label = label("0:00 / 0:00")
        self.progress = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 1, 0.1)
        self.progress.set_hexpand(True)
        self.progress.update_property([Gtk.AccessibleProperty.LABEL], ["Playback Position"])
        self.progress.connect("value-changed", self.queue_seek)
        self.play_button = self.action_button("play-pause", "Play or Pause", "media-playback-start-symbolic")
        self.volume = Gtk.VolumeButton(tooltip_text="Volume")
        self.volume.connect("value-changed", self.volume_changed)
        self.apply_volume()
        transport = box(
            self.action_button("previous", "Previous Track", "media-skip-backward-symbolic"),
            self.play_button,
            self.action_button("stop", "Stop", "media-playback-stop-symbolic"),
            self.action_button("next", "Next Track", "media-skip-forward-symbolic"),
            gap=2)
        view = box(self.volume, self.action_button("fullscreen", "Fullscreen", "view-fullscreen-symbolic"),
                   self.action_button("pip", "Picture-in-Picture", "view-restore-symbolic"), gap=2)
        footer = Gtk.CenterBox(start_widget=transport, end_widget=view)
        self.main.add_bottom_bar(box(box(self.progress, self.time_label), footer, vertical=True, pad=8, gap=3))

        self.head.pack_start(self.action_button("open", "Open Media", "document-open-symbolic"))
        self.subtitle_menu = Gio.Menu()
        self.speed_menu = Gio.Menu()
        for rate in (0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0):
            item = Gio.MenuItem.new(f"{rate:g}×", None)
            item.set_action_and_target_value("win.rate", GLib.Variant("d", rate))
            self.speed_menu.append_item(item)
        file_menu = Gio.Menu()
        for text, action in (("Add to Playlist…", "append"), ("Save Playlist…", "export"),
                             ("Media Information", "info"), ("Use Software Decoding", "software"),
                             ("Mute", "mute")):
            file_menu.append(text, "win." + action)
        menu = Gio.Menu()
        menu.append_section(None, file_menu)
        menu.append_submenu("Playback Speed", self.speed_menu)
        menu.append_submenu("Subtitles", self.subtitle_menu)
        self.head.pack_end(Gtk.MenuButton(icon_name="open-menu-symbolic", menu_model=menu,
                                          tooltip_text="Playback Options"))

        for name, callback, keys in (
            ("open", lambda: self.choose_files(False), ["<Primary>o"]),
            ("append", lambda: self.choose_files(True), ["<Primary><Shift>o"]),
            ("export", self.choose_export, ["<Primary><Shift>s"]),
            ("previous", lambda: self.advance(-1), ["<Primary>Left"]),
            ("next", lambda: self.advance(1), ["<Primary>Right"]),
            ("up", lambda: self.move_selected(-1), []),
            ("down", lambda: self.move_selected(1), []),
            ("remove", self.remove_selected, []),
            ("play-pause", self.toggle_play, ["space"]),
            ("stop", self.stop, []),
            ("back", lambda: self.relative_seek(-5_000_000), ["Left"]),
            ("forward", lambda: self.relative_seek(5_000_000), ["Right"]),
            ("fullscreen", self.toggle_fullscreen, ["F11"]),
            ("pip", self.toggle_pip, ["<Primary>p"]),
            ("mute", self.toggle_mute, ["m"]),
            ("info", self.show_info, ["<Primary>i"]),
            ("subtitle-file", self.choose_subtitle, []),
            ("escape", self.unfullscreen, ["Escape"]),
        ):
            action = Gio.SimpleAction.new(name, None)
            action.connect("activate", lambda *_, run=callback: run())
            self.add_action(action)
            app.set_accels_for_action("win." + name, keys)
        self.add_state_action("rate", "d", 1.0, self.set_rate)
        self.add_state_action("subtitle", "i", -2, self.set_subtitle)
        self.add_state_action("software", "b", False, self.set_software, parameter=False)

        drop = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
        drop.connect("drop", lambda _drop, files, _x, _y: self.open_files(files.get_files()))
        self.add_controller(drop)
        self.draw_queue(self.library.index)
        self.update_transport()
        self.timer = GLib.timeout_add(250, self.tick)
        self.connect("close-request", self.close_requested)
        connection = app.get_dbus_connection()
        if connection:
            self.mpris = Mpris(connection, self)
            self.mpris.publish()

    def add_state_action(self, name, signature, default, setter, *, parameter=True):
        kind = GLib.VariantType.new(signature) if parameter else None
        action = Gio.SimpleAction.new_stateful(name, kind, GLib.Variant(signature, default))
        action.connect("activate", lambda item, value: item.change_state(
            value if value is not None else GLib.Variant("b", not item.get_state().get_boolean())))
        action.connect("change-state", lambda item, value: setter(value.unpack()))
        self.add_action(action)

    def action_button(self, name, text, icon):
        button = Gtk.Button(action_name="win." + name, icon_name=icon, tooltip_text=text)
        button.update_property([Gtk.AccessibleProperty.LABEL], [text])
        return button

    @property
    def queue(self):
        return self.library.queue

    @property
    def index(self):
        return self.library.index

    @property
    def current(self):
        return self.queue[self.index] if 0 <= self.index < len(self.queue) else None

    @property
    def track_title(self):
        return self.playback.media.tags.get("title") or (display(self.current.name) if self.current else "")

    def notify(self, message):
        toast = Adw.Toast.new(message)
        toast.set_use_markup(False)
        self.toast.add_toast(toast)

    def persist(self):
        try:
            self.library.save()
        except OSError:
            # Playback still works with read-only or unavailable application state.
            pass

    def checkpoint(self, *, finished=False):
        media = self.playback.media
        if self.current and self.playback.ready and media.seekable and not self.playback.pending_seek:
            self.library.remember(self.current, self.version, 0 if finished else self.playback.position(),
                                  media.duration)
        self.persist()

    def draw_queue(self, selected):
        while child := self.queue_list.get_first_child():
            self.queue_list.remove(child)
        for index, path in enumerate(self.queue):
            name = label(display(path.name), ellipsize=Pango.EllipsizeMode.END, max_width_chars=22,
                         tooltip_text=display(path))
            row = Gtk.ListBoxRow(child=box(name, gap=0, pad=8))
            if index == self.index:
                name.add_css_class("heading")
            self.queue_list.append(row)
        if selected >= 0:
            self.queue_list.select_row(self.queue_list.get_row_at_index(selected))

    def choose_files(self, append):
        dialog = Gtk.FileDialog(title="Add to Playlist" if append else "Open Media")
        media = Gtk.FileFilter(name="Audio, Video and Playlists")
        for kind in MIME_TYPES:
            media.add_mime_type(kind)
        for suffix in PLAYLIST_SUFFIXES:
            media.add_suffix(suffix[1:])
        filters = Gio.ListStore.new(Gtk.FileFilter)
        filters.append(media)
        all_files = Gtk.FileFilter(name="All Files")
        all_files.add_pattern("*")
        filters.append(all_files)
        dialog.set_filters(filters)
        dialog.open_multiple(self, None, self.chosen_files, append)

    def chosen_files(self, dialog, result, append):
        try:
            self.open_files(dialog.open_multiple_finish(result), append)
        except GLib.Error as error:
            self.dialog_error(error)

    def dialog_error(self, error):
        if not error.matches(Gtk.dialog_error_quark(), Gtk.DialogError.DISMISSED):
            self.notify(error.message)

    def open_files(self, files, append=False):
        try:
            paths = []
            for file in files:
                path = local_file(file)
                paths.extend(load_playlist(path) if path.suffix.lower() in PLAYLIST_SUFFIXES else [path])
                if len(paths) + (len(self.queue) if append else 0) > MAX_QUEUE:
                    raise ValueError("The playlist can contain up to 1,000 tracks.")
            if not paths:
                raise ValueError("The playlist has no local media entries.")
        except (OSError, ValueError) as error:
            self.notify(str(error))
            return False
        if append and self.queue:
            self.queue.extend(paths)
            self.draw_queue(self.index)
            self.update_transport()
            self.persist()
        else:
            self.checkpoint()
            self.library.queue = paths
            self.load(0, remember=False)
        return True

    def choose_export(self):
        snapshot = list(self.queue)
        dialog = Gtk.FileDialog(title="Save Playlist", initial_name="ALPHA Playlist.m3u8")
        def chosen(picker, result):
            try:
                path = picker.save_finish(result).get_path()
                if path is None:
                    raise ValueError("Choose a local destination.")
                if Path(path).suffix.lower() not in PLAYLIST_SUFFIXES:
                    raise ValueError("Use an .m3u or .m3u8 filename.")
                export_playlist(Path(path), snapshot)
                self.notify("Playlist saved")
            except GLib.Error as error:
                self.dialog_error(error)
            except (OSError, ValueError) as error:
                self.notify(str(error))
        dialog.save(self, None, chosen)

    def selected(self):
        row = self.queue_list.get_selected_row()
        return row.get_index() if row else -1

    def move_selected(self, amount):
        index = self.selected()
        target = index + amount
        if not (0 <= index < len(self.queue) and 0 <= target < len(self.queue)):
            return
        self.queue[index], self.queue[target] = self.queue[target], self.queue[index]
        if self.index == index:
            self.library.index = target
        elif self.index == target:
            self.library.index = index
        self.draw_queue(target)
        self.update_transport()
        self.persist()

    def remove_selected(self):
        index = self.selected()
        if index < 0:
            return
        if index == self.index:
            self.checkpoint()
            playing = self.playback.desired
            self.halt()
            self.queue.pop(index)
            self.library.index = min(index, len(self.queue) - 1)
            if self.queue and playing:
                self.load(self.index, remember=False)
        else:
            self.queue.pop(index)
            if index < self.index:
                self.library.index -= 1
        self.draw_queue(self.index)
        self.update_transport()
        self.persist()

    def load(self, index, *, remember=True, playing=True):
        if remember:
            self.checkpoint()
        self.library.index = index
        self.error = ""
        self.version = media_version(self.current)
        candidate = self.current.with_suffix(".srt")
        self.subtitle = candidate if candidate != self.current and candidate.is_file() else None
        self.external_subtitle = False
        self.draw_queue(index)
        self.persist()
        if self.version is None:
            self.halt()
            self.error = "The media file is unavailable."
            self.update_transport()
            return
        start = self.library.position(self.current, self.version)
        self.start_transport(start, playing)

    def cancel_seek(self):
        if self.seek_timer:
            GLib.source_remove(self.seek_timer)
            self.seek_timer = 0

    def halt(self):
        self.cancel_seek()
        self.playback.halt()
        self.picture.set_paintable(None)
        if self.pip:
            self.close_pip()

    def start_transport(self, start, playing, track=None, *, force_software=False):
        self.cancel_seek()
        self.error = ""
        self.picture.set_paintable(None)
        if self.pip_picture:
            self.pip_picture.set_paintable(None)
        suburi = None
        if self.subtitle:
            try:
                if self.subtitle_cache is None:
                    self.subtitle_cache = TemporaryDirectory(prefix="alpha-player-subtitles-")
                staged = Path(self.subtitle_cache.name) / "track.srt"
                suburi = subtitle_uri(self.subtitle, staged)
            except OSError as error:
                self.notify(str(error))
        self.playback.open(self.current.as_uri(), subtitle=suburi,
                           position=start, playing=playing, software=self.software or force_software, track=track)
        self.lookup_action("subtitle").set_state(GLib.Variant("i", track if track is not None else -2))

    def stop(self):
        if self.playback.active and self.current:
            self.library.resume.pop(str(self.current), None)
            self.persist()
        self.halt()
        self.error = ""
        self.update_transport()

    def play(self, playing):
        if not playing:
            self.checkpoint()
            self.playback.play(False)
        elif self.current:
            if self.playback.active:
                self.playback.play(True)
            else:
                self.load(self.index, remember=False)
        self.update_transport()

    def toggle_play(self):
        self.play(not self.playback.desired)

    def advance(self, step):
        target = self.index + step
        if 0 <= target < len(self.queue):
            if self.playback.active:
                self.load(target, playing=self.playback.desired)
            else:
                self.library.index = target
                self.draw_queue(target)
                self.error = ""
                self.update_transport()
                self.persist()

    def relative_seek(self, amount):
        self.playback.seek(self.playback.position() + amount)

    def queue_seek(self, scale):
        self.cancel_seek()
        position = round(scale.get_value() * 1_000_000)
        def apply():
            self.seek_timer = 0
            self.playback.seek(position)
            return GLib.SOURCE_REMOVE
        self.seek_timer = GLib.timeout_add(120, apply)

    def set_rate(self, rate):
        if rate == 0:
            self.play(False)
            return True
        if not MIN_RATE <= rate <= MAX_RATE or not self.playback.seek(self.playback.position(), rate):
            return False
        self.lookup_action("rate").set_state(GLib.Variant("d", rate))
        self.update_transport()
        return True

    def volume_changed(self, _button, value):
        self.set_volume(value, unmute=True)

    def set_volume(self, value, *, unmute=False):
        self.library.volume = max(0.0, min(1.0, value))
        if unmute:
            self.library.muted = False
        self.apply_volume()
        self.persist()
        if self.mpris:
            self.mpris.publish()

    def apply_volume(self):
        self.playback.pipeline.set_property("volume", self.library.volume)
        self.playback.pipeline.set_property("mute", self.library.muted)
        if hasattr(self, "volume"):
            self.volume.handler_block_by_func(self.volume_changed)
            self.volume.set_value(0 if self.library.muted else self.library.volume)
            self.volume.handler_unblock_by_func(self.volume_changed)

    def toggle_mute(self):
        self.library.muted = not self.library.muted
        self.apply_volume()
        self.persist()
        if self.mpris:
            self.mpris.publish()

    def set_software(self, enabled):
        self.software = enabled
        self.lookup_action("software").set_state(GLib.Variant("b", enabled))
        if self.playback.active:
            self.restart_transport()

    def restart_transport(self, *, force_software=False):
        self.start_transport(self.playback.position() or self.playback.start_at or 0,
                             self.playback.desired, self.playback.subtitle_track, force_software=force_software)

    def set_subtitle(self, track):
        if not self.playback.active or track >= len(self.playback.subtitles()):
            return
        self.playback.set_subtitle(None if track == -2 else track)
        if track == -2 and self.playback.pipeline.get_property("n-text"):
            self.playback.pipeline.set_property("current-text", 0)
        self.lookup_action("subtitle").set_state(GLib.Variant("i", track))

    def choose_subtitle(self):
        dialog = Gtk.FileDialog(title="Open Subtitle File",
                                initial_folder=Gio.File.new_for_path(str(self.current.parent)))
        key = self.playback.key
        def chosen(picker, result):
            try:
                file = picker.open_finish(result)
                if key == self.playback.key and self.playback.active:
                    self.subtitle = local_file(file)
                    self.external_subtitle = True
                    self.playback.subtitle_track = None
                    self.restart_transport()
            except GLib.Error as error:
                self.dialog_error(error)
            except (OSError, ValueError) as error:
                self.notify(str(error))
        dialog.open(self, None, chosen)

    def show_info(self):
        media = self.playback.media
        tags = media.tags
        fields = [tags.get(name, "") for name in ("artist", "album", "container-format",
                                                  "video-codec", "audio-codec")]
        if media.decoder:
            fields.append(f"{'Hardware' if media.hardware else 'Software'} decoding · {media.decoder}")
        if media.duration:
            fields.append(clock(media.duration))
        fields.append(display(self.current))
        dialog = Adw.MessageDialog(transient_for=self, heading=self.track_title,
                                   body="\n".join(field for field in fields if field))
        dialog.add_response("close", "Close")
        dialog.set_close_response("close")
        dialog.present()

    def toggle_fullscreen(self):
        if self.is_fullscreen():
            self.unfullscreen()
        else:
            self.fullscreen()

    def toggle_pip(self):
        if self.pip:
            self.close_pip()
            return
        if self.is_fullscreen():
            self.unfullscreen()
        self.pip_picture = Gtk.Picture(can_shrink=True, content_fit=Gtk.ContentFit.CONTAIN,
                                       hexpand=True, vexpand=True, alternative_text="Video")
        self.pip_picture.set_paintable(self.picture.get_paintable())
        self.picture.set_paintable(None)
        self.pip_play = btn("Play or Pause", self.toggle_play, self.play_button.get_icon_name())
        header = Adw.HeaderBar(title_widget=label("Picture-in-Picture"))
        header.pack_start(self.pip_play)
        header.pack_end(btn("Return to ALPHA Player", self.close_pip, "go-previous-symbolic"))
        toolbar = Adw.ToolbarView(content=self.pip_picture)
        toolbar.add_top_bar(header)
        self.pip = Adw.ApplicationWindow(application=self.get_application(), title=PIP_TITLE,
                                         default_width=400, default_height=256, content=toolbar)
        self.pip.connect("close-request", self.pip_closed)
        self.pip.present()
        self.minimize()

    def pip_closed(self, _window):
        self.close_pip()
        return True

    def close_pip(self):
        if self.pip:
            self.picture.set_paintable(self.pip_picture.get_paintable())
            window = self.pip
            self.pip = self.pip_picture = self.pip_play = None
            window.destroy()
            if not self.closed:
                self.present()

    def frame(self, width, height, stride, data):
        texture = Gdk.MemoryTexture.new(width, height, Gdk.MemoryFormat.R8G8B8A8,
                                        GLib.Bytes.new(data), stride)
        (self.pip_picture or self.picture).set_paintable(texture)
        if self.stack.get_visible_child_name() != "video":
            self.stack.set_visible_child_name("video")

    def playback_event(self, event, detail=None):
        if event == "error":
            _decoder, hardware = self.playback.video_decoder()
            if not self.playback.software and (hardware or self.playback.media.hardware):
                self.restart_transport(force_software=True)
                self.notify("Hardware decoding failed. Retrying in software.")
                return
            if self.external_subtitle:
                self.external_subtitle = False
                self.subtitle = None
                self.restart_transport()
                self.notify("External subtitles could not be loaded.")
                return
            self.halt()
            self.error = detail
        elif event == "end":
            self.checkpoint(finished=True)
            if self.index + 1 < len(self.queue):
                self.load(self.index + 1, remember=False)
                return
            self.halt()
        elif event == "seeked" and self.mpris:
            self.mpris.seeked(self.playback.position())
        self.update_transport()

    def update_actions(self):
        if not self.lookup_action("next"):
            return
        selected = self.selected()
        valid = self.current is not None
        ready = self.playback.ready
        for name, enabled in {
            "play-pause": valid, "stop": self.playback.active, "previous": self.index > 0,
            "next": self.index + 1 < len(self.queue), "back": self.playback.media.seekable,
            "forward": self.playback.media.seekable, "rate": self.playback.media.seekable,
            "subtitle": ready, "subtitle-file": ready, "pip": self.playback.media.video,
            "info": valid, "export": bool(self.queue), "remove": selected >= 0,
            "up": selected > 0, "down": 0 <= selected < len(self.queue) - 1,
        }.items():
            self.lookup_action(name).set_enabled(enabled)
        self.progress.set_sensitive(self.playback.media.seekable)

    def update_transport(self):
        icon = "media-playback-pause-symbolic" if self.playback.desired else "media-playback-start-symbolic"
        self.play_button.set_icon_name(icon)
        if self.pip_play:
            self.pip_play.set_icon_name(icon)
        tags = self.playback.media.tags
        self.title.set_title(self.track_title or "ALPHA Player")
        self.title.set_subtitle(tags.get("artist", ""))
        self.lookup_action("rate").set_state(GLib.Variant("d", self.playback.rate))
        if self.error or not self.playback.media.video:
            if self.error:
                heading, detail = "Could Not Play Media", self.error
            elif self.playback.active and not self.playback.ready:
                heading, detail = "Loading Media…", self.track_title
            elif self.playback.active:
                heading, detail = self.track_title, tags.get("album", tags.get("artist", ""))
            else:
                heading, detail = "Open Media", "Choose a video, music file, or playlist."
                if self.current:
                    heading, detail = self.track_title, "Press Play to resume the playlist."
            self.status.set_title(GLib.markup_escape_text(heading))
            self.status.set_description(GLib.markup_escape_text(detail))
            self.stack.set_visible_child_name("status")
        elif (self.pip_picture or self.picture).get_paintable():
            self.stack.set_visible_child_name("video")
        self.update_actions()
        entries = self.playback.subtitles() if self.playback.ready else []
        if entries != getattr(self, "subtitle_entries", None):
            self.subtitle_entries = entries
            self.subtitle_menu.remove_all()
            for track, title in [(-2, "Automatic"), (-1, "Off"), *enumerate(entries)]:
                item = Gio.MenuItem.new(title, None)
                item.set_action_and_target_value("win.subtitle", GLib.Variant("i", track))
                self.subtitle_menu.append_item(item)
            self.subtitle_menu.append("Open Subtitle File…", "win.subtitle-file")
        if self.mpris:
            self.mpris.publish()

    def tick(self):
        position = self.playback.position()
        duration = self.playback.media.duration
        if not self.seek_timer:
            self.progress.handler_block_by_func(self.queue_seek)
            self.progress.set_range(0, max(1, duration / 1_000_000))
            self.progress.set_value(position / 1_000_000)
            self.progress.handler_unblock_by_func(self.queue_seek)
        self.time_label.set_label(f"{clock(position)} / {clock(duration)}")
        if self.playback.status == "Playing":
            self.checkpoint_elapsed += 1
            if self.checkpoint_elapsed >= 40:
                self.checkpoint_elapsed = 0
                self.checkpoint()
        return GLib.SOURCE_CONTINUE

    def mpris_values(self, interface):
        if interface == ROOT:
            return {"CanQuit": True, "CanRaise": True, "HasTrackList": False,
                    "Identity": "ALPHA Player", "DesktopEntry": APP_ID,
                    "SupportedUriSchemes": ["file"], "SupportedMimeTypes": MIME_TYPES}
        current = self.current
        media = self.playback.media
        active = self.playback.active
        metadata = {"mpris:trackid": GLib.Variant("o", f"{PATH}/Track/{self.playback.key}" if active else NO_TRACK)}
        if current and active:
            metadata["xesam:url"] = GLib.Variant("s", current.as_uri())
            metadata["xesam:title"] = GLib.Variant("s", self.track_title)
            if media.duration:
                metadata["mpris:length"] = GLib.Variant("x", media.duration)
            if artist := media.tags.get("artist"):
                metadata["xesam:artist"] = GLib.Variant("as", [artist])
            if album := media.tags.get("album"):
                metadata["xesam:album"] = GLib.Variant("s", album)
        return {"PlaybackStatus": self.playback.status, "Rate": self.playback.rate, "Metadata": metadata,
                "Volume": 0.0 if self.library.muted else self.library.volume,
                "Position": self.playback.position(), "MinimumRate": MIN_RATE, "MaximumRate": MAX_RATE,
                "CanGoNext": self.index + 1 < len(self.queue), "CanGoPrevious": self.index > 0,
                "CanPlay": current is not None, "CanPause": active, "CanSeek": media.seekable, "CanControl": True}

    def mpris_call(self, name, args):
        if name == "Raise":
            (self.pip or self).present()
        elif name == "Quit":
            self.close()
        elif name == "Play":
            self.play(True)
        elif name == "Pause":
            self.play(False)
        elif name == "PlayPause":
            self.toggle_play()
        elif name == "Stop":
            self.stop()
        elif name == "Next":
            self.advance(1)
        elif name == "Previous":
            self.advance(-1)
        elif name == "Seek":
            target = self.playback.position() + args[0]
            if self.playback.media.seekable and target > self.playback.media.duration:
                self.advance(1)
            else:
                self.playback.seek(target)
        elif name == "SetPosition":
            track, position = args
            if (track == f"{PATH}/Track/{self.playback.key}" and self.playback.active
                    and 0 <= position <= self.playback.media.duration):
                self.playback.seek(position)
        elif name == "OpenUri":
            if not self.open_files([Gio.File.new_for_uri(args[0])]):
                raise ValueError("Choose a supported local file or playlist.")

    def close_requested(self, _window):
        self.closed = True
        self.checkpoint()
        self.cancel_seek()
        GLib.source_remove(self.timer)
        self.close_pip()
        self.playback.close()
        if self.subtitle_cache:
            self.subtitle_cache.cleanup()
        if self.mpris:
            self.mpris.close()
            self.mpris = None
        return False


def application(**window_options):
    app = Adw.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_OPEN)

    def show(application, files=()):
        window = next((item for item in application.get_windows() if isinstance(item, PlayerWindow)), None)
        if window is None:
            window = PlayerWindow(application, **window_options)
        if files:
            window.open_files(files)
        (window.pip or window).present()

    app.connect("activate", show)
    app.connect("open", lambda application, files, _count, _hint: show(application, files))
    return app


if __name__ == "__main__":
    raise SystemExit(application().run(sys.argv))
