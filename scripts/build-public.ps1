#requires -Version 5.1
<#
.SYNOPSIS
Build and verify the Windows ZIP for first-run runtime installation. Never publishes.
.PARAMETER CheckOnly
Verify the current dist files against this checkout without rebuilding or launching them.
#>
[CmdletBinding()]
param([switch]$CheckOnly)
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot\lib\Proof.psm1" -Force

$publicAdapter = @'
import hashlib
sys.path.insert(0, str(SCRIPTS))
import set_version

def check_paths(repo, binary):
    data = binary.read_bytes().lower()
    for root in (str(repo), os.getenv("USERPROFILE"), os.getenv("CARGO_HOME")):
        if not root or not Path(root).is_absolute() or Path(root).parent == Path(root):
            continue
        for path in {str(Path(root)), Path(root).as_posix()}:
            for encoding in ("utf-8", "utf-16le"):
                require(path.encode(encoding).lower() not in data, "local build path in " + binary.name)

def check_public(repo, dist, revision, version):
    archive = dist / ZIP
    require(not any((dist / name).exists() for name in (SETUP, OPTIONAL)),
            "expected a Windows ZIP-only build")
    pkg = inspect_package(archive, revision, version)
    # inspect_package checks the file allowlist. The builder never emits explicit
    # directory entries, even for optional features like mods or runtime DLLs.
    with zipfile.ZipFile(archive) as z:
        require(len(z.infolist()) == len(pkg["files"]), "unexpected ZIP directory")
    tree = dist / "vodka-win64"
    proof.verify_package(pkg, tree)
    for name in TOOLS:
        check_paths(repo, tree / name)
    for name in STATIC:
        if not name.startswith("licenses/"):
            require(proof.sha(tree / name) == proof.sha(repo / name), "stale copy " + name)

    # Use the launcher's fingerprint over the archived files, including the
    # NVIDIA alternative. A matching ZIP checksum alone cannot catch stale shaders.
    fingerprint = hashlib.sha256()
    for entry in pkg["files"]:
        if entry["role"] == "sidecar":
            name = entry["path"].removeprefix("shader-replace/")
            fingerprint.update(name.encode() + b"\0" + bytes.fromhex(entry["sha256"]))
    source = (repo / "launcher/src-tauri/src/pcsetup.rs").read_text("utf-8")
    pins = re.findall(r'(?m)^[ \t]*const SHADER_PACK_SHA256:\s*&str\s*=\s*"([0-9a-f]{64})";', source)
    require(pins == [fingerprint.hexdigest()], "shader fingerprint mismatch")
    return pkg

def verify_public(expected):
    version = set_version.synchronize(REPO)
    revision = git("rev-parse", "HEAD")
    dist = REPO / "dist"
    pkg = check_public(REPO, dist, revision, version)
    # Match the existing packager's exception for untracked draft icons.
    changes = git("status", "--porcelain", "--untracked-files=all").splitlines()
    dirty = any(not re.fullmatch(r"\?\? launcher/src-tauri/icons/icon-[1-7]\.png", line) for line in changes)
    if expected == "check":
        if dirty:
            print("Local preview only. Rebuild from a clean checkout before publishing.")
    else:
        require(pkg["buildId"] == expected, "unexpected build ID")
        require(not dirty, "checkout changed during build")
        if "GITHUB_OUTPUT" in os.environ:
            with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8", newline="\n") as output:
                output.write(f"build_id={expected}\n")
    print(f"Verified Six VODKA v{version}, build {pkg['buildId']}, {len(pkg['files'])} files")
    print(f"{proof.sha(dist / ZIP)}  {ZIP}")
    return 0
'@

if ($MyInvocation.InvocationName -ne '.') {
    $expected = 'check'
    if (-not $CheckOnly) {
        & "$PSScriptRoot\set-version.ps1" -Check
        $head = git -C "$PSScriptRoot\.." rev-parse HEAD
        if ($LASTEXITCODE -or $head -cnotmatch '^[a-f0-9]{40}$') { throw 'Cannot identify the source commit.' }
        $expected = $head.Substring(0, 12) + '-' + [DateTime]::UtcNow.ToString('yyyyMMddHHmmss')
        & "$PSScriptRoot\build-release.ps1" -SkipInstaller -RemapSourcePaths -BuildId $expected
    }
    Invoke-Proof $publicAdapter 'sys.exit(terminal(verify_public))' @($expected)
}
