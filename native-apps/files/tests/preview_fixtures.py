"""Create disposable documents and media for ALPHA Peek's GTK smoke test."""

import math
from pathlib import Path
import struct
import sys
import wave

import gi

gi.require_version("Gst", "1.0")
from gi.repository import Gst


dest = Path(sys.argv[1])
dest.mkdir()
page = b"BT /F1 18 Tf 12 45 Td (ALPHA Peek) Tj ET"
objects = [
    b"<< /Type /Catalog /Pages 2 0 R >>",
    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 140 90] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
    b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    f"<< /Length {len(page)} >>\nstream\n".encode() + page + b"\nendstream",
]
pdf = bytearray(b"%PDF-1.4\n")
offsets = []
for index, obj in enumerate(objects, start=1):
    offsets.append(len(pdf))
    pdf += f"{index} 0 obj\n".encode() + obj + b"\nendobj\n"
xref = len(pdf)
pdf += b"xref\n0 6\n0000000000 65535 f \n"
pdf += b"".join(f"{offset:010d} 00000 n \n".encode() for offset in offsets)
pdf += f"trailer\n<< /Root 1 0 R /Size 6 >>\nstartxref\n{xref}\n%%EOF\n".encode()
(dest / "document.pdf").write_bytes(pdf)

with wave.open(str(dest / "tone.wav"), "wb") as audio:
    audio.setparams((1, 2, 8000, 0, "NONE", ""))
    audio.writeframes(b"".join(
        struct.pack("<h", round(1100 * math.sin(2 * math.pi * 440 * i / 8000)))
        for i in range(8000)
    ))

Gst.init(None)
pipeline = Gst.parse_launch(
    "videotestsrc num-buffers=20 ! video/x-raw,width=64,height=48,framerate=10/1 "
    "! vp8enc deadline=1 ! webmmux ! filesink name=output"
)
pipeline.get_by_name("output").set_property("location", str(dest / "video.webm"))
try:
    pipeline.set_state(Gst.State.PLAYING)
    result = pipeline.get_bus().timed_pop_filtered(
        10 * Gst.SECOND, Gst.MessageType.ERROR | Gst.MessageType.EOS
    )
    if result is None or result.type != Gst.MessageType.EOS:
        raise RuntimeError(result.parse_error() if result else "Video fixture timed out")
finally:
    pipeline.set_state(Gst.State.NULL)
