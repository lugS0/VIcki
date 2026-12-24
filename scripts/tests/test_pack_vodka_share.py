"""Run with python scripts/tests/test_pack_vodka_share.py on Windows. Uses synthetic inputs only."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
import zipfile


SCRIPTS = Path(__file__).resolve().parents[1]
CORE = "VIcki/target/release/vicki.exe"
GUI = "VIcki/launcher/src-tauri/target/x86_64-pc-windows-msvc/release/larp-launcher.exe"
MSVC = "VIcki/target/x86_64-pc-windows-msvc/release/vicki.exe"
UPSTREAM_GUI = "VIcki/target/launcher/release/larp-launcher.exe"
SHADER = "0123456789abcdef.compute.dxil"


class SharePackage(unittest.TestCase):
    def put(self, name, data=b"fixture"):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    def binary(self, path, stamp):
        self.put(path, f"MZ\0VODKA-BUILD-ID:{stamp};".encode())

    def git(self, *args):
        return subprocess.check_output(["git", "-C", self.root / "VIcki", *args], text=True).strip()

    def commit(self, *paths):
        self.git("add", "--", *paths)
        self.git("-c", "user.name=Fixture", "-c", "user.email=test@example.invalid", "-c", "core.hooksPath=NUL",
                 "commit", "--no-gpg-sign", "-qm", "fixture")
        return self.git("rev-parse", "HEAD")

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="VIcki share ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.zip = self.root / "dist/vicki-share-amd-nvidia.zip"
        for path in ("pack-vodka-share.cmd", "pack-vodka-share.ps1", "vodka-share-inputs.ps1"):
            self.put("VIcki/scripts/" + path, (SCRIPTS / path).read_bytes())
        self.git("init", "-q")
        self.put("VIcki/src/main.rs")
        head = self.commit("src/main.rs")
        self.current = head[:7] + "-v081-20261219T2035Z"
        self.older = head[:12] + "-20261219101010"
        self.binary(CORE, self.current)
        self.binary(GUI, self.current)
        for file in ("README.md", "LICENSE", "CHANGELOG.md", "scripts/get-runtimes.ps1",
                     "linux/README.md", "linux/run.sh", "linux/setup.sh", "linux/common.sh",
                     "launcher/public/keymap-vodka-pc.xml", "crates/larp-overlay/assets/OFL.txt",
                     "docs/asset-mods-notice.txt",
                     "crates/larp-gpu/d3d12ma/LICENSE.txt", "crates/larp-gpu/d3d12ma/NOTICES.txt",
                     "crates/larp-gpu/src/nis/LICENSE.txt", "crates/larp-ultrawide/CREDITS.txt",
                     "crates/larp-gpu/src/retired_shaders.rs", "shaders/replace/" + SHADER.replace(".dxil", ".hlsl"),
                     "target/shader-replace/" + SHADER):
            self.put("VIcki/" + file)
        for file in ("SDL3.dll", "bindings.ini", "D3D12/D3D12Core.dll", "dlss/nvngx_dlss.dll",
                     "fsr/amd.dll", "xess/intel.dll", "mods/mod.dll", "D3D12/MODS/test.dll",
                     "D3D12/vickimod_core.dll", "D3D12/plugin.ASI.disabled", "dlss/vickimod/data.json",
                     "xess/plugins/test.asi", "dlss/vicki.mods", "D3D12/vehicle-textures.vickimod", "shader-replace/obsolete.dxil"):
            self.put("vodka-runtime/" + file)
        digest = hashlib.sha256(SHADER.encode() + b"\0" + hashlib.sha256(b"fixture").digest()).hexdigest()
        self.put("VIcki/launcher/src-tauri/src/pcsetup.rs", f'const SHADER_PACK_SHA256: &str = "{digest}";'.encode())

    def pack(self, *args, error=None):
        env = os.environ.copy()
        env.pop("CARGO_TARGET_DIR", None)
        result = subprocess.run(["cmd.exe", "/d", "/c", r"VIcki\scripts\pack-vodka-share.cmd", *args], cwd=self.root,
                                env=env, capture_output=True, text=True, timeout=45)
        log = result.stdout + result.stderr
        if error:
            self.assertNotEqual(result.returncode, 0, log)
            self.assertIn(error, log)
        else:
            self.assertEqual(result.returncode, 0, log)

    def test_select_newest_pair_and_exclude_mods(self):
        # Write the older pair last to catch selection by file timestamp.
        self.binary(MSVC, self.older)
        self.binary(UPSTREAM_GUI, self.older)
        for flags in ((), ("-CoreOnly",), ("-Full",)):
            with self.subTest(flags=flags):
                self.pack(*flags)
                with zipfile.ZipFile(self.zip) as z:
                    self.assertIsNone(z.testzip())
                    for exe in ("vicki.exe", "vicki-launcher.exe"):
                        self.assertIn(self.current.encode(), z.read("vicki-runtime/" + exe))
                    self.assertIn("vicki-runtime/shader-replace/" + SHADER, z.namelist())
                    self.assertEqual(z.read("vicki-runtime/licenses/VISE-asset-mods.txt"), b"fixture")
                    self.assertNotRegex("\n".join(z.namelist()), r"(?i)/mods/|vickimod|vicki\.mods|\.asi|obsolete")
                    self.assertEqual("vicki-runtime/xess/intel.dll" in z.namelist(), flags == ("-Full",))
        self.pack("-VickiExePath", MSVC)
        with zipfile.ZipFile(self.zip) as z:
            self.assertIn(self.older.encode(), z.read("vicki-runtime/vicki-launcher.exe"))

    def test_reject_unpaired_or_stale_build_and_keep_zip(self):
        self.put("dist/vicki-share-amd-nvidia.zip", b"previous")
        self.binary(GUI, self.older)
        self.pack(error="No matching runtime")
        for stamp in ("000000000000-20261219123456", "dev"):
            self.binary(GUI, stamp)
            self.binary(CORE, stamp)
            self.pack(error="No matching runtime")
        self.assertEqual(self.zip.read_bytes(), b"previous")

    def test_runtime_fallback_and_shader_mismatch(self):
        self.binary(CORE, "dev")
        self.binary("vodka-runtime/vicki.exe", self.current)
        self.pack()
        self.put("VIcki/target/shader-replace/" + SHADER, b"stale")
        self.pack(error="No shader pack matches")

    def test_ambiguous_builds_require_an_explicit_choice(self):
        same_time = self.current.replace("v081", "other")
        self.binary(MSVC, same_time)
        self.binary(UPSTREAM_GUI, same_time)
        self.pack(error="Multiple builds match")
        self.pack("-VickiExePath", CORE, "-LauncherExePath", UPSTREAM_GUI, error="No matching runtime")
        self.assertFalse(self.zip.exists())

    def test_packer_and_ignore_changes_preserve_the_build_until_sources_change(self):
        self.commit("scripts/pack-vodka-share.cmd", "scripts/pack-vodka-share.ps1")
        self.commit("scripts/vodka-share-inputs.ps1")
        self.put("VIcki/.gitignore", b"/mods/\n")
        packager = self.commit(".gitignore")
        self.pack()
        with zipfile.ZipFile(self.zip) as z:
            info = z.read("vicki-runtime/BUILD.txt").decode()
            self.assertIn("Build ID: " + self.current, info)
            self.assertIn("Packager commit: " + packager, info)
            self.assertIn("Build: #1", info)
        self.put("VIcki/src/main.rs", b"changed")
        self.commit("src/main.rs")
        self.pack(error="No matching runtime")


if __name__ == "__main__":
    unittest.main(verbosity=2)
