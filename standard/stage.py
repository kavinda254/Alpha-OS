"""Install desktop tools into an offline, trusted ALPHA root tree."""
from pathlib import Path
import shutil
import sys


def stage(root):
    root = Path(root).resolve(strict=True)
    if root == Path(root.anchor) or not (root/"usr").is_dir():
        raise ValueError("Supply a separate extracted root filesystem")
    app = root/"usr/share/alpha-standard"
    entries = root/"usr/share/applications"
    for target in (app, entries):
        target.resolve().relative_to(root)
        target.mkdir(parents=True, exist_ok=True)
    for source in ("tools/fusion.py", "tools/inspect_alpha.py", "power/alpha_power.py"):
        src = Path(__file__).parent/source
        dest = app/src.name
        dest.unlink(missing_ok=True)
        shutil.copyfile(src, dest)
    for key, title, command, icon in (
        ("fusion", "Fusion", "fusion.py %f", "application-x-executable"),
        ("power", "Power", "alpha_power.py", "battery"),
    ):
        entry = entries/f"alpha-standard-{key}.desktop"
        entry.unlink(missing_ok=True)
        entry.write_text(f"""[Desktop Entry]
Type=Application
Name=ALPHA {title}
Exec=/usr/bin/python3 /usr/share/alpha-standard/{command}
Icon={icon}
Terminal=false
Categories=System;
""", encoding="utf8", newline="\n")


if __name__ == "__main__":
    stage(sys.argv[1])
