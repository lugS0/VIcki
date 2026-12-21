"""Check or update Six VODKA metadata with Python 3.11+. No builds, tags or Git writes."""
import argparse
import json
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parents[1]
NUMBER = r"(?:0|[1-9][0-9]*)"
VERSION = re.compile(rf"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-(?:beta|rc)\.{NUMBER})?")
CARGO = {
    "apps/larp/Cargo.toml": "larp",
    "Cargo.lock": "larp",
    "launcher/src-tauri/Cargo.toml": "larp-launcher",
    "launcher/src-tauri/Cargo.lock": "larp-launcher",
}
JSON = ("launcher/package.json", "launcher/src-tauri/tauri.conf.json")
FILES = ("version.toml", *CARGO, *JSON, "CHANGELOG.md")
HEADING = re.compile(r"(?m)^##[ \t]+([0-9]\S*)")


def validate_version(version):
    if not isinstance(version, str) or not VERSION.fullmatch(version):
        raise ValueError(f"Expected X.Y.Z, X.Y.Z-beta.N or X.Y.Z-rc.N, got {version!r}")
    return version


def metadata(text):
    data = tomllib.loads(text)
    if data["project"]["name"] != "Six VODKA" or data["upstream"]["name"] != "VODKA":
        raise ValueError("Unexpected project or upstream name in version.toml")
    validate_version(data["upstream"]["version"])
    if not re.fullmatch(rf"{NUMBER}(?:\.{NUMBER}){{3}}", data["compatibility"]["game"]):
        raise ValueError("Expected a four-part game version in version.toml")
    return validate_version(data["project"]["version"])


def package_version(text, name):
    packages = tomllib.loads(text)["package"]
    if isinstance(packages, dict):
        packages = [packages]
    matches = [pkg["version"] for pkg in packages if pkg["name"] == name]
    if len(matches) != 1:
        raise ValueError(f"Expected one {name} package")
    return matches[0]


def replace_version(text, pattern, version):
    matches = list(re.finditer(pattern, text, re.MULTILINE))
    if len(matches) != 1:
        raise ValueError("Expected one editable version field")
    start, end = matches[0].span(1)
    return text[:start] + version + text[end:]


def replace_toml(text, section, version, package=None):
    # Only edit the named package. Other crates can have the very same version.
    parts = re.split(r"(?m)(?=^\[)", text)
    candidates = [
        i for i, part in enumerate(parts)
        if part.partition("\n")[0].strip() == section
        and (package is None or re.search(rf'^name\s*=\s*"{re.escape(package)}"\s*$', part, re.MULTILINE))
    ]
    if len(candidates) != 1:
        raise ValueError(f"Cannot locate a unique {section} for {package or 'project'}")
    i = candidates[0]
    parts[i] = replace_version(parts[i], r'^version[ \t]*=[ \t]*"([^"]+)"', version)
    return "".join(parts)


def validate(files):
    version = metadata(files["version.toml"])
    found = {path: package_version(files[path], name) for path, name in CARGO.items()}
    found.update({path: json.loads(files[path])["version"] for path in JSON})
    headings = HEADING.findall(files["CHANGELOG.md"])
    if headings.count(version) > 1:
        raise ValueError(f"Duplicate changelog entry for {version}")
    found["CHANGELOG.md"] = headings[0] if headings else None
    stale = [path for path, value in found.items() if value != version]
    if stale:
        raise ValueError(f"Expected {version} in " + ", ".join(stale))
    return version


def synchronize(root, requested=None):
    # Read and validate every proposed change before writing any file. Preserve
    # line endings and formatting, including Cargo's generated dependency records.
    files = {path: (root / path).read_bytes().decode("utf-8") for path in FILES}
    if requested is None:
        return validate(files)
    version = validate_version(requested.removeprefix("v"))
    metadata(files["version.toml"])
    updated = files.copy()
    updated["version.toml"] = replace_toml(files["version.toml"], "[project]", version)
    for path, name in CARGO.items():
        section = "[[package]]" if path.endswith(".lock") else "[package]"
        updated[path] = replace_toml(files[path], section, version, name)
    for path in JSON:
        updated[path] = replace_version(files[path], r'^[ \t]*"version"[ \t]*:[ \t]*"([^"]+)"', version)

    history = files["CHANGELOG.md"]
    first = HEADING.search(history)
    if not first:
        raise ValueError("Missing version heading in CHANGELOG.md")
    if first[1] != version:
        if version in HEADING.findall(history):
            raise ValueError(f"CHANGELOG.md already contains {version} in its history")
        newline = "\r\n" if "\r\n" in history else "\n"
        heading = f"## {version} - Six VODKA{newline}{newline}"
        updated["CHANGELOG.md"] = history[:first.start()] + heading + history[first.start():]

    validate(updated)
    written = []
    try:
        for path, content in updated.items():
            if content != files[path]:
                written.append(path)
                (root / path).write_bytes(content.encode("utf-8"))
    except OSError:
        for path in reversed(written):
            (root / path).write_bytes(files[path].encode("utf-8"))
        raise
    return version


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("version", nargs="?", help="Six version, optionally prefixed with v")
    mode.add_argument("--check", action="store_true", help="verify without modifying files")
    args = parser.parse_args()
    try:
        version = synchronize(ROOT, args.version)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(str(error))
    print(f"Six VODKA v{version} versions match.")


if __name__ == "__main__":
    main()
