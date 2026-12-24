"""Offline capture checks. No game, foreground window or saved frames needed."""
import importlib.util
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch
import zlib


SPEC = importlib.util.spec_from_file_location("capture", Path(__file__).with_name("capture.py"))
capture = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(capture)


def decode(png):
    assert png[:8] == b"\x89PNG\r\n\x1a\n"
    offset = 8
    chunks = {}
    for kind in (b"IHDR", b"IDAT", b"IEND"):
        n, tag = struct.unpack_from(">I4s", png, offset)
        assert tag == kind
        offset += 8
        data = png[offset:offset+n]
        assert zlib.crc32(tag + data) == struct.unpack_from(">I", png, offset+n)[0]
        chunks[kind] = data
        offset += n + 4
    assert offset == len(png)
    return struct.unpack_from(">II", chunks[b"IHDR"]), zlib.decompress(chunks[b"IDAT"])


class Frames(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        workspace = Path(temp.name).resolve()
        self.exe = workspace / "vicki-runtime" / "vicki-playground.exe"
        self.exe.parent.mkdir()
        self.exe.touch()
        self.root = workspace / "validation-7d" / "playground"
        self.root.mkdir(parents=True)
        self.sid = "ab" * 16
        self.created = 130000000000000000
        self.identity = Mock(return_value=(self.created, self.exe))
        self.state = dict(session=self.sid, utc_ms=time.time_ns() // 1_000_000)
        self.runtime = dict(session=self.sid, pid=123, created=self.created, automation=True)
        self.write()
        self.png = capture._png(b"\xff\x00\x00\x00\x00\x00\xff\x00", 2, 1)

    def write(self):
        (self.root / "state.json").write_text(json.dumps(self.state))
        (self.root / "runtime.json").write_text(json.dumps(self.runtime))

    def frames(self, n):
        return capture._frames(self.root, self.sid, n, 250, self.identity)

    def test_early_frames_require_matching_managed_record(self):
        (self.root / "state.json").unlink()
        logs = self.root.parent / "logs"
        logs.mkdir()
        managed = logs / "managed.json"
        managed.write_text(json.dumps(self.runtime | {"pid": 77}))
        with self.assertRaises(RuntimeError):
            capture._target(self.root)
        managed.write_text(json.dumps(self.runtime))
        self.assertEqual(capture._target(self.root), (self.sid, 123, self.created))

    def test_pixels_and_blank(self):
        self.assertEqual(decode(self.png), ((2, 1), b"\0\0\0\xff\xff\0\0"))
        with self.assertRaisesRegex(RuntimeError, "solid"):
            capture._png(b"\0\0\0\0\0\0\0\xff", 2, 1)

    def test_options(self):
        for count, delay in [(True, 250), (0, 250), (6, 250), (1.5, 100), (2, 99), (2, 1001)]:
            with self.assertRaisesRegex(RuntimeError, "Invalid capture"):
                capture.capture(self.root, count, delay)

    @patch.object(capture, "window")
    def test_refuse_other_session_or_process(self, window):
        with self.assertRaises(RuntimeError):
            capture._frames(self.root, "00" * 16, 1, 250, self.identity)
        for overrides in ({"automation": False}, {"automation": 1}, {"session": "00" * 16},
                          {"pid": True}, {"created": 1}, {"pid": 2**32}):
            with patch.dict(self.runtime, overrides):
                self.write()
                with self.assertRaises(RuntimeError):
                    self.frames(1)
        for wrong in (None, (self.created + 1, self.exe),
                      (self.created, self.exe.with_name("vicki.exe"))):
            self.write()
            self.identity.return_value = wrong
            with self.assertRaises(RuntimeError):
                self.frames(1)
        self.state["utc_ms"] -= 4000
        self.write()
        with self.assertRaisesRegex(RuntimeError, "fresh"):
            self.frames(1)
        window.assert_not_called()

    @patch.object(capture.time, "sleep")
    @patch.object(capture, "window", return_value=800)
    @patch.object(capture, "_frame")
    def test_sequence(self, frame, window, sleep):
        frame.return_value = self.png
        self.assertEqual(self.frames(5), [self.png] * 5)
        frame.assert_called_with(800, 123, True)
        self.assertEqual(frame.call_count, 5)
        self.assertEqual(sleep.call_count, 4)
        self.assertEqual(self.frames(1), [self.png])
        frame.assert_called_with(800, 123, False)
        window.return_value = None
        with self.assertRaisesRegex(RuntimeError, "unique"):
            self.frames(1)

    @patch.object(capture, "window", return_value=800)
    def test_session_change_discards_entire_sequence(self, window):
        def changed(*args):
            self.runtime["session"] = self.state["session"] = "cd" * 16
            self.write()
            return self.png

        with patch.object(capture, "_frame", side_effect=changed) as frame:
            with self.assertRaises(RuntimeError):
                self.frames(2)
            frame.assert_called_once()

    @unittest.skipUnless(sys.platform == "win32", "Windows memory surfaces")
    def test_win32_surface_and_scaling(self):
        # Exercise real DIB selection, GDI scaling, copy and PNG conversion
        # using a white stripe on black. No HWND is accessed.
        with capture._bitmap(1920, 1080) as (dc, bits):
            capture.c.memset(bits, 255, 1920 * 540 * 4)
            for multiple, expected in [(False, (1280, 720)), (True, (640, 360))]:
                size, pixels = decode(capture._scaled(dc, 1920, 1080, multiple))
                self.assertEqual(size, expected)
                self.assertEqual(pixels[:4], b"\0\xff\xff\xff")
                self.assertEqual(pixels[-3:], b"\0\0\0")

    @unittest.skipUnless(sys.platform == "win32", "Windows helper")
    def test_fake_workspace_denied_by_isolated_worker(self):
        with self.assertRaisesRegex(RuntimeError, "Capture failed"):
            capture.capture(self.root)

    @unittest.skipUnless(sys.platform == "win32", "Windows callback")
    def test_exact_title_window_and_owner(self):
        def enumerate_fake(callback, param):
            return all(callback(n, param) for n in (1, 2, 3))

        def owner(hwnd, out):
            out._obj.value = 777 if hwnd == 1 else 123
            return True

        def rect(hwnd, out):
            out._obj.right, out._obj.bottom = 1920, 1080
            return True

        with (patch.object(capture, "_enum", enumerate_fake), patch.object(capture, "_owner", owner),
              patch.object(capture, "_rect", rect), patch.object(capture, "_visible", return_value=True),
              patch.object(capture, "_prop", side_effect=lambda h, k: h != 2 and k == "larp.wndproc") as prop):
            self.assertEqual(capture.window(123), 3)
            self.assertIsNone(capture.window(222))
            prop.side_effect = lambda h, k: True
            self.assertIsNone(capture.window(123))

    @unittest.skipUnless(sys.platform == "win32", "Windows memory surfaces")
    def test_reassigned_handle_not_captured(self):
        with (patch.object(capture, "_dimensions", side_effect=[(800, 600), None]),
              patch.object(capture, "_minimized", return_value=False),
              patch.object(capture, "_print") as print_window):
            with self.assertRaisesRegex(RuntimeError, "client"):
                capture._frame(800, 123, False)
            print_window.assert_not_called()

    @unittest.skipUnless(sys.platform == "win32", "Windows helper")
    @patch.object(capture.subprocess, "run")
    def test_subprocess_timeout_and_incomplete_output(self, run):
        encoded = struct.pack(">I", len(self.png)) + self.png
        run.return_value = subprocess.CompletedProcess([], 0, stdout=encoded)
        self.assertEqual(capture.capture(self.root), [self.png])
        with self.assertRaises(RuntimeError):
            capture.capture(self.root, 2)
        run.side_effect = subprocess.TimeoutExpired("helper", 1)
        with self.assertRaisesRegex(RuntimeError, "timed out"):
            capture.capture(self.root)


if __name__ == "__main__":
    unittest.main()
