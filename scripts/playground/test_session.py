"""Exercise the lifecycle with a disposable directory and fake launch, build and close calls."""

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("session", Path(__file__).with_name("session.py"))
s = importlib.util.module_from_spec(spec)
spec.loader.exec_module(s)


def write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(value if isinstance(value, bytes) else json.dumps(value).encode())


@unittest.skipUnless(sys.platform == "win32", "Windows-only lifecycle")
class SessionTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.ws = Path(tmp.name).resolve()
        self.profile = self.ws / s.PROFILE
        self.root = self.profile / "playground"
        self.logs = self.profile / "logs"
        self.target = self.ws / "VIckiMOD/target/playground"
        self.save = self.profile / "data/slots/first"
        self.manifest = self.profile / "playground-build.json"
        self.meta = self.root / "runtime.json"
        self.record = dict(pid=142, created=2500, wrapper_pid=141, wrapper_created=2499,
                           session="a" * 32, automation=True, monitor_pid=140)
        for p in self.root, self.logs, self.ws / "stash":
            p.mkdir(parents=True, exist_ok=True)
        self.enterContext(patch.object(s, "WORKSPACE", self.ws))
        self.idle = self.enterContext(patch.object(s, "idle"))
        self.check = self.enterContext(patch.object(s, "check"))
        self.close = self.enterContext(patch.object(s, "_close"))
        self.Popen = self.enterContext(patch.object(s.subprocess, "Popen"))
        write(self.save, b"test save")
        hashes = {}
        for rel in [s.WRAPPER, *s.SCRIPTS, *s.PLUGINS, s.GAME]:
            write(self.ws / rel, rel.encode())
            hashes[rel] = s.digest(self.ws / rel)
        write(self.manifest, hashes)
        self.before = {p: p.read_bytes() for p in [self.manifest, self.save, *(
            self.ws / rel for rel in s.PLUGINS)]}
        tested = []
        for name in s.PLUGINS.values():
            data = (name.encode() + b"A" * 110000)
            if name == "vickimod_core.dll":
                data += s.VALIDATION_MARKER
            write(self.target / "release" / name, data)
            tested.append(hashlib.sha256(data).hexdigest())
        write(self.target / s.RECEIPT, "\n".join(tested).encode())

    def assert_unchanged(self):
        for path, data in self.before.items():
            self.assertEqual(path.read_bytes(), data)

    def process(self, pid):
        return {142: (2500, self.ws / s.GAME), 141: (2499, Path(sys.executable))}.get(pid)

    def test_current_process_identity(self):
        created, path = s.identity(os.getpid())
        self.assertGreater(created, 0)
        self.assertEqual(path, Path(sys.executable))
        for bad in [0, None, -1, 2**32, True, "3"]:
            self.assertIsNone(s.identity(bad))

    def test_other_profile_never_starts_or_stops(self):
        for action in s.ACTIONS:
            with self.assertRaises(RuntimeError):
                s.control(self.ws / "vicki-runtime/playground", action)
        self.Popen.assert_not_called()
        self.close.assert_not_called()

    def test_process_lock_blocks_update_and_backup(self):
        with s.exclusive(self.profile):
            for action in ("update", "backup"):
                with self.assertRaisesRegex(RuntimeError, "active"):
                    s.control(self.root, action)
        self.idle.assert_not_called()
        self.assert_unchanged()

    def test_update_verifies_replacements_and_backup(self):
        write(self.ws / s.SCRIPTS[0], b"new bridge")
        result = s.control(self.root, "update")
        s.verify(self.profile)
        self.check.assert_called_once_with(self.profile)
        backup = self.ws / "stash" / result["backup"]
        for path, data in self.before.items():
            self.assertEqual((backup / path.relative_to(self.profile)).read_bytes(), data)
        for rel, src in s.PLUGINS.items():
            self.assertEqual(s.digest(self.ws / rel), s.digest(self.target / "release" / src))
        self.assertEqual(self.save.read_bytes(), b"test save")
        self.assertEqual(s.read_json(self.manifest), result["updated"])

    def test_optional_camera_host_is_pinned_and_rolled_back(self):
        host = self.ws / s.GAME
        old = host.read_bytes()
        build = self.ws / s.CAMERA_BUILD
        new = b"MZtest vicki_playground_look_v1\0"
        write(build, new)
        sha = s.digest(build)
        with self.assertRaises(RuntimeError):
            s.control(self.root, "start", camera_sha256=sha)
        with self.assertRaisesRegex(RuntimeError, "matching digest"):
            s.control(self.root, "update", camera_sha256="0"*64)
        self.check.side_effect = RuntimeError("preflight")
        with self.assertRaisesRegex(RuntimeError, "preflight"):
            s.control(self.root, "update", camera_sha256=sha)
        self.assertEqual(host.read_bytes(), old)
        self.assert_unchanged()
        self.check.side_effect = None
        result = s.control(self.root, "update", camera_sha256=sha)
        self.assertEqual(host.read_bytes(), new)
        self.assertEqual((self.ws / "stash" / result["backup"] / host.name).read_bytes(), old)
        s.verify(self.profile)

    def test_update_rolls_back_on_failed_preflight(self):
        self.check.side_effect = RuntimeError("preflight")
        with self.assertRaisesRegex(RuntimeError, "preflight"):
            s.control(self.root, "update")
        self.assert_unchanged()

    def test_second_install_failure_restores_first_plugin(self):
        install = s.atomic
        second = self.ws / list(s.PLUGINS)[1]

        def fail(path, data):
            if path == second:
                raise PermissionError("plugin busy")
            install(path, data)

        with patch.object(s, "atomic", side_effect=fail), self.assertRaises(PermissionError):
            s.control(self.root, "update")
        self.assert_unchanged()

    def test_refuse_changed_candidate_or_game(self):
        release = self.target / "release/vickimod_core.dll"
        data = release.read_bytes()
        write(release, data + b"X")
        with self.assertRaisesRegex(RuntimeError, "tested hashes"):
            s.control(self.root, "update")
        write(release, data)
        write(self.ws / s.GAME, b"unexpected runtime")
        with self.assertRaisesRegex(RuntimeError, "Installed binary"):
            s.control(self.root, "update")
        self.assert_unchanged()

    def test_refuse_linked_data(self):
        try:
            os.link(self.save, self.ws / "linked-save")
        except PermissionError:
            # AppContainer may deny creating links even in an isolated temporary directory.
            original = Path.lstat
            attrs = self.save.lstat()
            fake = SimpleNamespace(st_mode=attrs.st_mode, st_nlink=2)
            self.enterContext(patch.object(Path, "lstat",
                                           lambda path: fake if path == self.save else original(path)))
        with self.assertRaisesRegex(RuntimeError, "linked"):
            s.control(self.root, "backup")
        self.assert_unchanged()

    def test_build_requires_passing_tests(self):
        with patch.object(s.subprocess, "run") as run:
            run.side_effect = subprocess.CalledProcessError(1, "cargo")
            with self.assertRaises(subprocess.CalledProcessError):
                s.control(self.root, "build")
            self.assertEqual(run.call_count, 1)
            self.assertIn("--offline", run.call_args.args[0])
            self.assertIn("vickimod-core/validation", run.call_args.args[0])
            self.assertEqual(run.call_args.kwargs["env"]["CARGO_TARGET_DIR"], str(self.target))
            with self.assertRaisesRegex(RuntimeError, "tested hashes"):
                s.control(self.root, "update")
            run.side_effect = None
            result = s.control(self.root, "build")
            self.assertEqual(list(result["built"].values()),
                             (self.target / s.RECEIPT).read_text().split())
        self.assert_unchanged()

    def test_player_core_cannot_be_certified_for_validation(self):
        write(self.target / "release/vickimod_core.dll", b"P" * 110000)
        with patch.object(s.subprocess, "run"), self.assertRaisesRegex(RuntimeError, "validation build"):
            s.control(self.root, "build")
        self.assert_unchanged()

    def test_start_status_and_graceful_stop(self):
        def launch(cmd, **kwargs):
            self.assertEqual(cmd[-1], "--automation")
            self.assertEqual(Path(cmd[-2]), self.ws / s.WRAPPER)
            write(self.meta, self.record)
            return type("Process", (), {"pid": 141, "poll": lambda _: None})()

        self.Popen.side_effect = launch
        with patch.object(s, "identity", side_effect=self.process) as identity:
            self.assertTrue(s.control(self.root, "start")["running"])
            self.assertFalse(s.control(self.root, "status")["ready"])
            for token, age, expected in [("b" * 32, 0, False), ("a" * 32, 5000, False),
                                         ("a" * 32, 100, True)]:
                write(self.root / "state.json", dict(session=token, ready=True, utc_ms=10000 - age))
                with patch.object(s.time, "time", return_value=10):
                    self.assertEqual(s.control(self.root, "status")["ready"], expected)

            def closed(pid):
                write(self.meta, dict(self.record, exit_code=0))
                identity.side_effect = lambda _: None

            self.close.side_effect = closed
            self.assertEqual(s.control(self.root, "stop")["exit_code"], 0)
            self.close.assert_called_once_with(142)
            self.assertFalse(s.control(self.root, "status")["running"])

    def test_no_shutdown_or_restart_of_manually_launched_or_reused_process(self):
        write(self.logs / "managed.json", self.record)
        with patch.object(s, "identity", side_effect=self.process):
            for change in ({"automation": False}, {"created": 0}, {"wrapper_created": 0},
                           {"session": "f" * 32}, {"pid": 1}, {"wrapper_pid": 1}):
                write(self.meta, self.record | change)
                with self.assertRaises(RuntimeError):
                    s.control(self.root, "restart")
        self.close.assert_not_called()
        self.Popen.assert_not_called()

    def test_shutdown_timeout_never_starts_second_copy(self):
        write(self.meta, self.record)
        write(self.logs / "managed.json", self.record)
        with patch.object(s, "identity", side_effect=self.process), \
                patch.object(s.time, "monotonic", side_effect=[0, 91]), \
                self.assertRaisesRegex(RuntimeError, "pending"):
            s.control(self.root, "restart")
        self.close.assert_called_once_with(142)
        self.Popen.assert_not_called()


if __name__ == "__main__":
    unittest.main()
