import os, sys, tempfile, unittest, time, subprocess
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "alpha-native"))
import metrics as m


class TestMonitor(unittest.TestCase):
    def test_sample(self):
        sampler = m.Sampler()
        self.assertIsNone(sampler.sample()[0]["CPU"])
        time.sleep(0.25)
        values, details, rows = sampler.sample()
        self.assertIn(os.getpid(), [r[1] for r in rows])
        for k in ("CPU", "Memory"):
            self.assertTrue(0 <= values[k] <= 100)
        self.assertTrue(details["Network"])
        if m.ps.sensors_battery() is None:
            self.assertIsNone(values["Battery"])
        print(values)

    def test_control(self):
        with self.assertRaises(PermissionError):
            m.control(m.key(m.ps.Process()))
        with subprocess.Popen(["sleep", "4"]) as p:
            with self.assertRaises(PermissionError):
                m.control((p.pid, 0))
            m.control(m.key(m.ps.Process(p.pid)), True)
            m.control(m.key(m.ps.Process(p.pid)))
            self.assertEqual(p.wait(timeout=2), -15)
