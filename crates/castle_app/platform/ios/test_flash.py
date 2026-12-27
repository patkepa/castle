import json
import unittest
from argparse import Namespace
from unittest.mock import patch

import flash


def device(kind, transport):
    return {
        "identifier": kind,
        "hardwareProperties": {"deviceType": kind, "reality": "physical", "udid": kind + "-id"},
        "deviceProperties": {"name": "My " + kind},
        "connectionProperties": {"transportType": transport, "pairingState": "paired"},
    }


class FlashTests(unittest.TestCase):
    def setUp(self):
        self.phone = device("iPhone", "wired")
        self.tablet = device("iPad", "localNetwork")
        devices = [device("Watch", "wired"), self.phone, self.tablet]
        self.run = self.enter_patch("flash.run")
        self.run.return_value.stdout = json.dumps({"result": {"devices": devices}})
        self.enter_patch("builtins.print")

    def enter_patch(self, name):
        mock = patch(name)
        self.addCleanup(mock.stop)
        return mock.start()

    def test_picker_retries_and_includes_wireless_alongside_usb(self):
        with patch("builtins.input", side_effect=["0", "bad", "3", "2"]):
            self.assertEqual(flash.select_device("auto", None), self.tablet)

    @patch("flash.sys.platform", "darwin")
    @patch.dict("os.environ", DEVELOPER_DIR="/mock")
    @patch("flash.shutil.which", return_value="/mock/xcodegen")
    @patch("flash.prepare_project")
    def test_selected_device_controls_build_and_launch(self, prepare, _which):
        args = Namespace(family="auto", device=None, team="ABCDEFGHIJ", debug=False)
        for choice, kind in enumerate(["iPhone", "iPad"], 1):
            with self.subTest(kind=kind), patch("builtins.input", return_value=str(choice)):
                flash.flash(args)
                bundle = "app.castle." + kind.lower()
                self.assertEqual(prepare.call_args.args[1:3], (choice, bundle))
                self.run.assert_called_with(
                    "xcrun", "devicectl", "device", "process", "launch",
                    "--device", kind + "-id", bundle,
                )

    def test_cancel_stops_after_discovery(self):
        with patch("builtins.input", return_value="q"), self.assertRaises(SystemExit) as exit:
            flash.select_device("auto", None)
        self.assertEqual(exit.exception.code, 0)
        self.run.assert_called_once()

    def test_explicit_and_family_selection_skip_picker(self):
        with patch("builtins.input", side_effect=AssertionError):
            self.assertEqual(flash.select_device("auto", "my ipad"), self.tablet)
            self.assertEqual(flash.select_device("auto", "iphone-id"), self.phone)
            self.assertEqual(flash.select_device("tablet", None), self.tablet)
            with self.assertRaises(ValueError):
                flash.select_device("mobile", "my ipad")


if __name__ == "__main__":
    unittest.main()
