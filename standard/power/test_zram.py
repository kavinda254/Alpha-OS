from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import Mock
import subprocess
from zram import configure


class ZramTests(TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.devices = Path(tmp.name)

    def test_skip(self):
        runner = Mock()
        self.assertFalse(configure(8*1024**2, runner, self.devices))
        (self.devices/"zram1").mkdir()
        self.assertFalse(configure(1024**2, runner, self.devices))
        runner.assert_not_called()

    def test_small_system(self):
        runner = Mock(return_value=Mock(stdout="/dev/zram0\n"))
        self.assertTrue(configure(4*1024**2, runner, self.devices))
        self.assertEqual(runner.call_args_list[1].args[0][-1], "2097152K")
        self.assertEqual(runner.call_args.args[0], ["/usr/sbin/swapon", "--priority", "100", "/dev/zram0"])

    def test_refuse_other_devices(self):
        runner = Mock(return_value=Mock(stdout="/dev/sda"))
        with self.assertRaises(ValueError):
            configure(1024**2, runner, self.devices)
        self.assertEqual(runner.call_count, 2)

    def test_failure(self):
        runner = Mock(side_effect=[None, Mock(stdout="/dev/zram2"),
                                   subprocess.CalledProcessError(1, "mkswap"), None])
        with self.assertRaises(subprocess.CalledProcessError):
            configure(1024**2, runner, self.devices)
        self.assertEqual(runner.call_args.args[0], ["/usr/sbin/zramctl", "--reset", "/dev/zram2"])
