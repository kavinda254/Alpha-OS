"""Exercise the packaged Player with synthetic freely redistributable media."""
import os
from pathlib import Path
import time

from library import Library, export_playlist, media_version
from mpris import NAME, PATH, PLAYER, ROOT
from playback import Gst
from player import Gio, GLib, application

root = Path(os.environ["ALPHA_PLAYER_TEST_ROOT"])
video, audio = root / "Synthetic video.webm", root / "Synthetic music.ogg"


def encode(pipeline, destination, tags=None, subtitle=None):
    pipeline = Gst.parse_launch(pipeline)
    pipeline.get_by_name("output").set_property("location", str(destination))
    if subtitle:
        pipeline.get_by_name("subtitles").set_property("location", str(subtitle))
    if tags:
        collection = Gst.TagList.new_empty()
        for key, value in tags.items():
            collection.add_value(Gst.TagMergeMode.REPLACE, key, value)
        pipeline.get_by_name("encoder").merge_tags(collection, Gst.TagMergeMode.REPLACE)
    try:
        pipeline.set_state(Gst.State.PLAYING)
        message = pipeline.get_bus().timed_pop_filtered(18 * Gst.SECOND, Gst.MessageType.ERROR | Gst.MessageType.EOS)
        assert message is not None, "synthetic media generation timed out"
        assert message.type == Gst.MessageType.EOS, message.parse_error()[0]
    finally:
        pipeline.set_state(Gst.State.NULL)


encode("videotestsrc num-buffers=300 pattern=black ! video/x-raw,width=320,height=180,framerate=20/1 "
       "! vp8enc deadline=1 cpu-used=8 ! webmmux ! filesink name=output", video)
encode("audiotestsrc num-buffers=720 wave=sine volume=0.12 "
       "! vorbisenc name=encoder ! oggmux ! filesink name=output",
       audio, {"title": "Synthetic tone", "artist": "ALPHA smoke"})
subtitle = video.with_suffix(".srt")
subtitle.write_text("1\n00:00:01,000 --> 00:00:12,000\nFreely redistributable test subtitles\n\n"
                    "2\n00:00:13,000 --> 00:00:14,000\nSecond synthetic line\n",
                    encoding="utf-8")
embedded = root / "Embedded captions.mkv"
encode("matroskamux name=mux ! filesink name=output "
       "videotestsrc num-buffers=300 pattern=black ! video/x-raw,width=320,height=180,framerate=20/1 "
       "! vp8enc deadline=1 cpu-used=8 ! queue ! mux.video_0 "
       "filesrc name=subtitles ! subparse ! text/x-raw,format=utf8 ! queue ! mux.subtitle_0",
       embedded, subtitle=subtitle)
playlist = root / "Synthetic playlist.m3u8"
export_playlist(playlist, [video, audio])
state = root / "state.json"


def until(message, condition, timeout=8):
    end = time.monotonic() + timeout
    context = GLib.MainContext.default()
    while time.monotonic() < end:
        while context.pending():
            context.iteration(False)
        if result := condition():
            return result
        time.sleep(0.01)
    raise AssertionError(message)


app = application(state_path=state, audio_sink="fakesink")
assert app.register()
app.activate()
win = app.get_active_window()
bright = []
render = win.playback.on_frame


def trace(width, height, stride, data):
    bright.append(any(data[0::4]))
    render(width, height, stride, data)


win.playback.on_frame = trace
desktop = Gio.DesktopAppInfo.new("org.alpha.Player.desktop")
assert desktop and desktop.launch([Gio.File.new_for_path(str(playlist))], None)
until("desktop launch rendered video", lambda: win.picture.get_paintable() and win.playback.ready)
assert win.queue == [video, audio]
assert win.playback.media.decoder and not win.playback.media.hardware
assert win.playback.media.seekable
until("external subtitle discovered", win.playback.subtitles)
until("external subtitle rendered into video", lambda: any(bright))
bright.clear()
win.playback.seek(3_000_000)
until("external subtitle rendered after seek", lambda: any(bright))
win.set_subtitle(-1)
bright.clear()
win.playback.seek(4_000_000)
until("subtitle off removed the overlay", lambda: bright and not bright[-1])
win.set_subtitle(-2)
assert win.lookup_action("subtitle").get_state().get_int32() == -2

