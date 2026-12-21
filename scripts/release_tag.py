"""Check the GitHub tag event and prepare Windows and Linux release notes."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import set_version


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def checked_commit(tag, event_sha, version):
    if tag != "v" + version:
        raise ValueError(f"Expected tag v{version}, received {tag!r}")
    if not re.fullmatch(r"[0-9a-f]{40}", event_sha):
        raise ValueError("Expected a full GitHub push SHA")

    # Peel annotated and lightweight tags to the same kind of object.
    head = git("rev-parse", "--verify", "HEAD")
    for ref in (event_sha, "refs/tags/" + tag):
        if git("rev-parse", "--verify", ref + "^{commit}") != head:
            raise ValueError("Tag, push and checkout must identify the same commit")
    try:
        git("merge-base", "--is-ancestor", head, "refs/remotes/origin/custom-pack")
    except subprocess.CalledProcessError as error:
        raise ValueError("Cannot confirm that the commit belongs to custom-pack") from error
    return head


def release_notes(changelog, version):
    heading = set_version.HEADING.search(changelog)
    if not heading or heading[1] != version:
        raise ValueError("First numbered changelog section does not match the release")
    section = changelog[heading.end():].partition("\n")[2]
    notes = re.split(r"(?m)^##[ \t]+", section, maxsplit=1)[0].strip()
    notes = notes.removesuffix("The following entries preserve the upstream VODKA history.").strip()
    if not notes:
        raise ValueError("Fill in the changelog before tagging this version")

    root = f"https://github.com/lugS0/six-vodka/blob/v{version}"
    return (
        f"{notes}\n\n## Windows x64\n\n"
        "Download **vodka-win64.zip** and verify it against **SHA256SUMS.txt**. "
        f"[Extract the archive and open the launcher]({root}/docs/installation.md#first-launch) "
        "with an internet connection. It downloads the recommended components on first use.\n\n"
        "## Linux x86-64 (experimental)\n\n"
        "Download **vodka-linux-x86_64.tar.gz** and verify it against **SHA256SUMS.txt**. "
        f"Follow the [Linux setup guide]({root}/linux/README.md#desktop-quick-start) to run "
        "the native launcher with Proton or Wine and install the shader compiler.\n\n"
        "Six Mods are optional and distributed separately for both packages.\n"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preview", action="store_true", help="show local notes without a tag or any writes")
    parser.add_argument("tag", nargs="?")
    parser.add_argument("sha", nargs="?")
    args = parser.parse_args()
    try:
        version = set_version.synchronize(ROOT)
        notes = release_notes((ROOT / "CHANGELOG.md").read_text("utf-8"), version)
        if args.preview:
            if args.tag or args.sha:
                parser.error("--preview takes no tag or SHA")
            sys.stdout.buffer.write(notes.encode("utf-8"))
            return
        if not args.tag or not args.sha:
            parser.error("supply the pushed tag and SHA, or use --preview")
        commit = checked_commit(args.tag, args.sha, version)
        dist = ROOT / "dist"
        dist.mkdir(exist_ok=True)
        (dist / "release-notes.md").write_text(notes, encoding="utf-8", newline="\n")
        if "GITHUB_OUTPUT" in os.environ:
            with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
                print("commit=" + commit, file=output)
        print(f"Validated {args.tag} at {commit}")
    except (OSError, ValueError, TypeError, KeyError, subprocess.CalledProcessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
