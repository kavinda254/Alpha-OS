import unittest
from unittest.mock import Mock
from alpha_power import available, select

LIST = "* balanced:\n    Driver: placeholder\n  power-saver:\n"


class PowerTests(unittest.TestCase):
    def test_profiles(self):
        self.assertEqual(available(LIST), {"balanced", "power-saver"})

    def test_unsupported(self):
        command = Mock(return_value=LIST)
        with self.assertRaises(ValueError):
            select("performance", command)
        command.assert_called_once_with("list")

    def test_switch(self):
        command = Mock(side_effect=[LIST, "", "power-saver"])
        select("power-saver", command)
        self.assertEqual([c[0] for c in command.call_args_list],
                         [("list",), ("set", "power-saver"), ("get",)])

    def test_reverted(self):
        with self.assertRaises(RuntimeError):
            select("balanced", Mock(side_effect=[LIST, "", "power-saver"]))
