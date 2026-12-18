"""Install ALPHA branding into the pinned live filesystem."""
import json
from pathlib import Path
import shutil
import sys

THEMES = [
    ("Midnight", "#071022", "#101f41", "#304b76", "#f4f8ff", "#b4cbee"),
    ("Frost", "#dae9f8", "#f0f7ff", "#a2c0dd", "#102443", "#345277"),
    ("Aurora", "#071d26", "#103944", "#266360", "#ecfffd", "#9ce6da"),
    ("Graphite", "#17191d", "#272b30", "#464d58", "#f4f5fa", "#c4cad2"),
    ("Glass", "#14213f", "#31446b", "#637fab", "#f6faff", "#c5dcfa"),
]


def replace(path, pairs):
    text = path.read_text()
    for before, after in pairs:
        if text.count(before) != 1:
            raise ValueError(f"Unexpected {path.name} at {before}")
        text = text.replace(before, after)
    path.write_text(text)


def stage(root, plugin):
    root = Path(root).resolve(strict=True)
    if root == Path("/"):
        raise ValueError("Expected live staging tree")
    brand = root/"etc/calamares/branding/alpha"
    module = brand/"Alpha/Progress"
    module.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(plugin, module/"libalphaprogress.so")
    (module/"qmldir").write_text("module Alpha.Progress\nplugin alphaprogress\n")
    shutil.copyfile(Path(__file__).with_name("show.qml"), brand/"show.qml")
    colors = [dict(zip(("name", "base", "surface", "edge", "text", "muted"), row)) for row in THEMES]
    (brand/"Palette.js").write_text("var themes = "+json.dumps(colors)+";\n")
    for i, (name, base, surface, edge, text, muted) in enumerate(THEMES):
        css = f"""
QWidget {{ font-family: "Ubuntu", "Noto Sans", sans-serif; font-size: 14px;
           background-color: {base}; color: {text}; selection-background-color: #165cc3;
           selection-color: white; }}
QLabel, QCheckBox, QRadioButton {{ background: transparent; }}
QTabWidget::pane, QScrollArea {{ border: none; }}
QLineEdit, QComboBox, QSpinBox, QTextEdit, QAbstractItemView, QHeaderView::section,
QToolButton, QPushButton {{ background: {surface}; color: {text};
    border: 1px solid {edge}; border-radius: 8px; padding: 6px 10px; }}
QPushButton:hover, QToolButton:hover, QLineEdit:focus, QComboBox:focus {{ border-color: #349bf5; }}
QPushButton:default, QPushButton:pressed {{ background: #185bcc; color: white; }}
QPushButton:disabled {{ color: {muted}; border-color: {base}; }}
QToolTip {{ color: {text}; background-color: {surface}; }}
"""
        (brand/f"theme{i}.qss").write_text(css)
        if not i:
            (brand/"stylesheet.qss").write_text(css)
    replace(brand/"branding.desc", [('version: "0.4"', 'version: "2.0"'),
                                   ('shortVersion: "0.4"', 'shortVersion: "2.0"')])
    replace(root/"usr/local/bin/alpha-install", [
        ("QT_QPA_PLATFORM=xcb", "QML_IMPORT_PATH=/etc/calamares/branding/alpha QT_QPA_PLATFORM=xcb")])
    replace(brand/"calamares-sidebar.qml", [
        ("import QtQuick.Layouts", 'import QtQuick.Layouts\nimport Alpha.Progress 1.0\nimport "Palette.js" as Palette'),
        ("        Item { Layout.fillWidth: true }", """
        Item { Layout.fillWidth: true }
        JobProgress { id: prefs }
        Rectangle {
            width: 154; height: 34; radius: 12
            color: themeMouse.containsMouse ? "#2664ad" : "#193b69"
            Behavior on color { ColorAnimation { duration: 140 } }
            Text {
                anchors.centerIn: parent
                text: "ALPHA " + Palette.themes[prefs.theme].name + "  ›"
                color: "#edf6ff"; font.pixelSize: 14
            }
            MouseArea {
                id: themeMouse; anchors.fill: parent; hoverEnabled: true
                onClicked: prefs.nextTheme()
            }
        }""")])
    unpack = root/"usr/lib/x86_64-linux-gnu/calamares/modules/unpackfs/main.py"
    replace(unpack, [
        ("args.extend(['--progress', source, dest])",
         "args.extend(['--no-inc-recursive', '--out-format=ALPHA_FILE %n', '--progress', source, dest])"),
        ("    def output_cb(line):", """    def output_cb(line):
        global alpha_file
        if line.startswith("ALPHA_FILE "):
            alpha_file = line[11:].strip()[-100:]
            return"""),
        ("status = pretty_name()", 'status = pretty_name()\nalpha_file = ""'),
        ("if current_total > 0:", "if self.total_weight > 0:"),
        ('status = _("Unpacking image {}/{}, file {}/{}").format((complete_count+1), len(self.entries), current_done, current_total)',
         '''status = (_("Copying system files · {}/{}").format(current_done, current_total) + "\\n" + alpha_file
                  if current_total else _("Completing system image"))''')])
    compile(unpack.read_text(), str(unpack), "exec")


if __name__ == "__main__":
    stage(*sys.argv[1:])
