"""Offline version tests. Use isolated copies of the actual release inputs."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
import set_version as versions


class VersionTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        for name in versions.FILES:
            target = self.root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(versions.ROOT / name, target)

    def snapshot(self):
        return {name: (self.root / name).read_bytes() for name in versions.FILES}

    def test_repo_and_check_mode_are_read_only(self):
        original = self.snapshot()
        version = versions.synchronize(self.root)
        self.assertEqual(versions.synchronize(self.root, "v" + version), version)
        self.assertEqual(self.snapshot(), original)

    def test_bump_preserves_upstream_history_and_unrelated_packages(self):
        previous = versions.synchronize(self.root)
        lock = self.root / "Cargo.lock"
        unrelated = f'[[package]]\r\nname = "unrelated"\r\nversion = "{previous}"\r\n'.encode()
        lock.write_bytes(lock.read_bytes() + b"\r\n" + unrelated)
        metadata = self.root / "version.toml"
        before = tomllib.loads(metadata.read_text("utf-8"))
        history = (self.root / "CHANGELOG.md").read_text("utf-8")
        for version in ("9.8.7-beta.2", "9.8.7-rc.1", "9.8.7"):
            versions.synchronize(self.root, version)
            self.assertEqual(versions.synchronize(self.root), version)
            self.assertTrue(lock.read_bytes().endswith(unrelated))
            after = tomllib.loads(metadata.read_text("utf-8"))
            self.assertEqual(after["upstream"], before["upstream"])
            self.assertEqual(after["compatibility"], before["compatibility"])
        self.assertTrue((self.root / "CHANGELOG.md").read_text("utf-8").endswith(history[history.index("## "):]))
        with self.assertRaisesRegex(ValueError, "already contains"):
            versions.synchronize(self.root, previous)

    def test_invalid_versions_never_write(self):
        original = self.snapshot()
        for version in ("", "v", "01.0.0", "1.0", "1.0.0-beta", "1.0.0-rc.01",
                        "1.0.0+dev", "1.0.0-alpha.1", "1.0.0\n", "v1.0.0-rc.1/other"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                versions.synchronize(self.root, version)
        self.assertEqual(self.snapshot(), original)

    def test_check_catches_independent_drift_in_every_file(self):
        version = versions.synchronize(self.root).encode()
        for name, content in self.snapshot().items():
            path = self.root / name
            path.write_bytes(content.replace(version, b"9.8.7"))
            with self.subTest(name=name), self.assertRaises(ValueError):
                versions.synchronize(self.root)
            path.write_bytes(content)

    def test_bad_late_input_does_not_partially_bump(self):
        (self.root / "launcher/src-tauri/tauri.conf.json").write_text("{}", "utf-8")
        before = self.snapshot()
        with self.assertRaises(ValueError):
            versions.synchronize(self.root, "9.8.7")
        self.assertEqual(self.snapshot(), before)

    @unittest.skipUnless(sys.platform == "win32", "Windows PowerShell entry point")
    def test_wrapper_resolves_its_own_checkout(self):
        scripts = self.root / "scripts"
        scripts.mkdir()
        for name in ("set-version.ps1", "set_version.py"):
            shutil.copyfile(SCRIPTS / name, scripts / name)
        command = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
                   "-File", str(scripts / "set-version.ps1")]
        for arg in ("v9.8.7-rc.2", "-Check"):
            result = subprocess.run([*command, arg], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(versions.synchronize(self.root), "9.8.7-rc.2")


if __name__ == "__main__":
    unittest.main(verbosity=2)
