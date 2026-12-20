"""Terminal appearance and accelerators stored separately from other ALPHA apps."""
import json
from pathlib import Path

from design import Gdk, GLib, Gtk

CONFIG = Path(GLib.get_user_config_dir()) / "alpha" / "terminal.json"

SHORTCUTS = {
    "new-tab": ("New Tab", "<Control><Shift>t"),
    "split-right": ("Split Right", "<Control><Shift>e"),
    "split-down": ("Split Down", "<Control><Shift>o"),
    "close-pane": ("Close Pane", "<Control><Shift>w"),
    "next-pane": ("Next Pane", "<Control><Shift>bracketright"),
    "previous-tab": ("Previous Tab", "<Control>Page_Up"),
    "next-tab": ("Next Tab", "<Control>Page_Down"),
    "search": ("Search Output", "<Control><Shift>f"),
    "copy": ("Copy", "<Control><Shift>c"),
    "paste": ("Paste", "<Control><Shift>v"),
    "open-files": ("Open Current Folder", "<Control><Shift>i"),
}

PALETTES = {
    "ALPHA Dark": ("#e5efff", "#080f25", (
        "#202841", "#ff787f", "#74e2ad", "#f5ce79", "#7db3ff", "#d8a5fa", "#7be0f5", "#c7d2eb",
        "#6a799c", "#ffa4a9", "#a3f4c8", "#ffe5a8", "#aaccff", "#efc7ff", "#adf1ff", "#f4f8ff",
    )),
    "ALPHA Light": ("#141d35", "#f5f8ff", (
        "#252e45", "#ae2839", "#197349", "#886000", "#2456ad", "#833992", "#006b82", "#3d4a66",
        "#526482", "#b52844", "#08704f", "#7e4f00", "#194eac", "#74398e", "#075b73", "#344765",
    )),
    "Classic": ("#eeeeec", "#202020", (
        "#2e3436", "#cc0000", "#4e9a06", "#c4a000", "#3465a4", "#75507b", "#06989a", "#d3d7cf",
        "#555753", "#ef2929", "#8ae234", "#fce94f", "#729fcf", "#ad7fa8", "#34e2e2", "#eeeeec",
    )),
}
THEMES = ("System", *PALETTES)
DEFAULT_FONT = "Monospace 11"


def accelerator(text):
    if not isinstance(text, str) or not text:
        return ""
    valid, key, modifiers = Gtk.accelerator_parse(text)
    command_modifiers = Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.ALT_MASK | Gdk.ModifierType.SUPER_MASK
    if valid and modifiers & command_modifiers and Gtk.accelerator_valid(key, modifiers):
        return Gtk.accelerator_name(Gdk.keyval_to_lower(key), modifiers)
    return ""


def defaults():
    return {action: accelerator(key) for action, (_, key) in SHORTCUTS.items()}


def read():
    try:
        data = json.loads(CONFIG.read_text())
    except (OSError, ValueError):
        data = {}
    if not isinstance(data, dict):
        data = {}
    keys = defaults()
    saved = data.get("shortcuts", {})
    if isinstance(saved, dict):
        for action in keys:
            if action in saved and (saved[action] == "" or accelerator(saved[action])):
                keys[action] = accelerator(saved[action])
    used = set()
    for action, key in keys.items():
        if key and key in used:
            keys[action] = ""
        used.add(key)
    theme = data.get("theme")
    font = data.get("font")
    return {
        "theme": theme if theme in THEMES else "System",
        "font": font if isinstance(font, str) and font.strip() else DEFAULT_FONT,
        "transparency": data.get("transparency") is True,
        "shortcuts": keys,
    }


def save(data):
    CONFIG.parent.mkdir(parents=True, exist_ok=True)
    GLib.file_set_contents(str(CONFIG), json.dumps(data, indent=2).encode())
