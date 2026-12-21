"""Exercise the release preflight offline, without writing Git refs."""
from contextlib import redirect_stdout
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import call, patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))
import release_tag as release

SHA = "a" * 40
OTHER = "b" * 40


class ReleaseTag(unittest.TestCase):
    def test_tag_and_event_must_resolve_to_the_checkout_on_custom_pack(self):
        for version in ("1.0.0", "1.0.0-rc.2", "1.2.0-beta.5"):
            tag = "v" + version
            with self.subTest(tag=tag), patch.object(release, "git", side_effect=[SHA, SHA, SHA, ""]) as git:
                self.assertEqual(release.checked_commit(tag, OTHER, version), SHA)
                self.assertEqual(git.call_args_list, [
                    call("rev-parse", "--verify", "HEAD"),
                    call("rev-parse", "--verify", OTHER + "^{commit}"),
                    call("rev-parse", "--verify", "refs/tags/" + tag + "^{commit}"),
                    call("merge-base", "--is-ancestor", SHA, "refs/remotes/origin/custom-pack"),
                ])

    def test_unrelated_or_malformed_tag_fails_before_git(self):
        with patch.object(release, "git") as git:
            for tag in ("1.0.0", "V1.0.0", "v0.8.1", "v1.0.0-rc.1", "v1.0.0/other"):
                with self.subTest(tag=tag), self.assertRaisesRegex(ValueError, "Expected tag"):
                    release.checked_commit(tag, SHA, "1.0.0")
            with self.assertRaisesRegex(ValueError, "SHA"):
                release.checked_commit("v1.0.0", "HEAD", "1.0.0")
            git.assert_not_called()

    def test_moved_or_unmerged_tag(self):
        failure = subprocess.CalledProcessError(1, "git")
        for answers, message in (([SHA, OTHER], "same commit"), ([SHA, SHA, OTHER], "same commit"),
                                 ([SHA, SHA, SHA, failure], "custom-pack")):
            with patch.object(release, "git", side_effect=answers), self.assertRaisesRegex(ValueError, message):
                release.checked_commit("v1.0.0", SHA, "1.0.0")

    def test_notes_preserve_markdown_and_exclude_old_versions(self):
        text = ("# Changelog\n\n## 1.0.0-rc.1 - Six VODKA\n\n### Controls\n\n- A → B\n\n"
                "The following entries preserve the upstream VODKA history.\n\n## 0.8.1\nOld notes")
        notes = release.release_notes(text, "1.0.0-rc.1")
        self.assertIn("### Controls\n\n- A → B", notes)
        self.assertIn("/blob/v1.0.0-rc.1/docs/installation.md", notes)
        self.assertIn("vodka-win64.zip", notes)
        self.assertIn("vodka-linux-x86_64.tar.gz", notes)
        self.assertIn("/blob/v1.0.0-rc.1/linux/README.md#desktop-quick-start", notes)
        self.assertIn("Proton or Wine", notes)
        self.assertNotIn("Old notes", notes)
        self.assertNotIn("upstream VODKA history", notes)

    def test_do_not_publish_empty_or_stale_notes(self):
        for text in ("## 1.0.0 - Six VODKA\n\n## 0.8.1\nOld", "## 0.8.1\nOld", "# Changelog"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                release.release_notes(text, "1.0.0")

    def test_write_notes_and_output_only_after_validation(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for name in release.set_version.FILES:
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(release.ROOT / name, root / name)
            version = release.set_version.synchronize(root, "7.6.5-rc.3")
            changelog = root / "CHANGELOG.md"
            changelog.write_text(changelog.read_text("utf-8").replace(
                "## " + version + " - Six VODKA", "## " + version + " - Six VODKA\n\nFirst → Last"), "utf-8")
            out = root / "output"
            with patch.object(release, "ROOT", root), patch.dict(os.environ, GITHUB_OUTPUT=str(out)), \
                    patch.object(sys, "argv", ["release_tag.py", "v" + version, SHA]), \
                    patch.object(release, "git", side_effect=[SHA, SHA, SHA, ""]), redirect_stdout(io.StringIO()):
                release.main()
            self.assertEqual(out.read_text("utf-8"), "commit=" + SHA + "\n")
            self.assertTrue((root / "dist/release-notes.md").read_text("utf-8").startswith("First → Last\n"))


if __name__ == "__main__":
    unittest.main(verbosity=2)
