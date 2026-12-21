# ALPHA Player

Open local video, music or an M3U/M3U8 playlist from the launcher or from a
file manager's Open With menu. Add, reorder, remove, and save the queue in the
playlist sidebar. Relative paths in imported playlists resolve from the
playlist folder. The current queue and recent positions are kept in your
local state directory. Press Play to reopen at the saved position.
Stop clears the current track's saved position.

Use the timeline and transport controls for playback. The Playback Options
menu has speed, media information, and subtitle controls. Player discovers
a matching SRT beside the video and also supports embedded tracks and
manually opened local subtitles when GStreamer can decode them. Use F11 for
fullscreen or Ctrl+P for the movable video window. ALPHA Island keeps that
window above other windows on supported GNOME sessions and shows the
playing title and media controls through MPRIS.

Player uses the distribution's GStreamer base and good packages for playback.
Formats and hardware decoding depend on the decoders and drivers installed on
the system. Player uses GStreamer's decoder selection and can force software
decoding from Playback Options. Video frames are limited to 1920×1080 at the
GTK display boundary. Larger videos can be decoded and scaled for display.
The package ships application code and desktop metadata. It distributes no
codecs or media and adds no codec repositories.

Build independently with the dependencies in `packaging/control` and
`desktop-file-utils`. The smoke uses Xvfb, Openbox, a private D-Bus session,
and timed test audio output. It creates video, audio, and subtitle fixtures
from synthetic sources. The fixtures may be freely copied and redistributed
under CC0 1.0.

```sh
bash native-apps/player/packaging/build.sh /tmp/alpha-player.deb
bash native-apps/player/tests/smoke.sh
```

The desktop entry registers supported MIME types. Existing default media
associations remain in place.
