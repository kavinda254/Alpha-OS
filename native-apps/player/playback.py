"""GStreamer transport and bounded delivery of video frames to GTK."""
from dataclasses import dataclass, field
from threading import Lock

import gi

gi.require_version("Gst", "1.0")
gi.require_version("GstVideo", "1.0")
from gi.repository import GLib, Gst, GstVideo

Gst.init(None)

TEXT = 1 << 2
FORCE_SOFTWARE = 1 << 12
MICROSECOND = Gst.SECOND // 1_000_000
MIN_RATE, MAX_RATE = 0.5, 2.0
TAG_KEYS = (Gst.TAG_TITLE, Gst.TAG_ARTIST, Gst.TAG_ALBUM, Gst.TAG_AUDIO_CODEC,
            Gst.TAG_VIDEO_CODEC, Gst.TAG_CONTAINER_FORMAT, Gst.TAG_LANGUAGE_CODE)


@dataclass
class Media:
    tags: dict = field(default_factory=dict)
    duration: int = 0
    seekable: bool = False
    video: bool = False
    decoder: str = ""
    hardware: bool = False


def make(factory):
    element = Gst.ElementFactory.make(factory)
    if element is None:
        raise RuntimeError(f"GStreamer component {factory} is unavailable.")
    return element


class Playback:
    def __init__(self, on_event, on_frame, audio_sink=None):
        self.on_event = on_event
        self.on_frame = on_frame
        self.pipeline = make("playbin")
        self.pipeline.set_property("audio-filter", make("scaletempo"))
        if audio_sink:
            audio = make(audio_sink)
            audio.set_property("sync", True)
            self.pipeline.set_property("audio-sink", audio)

        # Keep system-memory frames bounded even when GTK is busy or the source is 4K.
        self.sink = make("appsink")
        self.sink.set_property("caps", Gst.Caps.from_string(
            "video/x-raw,format=RGBA,pixel-aspect-ratio=1/1,width=[1,1920],height=[1,1080]"))
        self.sink.set_property("max-buffers", 1)
        self.sink.set_property("drop", True)
        self.sink.set_property("enable-last-sample", False)
        self.sink.set_property("emit-signals", True)
        self.sink.set_property("wait-on-eos", False)
        self.sink.connect("new-sample", self.sample, "pull-sample")
        self.sink.connect("new-preroll", self.sample, "pull-preroll")
        self.pipeline.set_property("video-sink", self.sink)
        # Discovery/autoplugging ranks available hardware decoders and falls back to software.
        self.flags = int(self.pipeline.get_property("flags"))
        self.bus = self.pipeline.get_bus()
        self.bus.add_signal_watch()
        self.bus_signal = self.bus.connect("message", self.message)
        self.lock = Lock()
        self.frame = None
        self.frame_source = 0
        self.media = Media()
        self.status = "Stopped"
        self.desired = False
        self.ready = False
        self.start_at = None
        self.pending_seek = False
        self.rate = 1.0
        self.active = False
        self.closed = False
        self.software = False
        self.subtitle_track = None
        self.key = 0

    def sample(self, sink, signal):
        sample = sink.emit(signal)
        if sample is None:
            return Gst.FlowReturn.EOS
        with self.lock:
            # Retain only the newest GstSample. Copy pixels once, on GTK's thread.
            if self.active:
                self.frame = sample
                if not self.frame_source:
                    self.frame_source = GLib.idle_add(self.paint)
        return Gst.FlowReturn.OK

    def paint(self):
        with self.lock:
            sample, self.frame = self.frame, None
            self.frame_source = 0
        if sample is not None and self.active:
            info = GstVideo.VideoInfo.new_from_caps(sample.get_caps())
            buffer = sample.get_buffer()
            meta = GstVideo.buffer_get_video_meta(buffer)
            stride = meta.stride[0] if meta is not None else info.stride[0]
            offset = meta.offset[0] if meta is not None else info.offset[0]
            size = stride * (info.height - 1) + info.width * 4
            if stride >= info.width * 4 and offset + size <= buffer.get_size():
                self.on_frame(info.width, info.height, stride, buffer.extract_dup(offset, size))
        return GLib.SOURCE_REMOVE

    def halt(self):
        self.active = False
        self.pipeline.set_state(Gst.State.NULL)
        with self.lock:
            self.frame = None
            if self.frame_source:
                GLib.source_remove(self.frame_source)
                self.frame_source = 0
        self.desired = self.ready = self.pending_seek = False
        self.status = "Stopped"
        self.start_at = None
        self.media = Media()

    def open(self, uri, *, subtitle=None, position=0, playing=True, software=False, track=None):
        self.halt()
        self.key += 1
        self.active = True
        self.software = software
        self.subtitle_track = track
        self.flags_for_subtitles(track)
        self.pipeline.set_property("uri", uri)
        self.pipeline.set_property("suburi", subtitle)
        self.start_at = position
        self.desired = playing
        if self.pipeline.set_state(Gst.State.PAUSED) == Gst.StateChangeReturn.FAILURE:
            # playbin publishes the diagnostic on its bus.
            self.desired = False
        self.on_event("changed")

    def close(self):
        self.halt()
        self.bus.disconnect(self.bus_signal)
        self.bus.remove_signal_watch()
        self.closed = True

    def play(self, yes):
        if self.active:
            self.desired = yes
            if self.ready:
                self.pipeline.set_state(Gst.State.PLAYING if yes else Gst.State.PAUSED)

    def position(self):
        if self.active and self.ready:
            success, value = self.pipeline.query_position(Gst.Format.TIME)
            if success and value >= 0:
                return value // MICROSECOND
        return 0

    def seek(self, position, rate=None):
        if not self.media.seekable:
            return False
        rate = self.rate if rate is None else rate
        target = min(max(0, position), max(0, self.media.duration - 1))
        success = self.pipeline.seek(rate, Gst.Format.TIME, Gst.SeekFlags.FLUSH | Gst.SeekFlags.ACCURATE,
                                     Gst.SeekType.SET, target * MICROSECOND, Gst.SeekType.NONE, -1)
        if success:
            self.rate = rate
            self.pending_seek = True
            self.on_event("changed")
        return success

    def refresh_media(self):
        success, duration = self.pipeline.query_duration(Gst.Format.TIME)
        self.media.duration = duration // MICROSECOND if success and duration > 0 else 0
        query = Gst.Query.new_seeking(Gst.Format.TIME)
        self.media.seekable = bool(self.media.duration and self.pipeline.query(query)
                                   and query.parse_seeking()[1])
        self.media.video = self.pipeline.get_property("n-video") > 0
        self.media.decoder, self.media.hardware = self.video_decoder()

    def video_decoder(self):
        iterator = self.pipeline.iterate_recurse()
        while True:
            result, element = iterator.next()
            if result != Gst.IteratorResult.OK:
                break
            factory = element.get_factory()
            if factory is None:
                continue
            category = (factory.get_metadata("klass") or "").split("/")
            if "Video" in category and "Decoder" in category:
                return factory.get_name(), "Hardware" in category
        return "", False

    def flags_for_subtitles(self, track):
        flags = self.flags | FORCE_SOFTWARE if self.software else self.flags & ~FORCE_SOFTWARE
        self.pipeline.set_property("flags", flags & ~TEXT if track == -1 else flags | TEXT)

    def set_subtitle(self, track):
        self.subtitle_track = track
        self.flags_for_subtitles(track)
        if track is not None and track >= 0:
            self.pipeline.set_property("current-text", track)

    def subtitles(self):
        result = []
        for index in range(self.pipeline.get_property("n-text")):
            tags = self.pipeline.emit("get-text-tags", index)
            language = tags.get_string(Gst.TAG_LANGUAGE_CODE)[1] if tags else None
            title = tags.get_string(Gst.TAG_TITLE)[1] if tags else None
            result.append(title or language or f"Track {index + 1}")
        return result

    def message(self, _bus, message):
        if not self.active:
            return
        kind = message.type
        if kind == Gst.MessageType.ERROR:
            error, _debug = message.parse_error()
            self.on_event("error", error.message)
        elif kind == Gst.MessageType.EOS:
            self.on_event("end")
        elif kind == Gst.MessageType.TAG:
            tags = message.parse_tag()
            for key in TAG_KEYS:
                success, text = tags.get_string(key)
                if success and text:
                    self.media.tags[key] = text[:512]
            self.on_event("changed")
        elif kind == Gst.MessageType.ASYNC_DONE and message.src == self.pipeline:
            self.refresh_media()
            if not self.ready:
                self.ready = True
                self.status = "Paused"
                self.set_subtitle(self.subtitle_track)
                position, self.start_at = self.start_at, None
                if position or self.rate != 1.0:
                    if not self.seek(position, self.rate):
                        self.rate = 1.0
                self.pipeline.set_state(Gst.State.PLAYING if self.desired else Gst.State.PAUSED)
            elif self.pending_seek:
                self.pending_seek = False
                self.on_event("seeked")
            self.on_event("changed")
        elif kind == Gst.MessageType.DURATION_CHANGED and self.ready:
            self.refresh_media()
            self.on_event("changed")
        elif kind == Gst.MessageType.STATE_CHANGED and message.src == self.pipeline:
            _old, state, _pending = message.parse_state_changed()
            if self.ready and state in (Gst.State.PLAYING, Gst.State.PAUSED):
                self.status = "Playing" if self.desired and state == Gst.State.PLAYING else "Paused"
                self.on_event("changed")
