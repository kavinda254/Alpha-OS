"""Install desktop tools into an offline, trusted ALPHA root tree."""
from pathlib import Path
import shutil
import subprocess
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
    src = Path(__file__).parent/"experience"
    schemas = root/"usr/share/glib-2.0/schemas"
    extension = root/"usr/share/gnome-shell/extensions/alpha-island@alpha-os"
    for folder, names in (
        (app, ("experience.py", "engine.py", "files_bridge.py", "vault.py")),
        (extension, ("extension.js", "metadata.json")),
        (schemas, ("org.alpha.desktop.gschema.xml", "99_alpha_standard.gschema.override")),
    ):
        folder.resolve().relative_to(root)
        folder.mkdir(parents=True, exist_ok=True)
        for name in names:
            target = folder/name
            target.unlink(missing_ok=True)
            shutil.copyfile(src/name, target)
    # Stage the desktop launcher overrides and their helpers under /usr/local.
    for name, folder, mode in (("gnome-background-panel.desktop", "share/applications", 0o644),
                               ("alpha-background-settings", "bin", 0o755),
                               ("alpha-terminal-default", "bin", 0o755)):
        directory = root/"usr/local"/folder
        directory.resolve().relative_to(root)
        directory.mkdir(parents=True, exist_ok=True)
        target = directory/name
        target.unlink(missing_ok=True)
        shutil.copyfile(src/name, target)
        target.chmod(mode)
    # xdg-terminal-exec also reads the user's preferences and distro fallbacks.
    preferred_terminals = root/"etc/xdg/xdg-terminals.list"
    preferred_terminals.resolve().relative_to(root)
    preferred_terminals.parent.mkdir(parents=True, exist_ok=True)
    terminal_id = "org.alpha.Terminal.desktop"
    existing = preferred_terminals.read_text().splitlines() if preferred_terminals.is_file() else []
    preferred_terminals.write_text("\n".join([terminal_id, *(line for line in existing if line != terminal_id)]) + "\n")
    (schemas/"gschemas.compiled").resolve().relative_to(root)
    subprocess.run(["glib-compile-schemas", str(schemas)], check=True)
    fusion_source = Path(__file__).parent/"packaging/alpha-standard-fusion.desktop"
    mime_types = next(line for line in fusion_source.read_text().splitlines()
                      if line.startswith("MimeType=")).split("=", 1)[1].rstrip(";").split(";")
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
        *((page.lower(), page, "experience.py "+page, icon) for page, icon in (
            ("Island", "folder-download"), ("Motion", "preferences-desktop-effects"),
            ("Spaces", "preferences-desktop-wallpaper"), ("Connect", "phone"),
            ("Shield", "security-high"), ("Recovery", "drive-harddisk"),
            ("Search", "system-search"), ("Themes", "preferences-desktop-theme"))),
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

    legacy = entries/"alpha-standard-apps.desktop"
    legacy.unlink(missing_ok=True)
    legacy.write_text("""[Desktop Entry]
Type=Application
Name=ALPHA Store
Exec=gtk-launch org.alpha.Store
Icon=system-software-install
Terminal=false
NoDisplay=true
Categories=Settings;PackageManager;
""", encoding="utf8")

    fusion = entries/"alpha-standard-fusion.desktop"
    fusion.unlink(missing_ok=True)
    shutil.copyfile(fusion_source, fusion)
    launcher = root/"usr/bin/alpha-fusion"
    launcher.parent.resolve().relative_to(root)
    launcher.parent.mkdir(parents=True, exist_ok=True)
    launcher.unlink(missing_ok=True)
    shutil.copyfile(app/"fusion.py", launcher)
    launcher.chmod(0o755)
    defaults = root/"etc/xdg/mimeapps.list"
    defaults.resolve().relative_to(root)
    defaults.parent.mkdir(parents=True, exist_ok=True)
    from configparser import ConfigParser
    config = ConfigParser(interpolation=None, strict=False)
    config.optionxform = str
    config.read(defaults)
    if not config.has_section("Default Applications"):
        config.add_section("Default Applications")
    for kind in mime_types:
        config["Default Applications"][kind] = fusion.name + ";"
    with defaults.open("w") as handle:
        config.write(handle, space_around_delimiters=False)
    subprocess.run(["update-desktop-database", str(entries)], check=True)


if __name__ == "__main__":
    stage(*sys.argv[1:])
