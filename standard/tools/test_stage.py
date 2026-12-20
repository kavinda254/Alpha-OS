import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch
from standard.stage import restart, stage
from center import wallpaper, ACTIONS
from fusion import android_session


class StageTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        (self.root/"usr/sbin").mkdir(parents=True)

    def test_staging(self):
        terminals = self.root/"etc/xdg/xdg-terminals.list"
        terminals.parent.mkdir(parents=True)
        terminals.write_text("org.gnome.Terminal.desktop\n")
        stage(self.root)
        stage(self.root)
        self.assertEqual(terminals.read_text().splitlines(),
                         ["org.alpha.Terminal.desktop", "org.gnome.Terminal.desktop"])
        entries = list((self.root/"usr/share/applications").glob("*.desktop"))
        self.assertEqual(len(entries), 13)
        for name in ACTIONS:
            self.assertIn("center.py "+name, (entries[0].parent/f"alpha-standard-{name}.desktop").read_text())

    def test_guard(self):
        with self.assertRaises(ValueError):
            stage("/")
        with self.assertRaises(ValueError):
            restart("unknown")

    def test_reboot(self):
        f = self.root/"usr/sbin/casper-stop"
        f.write_text("    prompt=1\n# then press ENTER:\nplymouth watch-keystroke > /dev/null\nread x < /dev/console")
        stage(self.root, "filesystem")
        stage(self.root, "filesystem")
        self.assertEqual(f.read_text().count("timeout 60"), 2)

    def test_dark_and_light(self):
        image = self.root/"a b.jpg"
        image.touch()
        run = Mock()
        wallpaper(image, run)
        self.assertEqual([c.args[0][-2:] for c in run.call_args_list],
                         [[key, image.as_uri()] for key in ("picture-uri", "picture-uri-dark")])

    @patch.dict("os.environ", WAYLAND_DISPLAY="wayland-0")
    @patch("fusion.Path.is_file", Mock(return_value=True))
    def test_session(self):
        spawn = Mock()
        running = Mock(stdout="Session:\tRUNNING")
        android_session(Mock(return_value=running), spawn)
        spawn.assert_not_called()
        android_session(Mock(side_effect=[Mock(stdout="Session: STOPPED"), running]), spawn, Mock())
        spawn.assert_called_once()

    def test_realtek(self):
        from inspect_alpha import realtek
        device = self.root/"1-3"
        device.mkdir()
        (device/"idVendor").write_text("0bda\n")
        (device/"idProduct").write_text("f192\n")
        self.assertIn("unbound", next(realtek(self.root, self.root)))
        interface = self.root/"1-3:1.0"
        (interface/"net/wlan0").mkdir(parents=True)
        (interface/"driver").symlink_to("rtl8xxxu")
        (self.root/"rtlwifi").mkdir()
        (self.root/"rtlwifi/rtl8192fufw.bin.zst").touch()
        report = next(realtek(self.root, self.root))
        for expected in ("rtl8xxxu", "wlan0", "present"):
            self.assertIn(expected, report)

    def test_partition_tables(self):
        from inspect_alpha import inventory
        for table in ("gpt", "dos"):
            parts = [dict(type="part", path="/dev/test"+str(i), size="1G", fstype=fs)
                     for i, fs in enumerate(("ntfs", "vfat", "ext4"))]
            disk = dict(type="disk", path="/dev/test", size="4G", pttype=table, children=parts)
            parent, windows, esp, root = inventory([disk])
            self.assertIn(table, parent[-1])
            self.assertIn("protected", windows[-1])
            self.assertIn("protected", esp[-1])
            self.assertIn("unconfirmed", root[-1])
