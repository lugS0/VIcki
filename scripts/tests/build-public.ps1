#requires -Version 5.1
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\build-public.ps1"

$tests = @'
import unittest
from unittest.mock import patch

class PublicZip(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="VIckiMOD public ZIP ")
        self.addCleanup(folder.cleanup)
        self.repo = Path(folder.name)
        self.dist = self.repo / "dist"
        self.tree = self.dist / "vicki-win64"
        self.revision = "a" * 40
        self.marker = "aaaaaaaaaaaa-20261216112233"
        for name in STATIC:
            for root in (self.repo, self.tree):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"fixture")
        for name in TOOLS:
            (self.tree / name).write_bytes(f"inert VODKA-BUILD-ID:{self.marker};".encode())
        fingerprint = hashlib.sha256()
        for name in (OD.replace("nvidia-od/", ""), OD):
            path = self.tree / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(name.encode())
            fingerprint.update(path.relative_to(self.tree / "shader-replace").as_posix().encode()
                               + b"\0" + bytes.fromhex(proof.sha(path)))
        pin = self.repo / "launcher/src-tauri/src/pcsetup.rs"
        pin.parent.mkdir(parents=True)
        pin.write_text(f'const SHADER_PACK_SHA256: &str = "{fingerprint.hexdigest()}";', "ascii")
        self.pack()

    def pack(self, extra=None):
        with zipfile.ZipFile(self.dist / ZIP, "w") as z:
            for path in proof.tree(self.tree):
                z.write(path, path.relative_to(self.tree).as_posix())
            if extra:
                z.writestr(extra, b"" if extra.endswith("/") else b"extra")
        (self.dist / "SHA256SUMS.txt").write_text(f"{proof.sha(self.dist / ZIP)}  {ZIP}\n", "ascii")

    def check(self):
        return check_public(self.repo, self.dist, self.revision, "1.0.0-rc.1")

    def test_portable_without_installer(self):
        self.assertEqual(self.check()["buildId"], self.marker)
        (self.dist / SETUP).write_bytes(b"old")
        with self.assertRaisesRegex(ValueError, "ZIP-only"):
            self.check()

    def test_fresh_build_requires_the_requested_id_and_clean_sources(self):
        changes = "?? launcher/src-tauri/icons/icon-2.png"
        def fake_git(*args):
            return self.revision if args[0] == "rev-parse" else changes
        output = self.repo / "outputs"
        with patch.dict(os.environ, GITHUB_OUTPUT=str(output)), \
                patch.dict(globals(), REPO=self.repo, git=fake_git), patch("builtins.print"), \
                patch.object(set_version, "synchronize", return_value="1.0.0-rc.1"):
            self.assertEqual(verify_public("check"), 0)
            self.assertFalse(output.exists())
            self.assertEqual(verify_public(self.marker), 0)
            with self.assertRaisesRegex(ValueError, "unexpected build ID"):
                verify_public("aaaaaaaaaaaa-20261216112234")
            changes = " M launcher/src-tauri/icons/icon-2.png"
            with self.assertRaisesRegex(ValueError, "checkout changed"):
                verify_public(self.marker)
        self.assertEqual(output.read_bytes(), f"build_id={self.marker}\n".encode())

    def test_reject_extras_even_with_new_checksums(self):
        for extra in ("mods/", "mods/vickimod_core.dll", "a.asi", "D3D12/D3D12Core.dll", "SDL3.dll",
                      "launcher-config.json", "cache/old.bin", "data/save", "log.txt", "vicki.EXE"):
            with self.subTest(extra=extra), self.assertRaisesRegex(ValueError, "allowlist|directory|unsafe ZIP"):
                self.pack(extra)
                self.check()

    def test_stale_pair_or_source(self):
        with self.assertRaisesRegex(ValueError, "commit mismatch"):
            self.revision = "b" * 40
            self.check()
        self.revision = "a" * 40
        (self.tree / "vicki.exe").write_bytes(b"VODKA-BUILD-ID:aaaaaaaaaaaa-20261216112234;")
        self.pack()
        with self.assertRaisesRegex(ValueError, "mixed build IDs"):
            self.check()

    def test_reject_builder_paths_in_either_program(self):
        for name, value in (("vicki.exe", str(self.repo).encode()),
                            ("vicki-launcher.exe", self.repo.as_posix().upper().encode("utf-16le"))):
            binary = self.tree / name
            original = binary.read_bytes()
            binary.write_bytes(original + value)
            self.pack()
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "local build path in " + name):
                self.check()
            binary.write_bytes(original)

    def test_changed_shader(self):
        (self.tree / OD).write_bytes(b"stale")
        self.pack()
        with self.assertRaisesRegex(ValueError, "fingerprint"):
            self.check()

    def test_mismatched_folder_and_archive(self):
        (self.tree / "README.md").write_bytes(b"stale")
        with self.assertRaisesRegex(ValueError, "package changed"):
            self.check()
        self.pack()
        with self.assertRaisesRegex(ValueError, "stale copy"):
            self.check()

    def test_checksum_failure(self):
        with (self.dist / ZIP).open("ab") as archive:
            archive.write(b"changed")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            self.check()

unittest.main(argv=["build-public"], verbosity=2)
'@
Invoke-Proof $publicAdapter $tests
