import unittest
from unittest.mock import Mock, patch
from tempfile import TemporaryDirectory
from pathlib import Path

import fusion
from inspect_alpha import inventory


class Tools(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def file(self, ext):
        p = self.root / ("a & b." + ext)
        p.touch()
        return p.resolve()

    def test_formats(self):
        for ext, tool in zip(("EXE", "msi", "APK", "deb", "flatpak", "FlatpakRef"),
                             ("wine", "wine", "waydroid", "gdebi-gtk", "flatpak", "flatpak")):
            with self.subTest(ext=ext):
                p = self.file(ext)
                args = fusion.plan(p)[2]
                self.assertEqual((args[0], args[-1]), (tool, str(p)))
        p = self.file("AppImage")
        self.assertEqual(fusion.plan(p)[2], [str(p)])

    def test_prefix_isolation(self):
        self.assertNotEqual(fusion.plan(self.file("exe"))[3], fusion.plan(self.file("msi"))[3])

    def test_wine_management_targets_initialized_fusion_prefix(self):
        prefix = self.root / "initialized"
        (prefix / "drive_c").mkdir(parents=True)
        (prefix / "installer-name").write_text("Setup.exe")
        alias = self.root / "alias"
        alias.symlink_to(prefix, target_is_directory=True)
        with patch("fusion.wine_directory", return_value=self.root):
            self.assertEqual(fusion.wine_prefixes(), [("Setup.exe", prefix)])
            self.assertEqual(fusion.wine_management_command(prefix),
                             (["wine", "uninstaller"], {"WINEPREFIX": str(prefix)}))
            with self.assertRaises(ValueError):
                fusion.wine_management_command(alias)

    @patch("fusion.runtime_command")
    def test_android_inventory_and_remove_verification(self, command):
        status = "Session:\tRUNNING\nContainer:\tRUNNING\n"
        listing = "Name: Calculator\npackageName: org.android.calculator\ncategories:\n"
        command.side_effect = [status, listing]
        self.assertEqual(fusion.android_apps(), (status.strip(), [("org.android.calculator", "Calculator")]))
        command.side_effect = ["", status, listing]
        with self.assertRaisesRegex(RuntimeError, "still reports"):
            fusion.android_remove("org.android.calculator")
        command.side_effect = ["", status, ""]
        fusion.android_remove("org.android.calculator")

    def test_cancel(self):
        run = Mock()
        for ext in fusion.ROUTES:
            with patch("fusion.os.access", return_value=True):
                self.assertFalse(fusion.launch(self.file(ext[1:]), Mock(return_value=False), run, bool))
        run.assert_not_called()

    def test_missing(self):
        with self.assertRaises(RuntimeError):
            fusion.launch(self.file("apk"), None, None, lambda _: None)

    def test_confirmation_is_required(self):
        run = Mock()
        with self.assertRaisesRegex(ValueError, "confirmation"):
            fusion.launch(self.file("AppImage"), None, run, bool)
        run.assert_not_called()

    def test_changed_installer_requires_another_review(self):
        run = Mock()
        path = self.file("AppImage")

        def replace_and_accept(*_):
            replacement = self.root / "replacement"
            replacement.write_bytes(b"different installer")
            replacement.replace(path)
            return True

        with self.assertRaisesRegex(ValueError, "changed during review"):
            fusion.launch(path, replace_and_accept, run, bool)
        run.assert_not_called()

    def test_reject(self):
        with self.assertRaises(ValueError):
            fusion.plan(self.file("exe.sh"))

    @patch("fusion.android_session")
    def test_consent(self, session):
        run = Mock()
        p = self.file("apk")
        fusion.launch(p, Mock(return_value=True), run, bool)
        session.assert_called_once()
        self.assertEqual(run.call_args.args[0], ["waydroid", "app", "install", str(p)])
        self.assertNotIn("shell", run.call_args.kwargs)

    def test_disks(self):
        disk = dict(type="disk", path="/dev/sda", size="32G", model="A")
        part = dict(type="part", path="/dev/sda1", size="8G", fstype="ext4")
        rows = list(inventory([dict(disk, children=[part]), dict(disk, path="/dev/nvme0n1")]))
        self.assertEqual(len(rows), 3)
        self.assertIn("Linux", rows[1][-1])
        for extra in (dict(mountpoints=["/"]), dict(fstype="vfat"), dict(fstype="ntfs"),
                      dict(fstype="crypto_LUKS"), dict(type="raid1"), dict(fstype="LVM2_member")):
            self.assertIn("protected", next(inventory([dict(part, **extra)]))[-1])
