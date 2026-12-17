"""Install desktop tools into an offline, trusted ALPHA root tree."""
from pathlib import Path
import shutil
import sys


def restart(script):
    if "# ALPHA bounded eject prompt" in script:
        return script
    for old, new in (
        ("    prompt=1", '    # ALPHA bounded eject prompt\n    cache_path "$(readlink -f /usr/bin/timeout)"\n    prompt=1'),
        ("then press ENTER:", "then press ENTER (continues after 60 seconds):"),
        ("plymouth watch-keystroke > /dev/null", "timeout 60 plymouth watch-keystroke > /dev/null || true"),
        ("read x < /dev/console", "timeout 60 sh -c 'read x' < /dev/console || true"),
    ):
        if script.count(old) != 1:
            raise ValueError("Unexpected casper-stop version: " + old)
        script = script.replace(old, new)
    return script


def stage(root, kind="installed"):
    root = Path(root).resolve(strict=True)
    if root == Path(root.anchor) or not (root/"usr").is_dir():
        raise ValueError("Supply a separate extracted root filesystem")
    if kind == "filesystem":
        script = root/"usr/sbin/casper-stop"
        script.resolve().relative_to(root)
        script.write_text(restart(script.read_text()))
        return
    if kind != "installed":
        raise ValueError("Unknown root")
    app = root/"usr/share/alpha-standard"
    entries = root/"usr/share/applications"
    units = root/"usr/lib/systemd/system"
    for target in (app, entries, units):
        target.resolve().relative_to(root)
        target.mkdir(parents=True, exist_ok=True)
    service = units/"alpha-zram.service"
    service.unlink(missing_ok=True)
    shutil.copyfile(Path(__file__).parent/"power/alpha-zram.service", service)
    service.chmod(0o644)
    for source in ("power/zram.py", "tools/center.py", "tools/fusion.py", "tools/inspect_alpha.py", "power/alpha_power.py"):
        src = Path(__file__).parent/source
        dest = app/src.name
        dest.unlink(missing_ok=True)
        shutil.copyfile(src, dest)
        dest.chmod(0o644)
    for key, title, command, icon in (
        ("fusion", "Fusion", "fusion.py %f", "application-x-executable"),
        ("apps", "App Center", "center.py apps", "system-software-install"),
        ("hardware", "Hardware Center", "center.py hardware", "computer"),
        ("desktop", "Desktop", "center.py desktop", "preferences-desktop"),
        ("power", "Boost", "alpha_power.py", "battery"),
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
    stage(*sys.argv[1:])
