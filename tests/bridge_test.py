import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch
spec = importlib.util.spec_from_file_location("bridge", Path(__file__).resolve().parents[1] / "compat" / "LOL_Sound_manager.py")
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)
class BridgeTests(unittest.TestCase):
    def test_handoff_payload(self):
        with patch.object(bridge, "_call", return_value={"ok": True}) as call:
            self.assertTrue(bridge.handoff_main_sound("X", 100, 200)["ok"])
            self.assertEqual(call.call_args.args[1], "/api/main-handoff")
            self.assertEqual(call.call_args.args[2]["cut_delay_ms"], 100)
    def test_lifecycle_epoch_is_encoded(self):
        with patch.object(bridge, "_call", return_value={"ok": True}) as call:
            bridge.get_lifecycle_events(1, 30000, "a&b")
            self.assertIn("epoch=a%26b", call.call_args.args[1])
            self.assertEqual(call.call_args.kwargs["timeout"], 31)
    def test_redirect_refused(self):
        import urllib.request
        req = urllib.request.Request("http://127.0.0.1:18787/api/health")
        self.assertIsNone(bridge._NoRedirect().redirect_request(req, None, 302, "Found", {}, "https://example.invalid/"))
    def test_jsonc_configuration(self):
        raw = r'{"paths":{"url":"http://127.0.0.1/a","file":"D:\\music"}/*keep*/,"server":{"port":18787}}'
        parsed = bridge._parse_jsonc(raw)
        self.assertEqual(parsed["paths"]["url"], "http://127.0.0.1/a")
        self.assertEqual(parsed["paths"]["file"], r"D:\music")
    def test_not_owned(self):
        with patch.object(bridge, "shutdown_service") as stop:
            self.assertTrue(bridge.shutdown_service_if_owned()["skipped"])
            stop.assert_not_called()
if __name__ == "__main__":
    unittest.main()