win.toggle_fullscreen()
until("fullscreen entered", win.is_fullscreen)
win.toggle_fullscreen()
until("fullscreen exited", lambda: not win.is_fullscreen())
win.toggle_pip()
until("video handed to picture-in-picture window", lambda: win.pip_picture.get_paintable())
win.close_pip()
assert win.pip is None and win.picture.get_paintable() is not None

bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def call(interface, method, parameters=None):
    results = []
    def done(connection, result):
        try:
            results.append(connection.call_finish(result))
        except GLib.Error as error:
            results.append(error)
    bus.call(NAME, PATH, interface, method, parameters, None, Gio.DBusCallFlags.NONE, 2500, None, done)
    until(f"MPRIS {method}", lambda: results)
    if isinstance(results[0], GLib.Error):
        raise results[0]
    return results[0].unpack()


def prop(name, interface=PLAYER):
    return call("org.freedesktop.DBus.Properties", "Get", GLib.Variant("(ss)", (interface, name)))[0]


def set_prop(name, value):
    return call("org.freedesktop.DBus.Properties", "Set", GLib.Variant("(ssv)", (PLAYER, name, value)))


assert prop("Identity", ROOT) == "ALPHA Player"
call(PLAYER, "Pause")
until("MPRIS pause", lambda: win.playback.status == "Paused")
set_prop("Rate", GLib.Variant("d", 1.5))
assert prop("Rate") == 1.5
set_prop("Volume", GLib.Variant("d", 0.35))
assert abs(prop("Volume") - 0.35) < 0.001
win.toggle_mute()
assert prop("Volume") == 0
win.toggle_mute()
assert abs(prop("Volume") - 0.35) < 0.001
metadata = prop("Metadata")
assert metadata["xesam:title"] == video.name and metadata["mpris:length"] > 10_000_000
call(PLAYER, "SetPosition", GLib.Variant("(ox)", (metadata["mpris:trackid"], 8_000_000)))
until("MPRIS absolute seek", lambda: abs(win.playback.position() - 8_000_000) < 250_000)
until("seek completed", lambda: not win.playback.pending_seek)
win.checkpoint()
assert Library(state).position(video, media_version(video)) >= 7_500_000
call(PLAYER, "Next")
until("music loaded with tags and stayed paused",
      lambda: win.current == audio and win.track_title == "Synthetic tone" and win.playback.status == "Paused")
call(PLAYER, "Play")
until("music position advanced", lambda: win.playback.status == "Playing" and win.playback.position() > 100_000)
assert prop("Metadata")["xesam:artist"] == ["ALPHA smoke"]
assert not win.playback.media.video
call(PLAYER, "Previous")
until("resume from saved position", lambda: win.current == video and win.playback.position() >= 7_800_000)
win.playback.seek(14_600_000)
until("end of video advances playlist", lambda: win.current == audio and win.playback.ready)
win.set_software(True)
until("software decoder setting reloaded", lambda: win.playback.ready and win.playback.software)
win.queue_list.select_row(win.queue_list.get_row_at_index(1))
win.move_selected(-1)
assert win.queue == [audio, video] and win.current == audio
win.remove_selected()
assert win.queue == [video]
bad = root / "broken.webm"
bad.write_bytes(b"Broken fixture")
assert win.open_files([Gio.File.new_for_path(str(bad))])
until("decode error displayed", lambda: win.status.get_title() == "Could Not Play Media")
bright.clear()
assert win.open_files([Gio.File.new_for_path(str(embedded))])
until("embedded subtitle rendered", lambda: win.playback.subtitles() and any(bright))
call(PLAYER, "Pause")
until("embedded video paused", lambda: win.playback.status == "Paused")
assert win.playback.seek(7_000_000)
until("embedded video seek completed", lambda: not win.playback.pending_seek and win.playback.position() >= 6_750_000)
win.close()
assert win.closed and win.playback.closed
app.activate()
restored = app.get_active_window()
assert restored.queue == [embedded] and restored.playback.status == "Stopped"
restored.play(True)
until("saved playlist and position restored in new window", lambda: restored.playback.position() >= 6_750_000)
restored.close()
print("ALPHA Player GTK, GStreamer and MPRIS smoke passed")
