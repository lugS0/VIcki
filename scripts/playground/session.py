"""Lifecycle of the dedicated local Windows Playground. No user-selected executable."""

import argparse
from contextlib import contextmanager
import ctypes
from ctypes import wintypes as win
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import stat
import subprocess
import sys
import time


WORKSPACE = Path(__file__).resolve().parents[3]
PROFILE = "validation-7d"
GAME = "vicki-runtime/vicki-playground.exe"
CHECKOUT = Path(__file__).resolve().parents[2].name
CAMERA_BUILD = f"{CHECKOUT}/target/x86_64-pc-windows-msvc/release/vicki.exe"
WRAPPER = PROFILE + "/Playground.py"
SCRIPTS = tuple(f"{CHECKOUT}/scripts/playground/" + name + ".py"
                for name in ("bridge", "monitor", "experiments", "capture", "session", "placements"))
PLUGINS = {PROFILE + "/mods/vickimod_core.dll": "vickimod_core.dll",
           PROFILE + "/mods/vickimod_playground.asi": "vickimod_playground.dll"}
ACTIONS = ("status", "start", "stop", "restart", "check", "backup", "build", "update")
RECEIPT = "7q-verified.txt"
VALIDATION_MARKER = b"vickimod_core_validation_build_v1\0"


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def safe(path):
    info = path.lstat()
    require(path.absolute() == path.resolve(strict=True)
            and not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            and (stat.S_ISDIR(info.st_mode) or stat.S_ISREG(info.st_mode) and info.st_nlink == 1),
            f"Refusing linked or special file {path.name}")
    return path


def digest(path):
    with safe(path).open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def atomic(path, data):
    temp = path.with_name(path.name + "." + secrets.token_hex(8))
    with temp.open("xb") as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    try:
        require(digest(temp) == hashlib.sha256(data).hexdigest(), "Staging verification failed")
        if os.path.lexists(path):
            safe(path)
        os.replace(temp, path)
    finally:
        temp.unlink(missing_ok=True)


def read_json(path):
    with safe(path).open("rb") as f:
        data = f.read(65537)
    require(len(data) <= 65536, "Oversized metadata")
    value = json.loads(data)
    require(isinstance(value, dict), "Invalid metadata")
    return value


def identity(pid):
    """Return the process's creation FILETIME and executable, guarding against PID reuse."""
    if type(pid) is not int or not 0 < pid < 2**32:
        return None
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.restype = win.HANDLE
    handle = kernel.OpenProcess(0x1000 | 0x100000, False, win.DWORD(pid))
    if not handle:
        if ctypes.get_last_error() == 87:  # ERROR_INVALID_PARAMETER, process gone
            return None
        raise ctypes.WinError(ctypes.get_last_error())
    handle = win.HANDLE(handle)
    try:
        created, exited, system, user = (ctypes.c_ulonglong() for _ in range(4))
        image = ctypes.create_unicode_buffer(32768)
        size = win.DWORD(len(image))
        if kernel.WaitForSingleObject(handle, 0) == 0:
            return None
        if not (kernel.GetProcessTimes(handle, ctypes.byref(created), ctypes.byref(exited),
                                       ctypes.byref(system), ctypes.byref(user))
                and kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(size))):
            raise ctypes.WinError(ctypes.get_last_error())
        return created.value, Path(image.value)
    finally:
        kernel.CloseHandle(handle)


@contextmanager
def exclusive(profile):
    """Held by the wrapper through log archival, or by a single offline operation."""
    import msvcrt
    lock = safe(profile / "logs") / "playground.lock"
    if os.path.lexists(lock):
        safe(lock)
    with lock.open("a+b") as f:
        f.seek(0)
        try:
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError as exc:
            raise RuntimeError("A validation session or update is active") from exc
        yield


def idle():
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                    "if (Get-Process vicki,vicki-launcher,vicki-playground "
                    "-ErrorAction SilentlyContinue) {exit 1} else {exit 0}"],
                   check=True, timeout=15, creationflags=subprocess.CREATE_NO_WINDOW)


def backup(profile):
    """Copy saves, plugin binaries, wrapper and manifest. Leave generated assets in place."""
    stash = safe(profile.parent / "stash")
    dest = stash / ("playground-" + time.strftime("%Y%m%d-%H%M%S-") + secrets.token_hex(4))
    dest.mkdir()
    files = [profile / p for p in ("Playground.py", "playground-build.json")]
    files.extend(p for p in safe(profile / "mods").iterdir() if p.suffix.lower() in (".dll", ".asi"))
    files.extend(p for p in safe(profile / "data").rglob("*") if not safe(p).is_dir())
    require(any(profile / "data" in p.parents for p in files), "Missing validation saves")
    hashes = {}
    for src in files:
        rel = src.relative_to(profile)
        out = dest / rel
        out.parent.mkdir(exist_ok=True, parents=True)
        before = digest(src)
        shutil.copy2(src, out)
        require(digest(out) == before, f"Backup mismatch for {src.name}")
        hashes[rel.as_posix()] = before
    atomic(dest / "sha256.json", json.dumps(hashes, indent=2).encode())
    return dest


def publish(root, game_pid, monitor_pid, token, automation):
    game = identity(game_pid)
    wrapper = identity(os.getpid())
    require(game and game[1] == WORKSPACE / GAME and wrapper, "Unexpected child process")
    record = dict(pid=game_pid, created=game[0], session=token, automation=automation,
                  wrapper_pid=os.getpid(), wrapper_created=wrapper[0], monitor_pid=monitor_pid)
    atomic(root / "runtime.json", json.dumps(record).encode())
    return record


def running(record):
    require(type(record.get("created")) is int and type(record.get("wrapper_created")) is int
            and type(record.get("automation")) is bool
            and re.fullmatch(r"[0-9a-f]{32}", str(record.get("session", ""))),
            "Invalid launch record")
    return (identity(record["pid"]) == (record["created"], WORKSPACE / GAME)
            and identity(record["wrapper_pid"]) == (record["wrapper_created"], Path(sys.executable)))


def status(root):
    meta = root / "runtime.json"
    if not meta.exists():
        return {"running": False, "automation": False}
    record = read_json(meta)
    if not running(record):
        return {"running": False, "automation": False, "session": record["session"],
                "exit_code": record.get("exit_code")}
    result = {"running": True, "ready": False, "fresh": False, **{
        k: record[k] for k in ("pid", "automation", "session", "monitor_pid")}}
    try:
        state = read_json(root / "state.json")
        if state.get("session") == record["session"] and type(state.get("utc_ms")) is int:
            result["age_ms"] = int(time.time() * 1000) - state["utc_ms"]
            result["fresh"] = 0 <= result["age_ms"] <= 3000
            result["ready"] = result["fresh"] and state.get("ready") is True
    except (FileNotFoundError, json.JSONDecodeError):
        pass
    return result


def _close(pid):
    # Require the title's tagged window. Never signal the overlay, send keystrokes or kill a process.
    spec = importlib.util.spec_from_file_location("capture", Path(__file__).with_name("capture.py"))
    capture = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(capture)
    hwnd = capture.window(pid)
    require(hwnd, "Game window not available for graceful shutdown")
    api = ctypes.WinDLL("user32", use_last_error=True)
    owner = win.DWORD()
    api.GetWindowThreadProcessId(win.HWND(hwnd), ctypes.byref(owner))
    require(owner.value == pid, "Game window owner changed")
    if not api.PostMessageW(win.HWND(hwnd), 0x0010, 0, 0):  # WM_CLOSE
        raise ctypes.WinError(ctypes.get_last_error())


def stop(root):
    record = read_json(root / "runtime.json")
    require(record.get("automation") is True and running(record), "No managed Playground to stop")
    require(read_json(root.parent / "logs" / "managed.json") == record,
            "This session was not started by the controller")
    _close(record["pid"])
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        # The wrapper finishes monitoring and archiving before it exits.
        if identity(record["wrapper_pid"]) != (record["wrapper_created"], Path(sys.executable)):
            final = read_json(root / "runtime.json")
            require(final.get("session") == record["session"] and "exit_code" in final,
                    "Session ended without its completion record")
            require(identity(record["pid"]) != (record["created"], WORKSPACE / GAME),
                    "Validation game still active")
            return {"running": False, "session": record["session"], "exit_code": final["exit_code"]}
        time.sleep(0.25)
    raise RuntimeError("Graceful shutdown pending. No forced termination attempted.")


def wrapper_command(profile, mode):
    return [sys.executable, "-I", "-B", str(safe(profile / "Playground.py")), mode]


def verify(profile):
    manifest = read_json(profile / "playground-build.json")
    require(set(manifest) == {GAME, WRAPPER, *SCRIPTS, *PLUGINS},
            "Update the Playground manifest first")
    for rel, sha in manifest.items():
        require(digest(profile.parent / rel) == sha, f"Validation component changed: {rel}")


def start(root):
    profile = root.parent
    verify(profile)
    idle()
    logs = safe(profile / "logs")
    log = logs / ("launch-" + time.strftime("%Y%m%d-%H%M%S-") + secrets.token_hex(4) + ".log")
    with log.open("xb") as stream:
        proc = subprocess.Popen(wrapper_command(profile, "--automation"), cwd=profile,
                                stdin=subprocess.DEVNULL, stdout=stream, stderr=subprocess.STDOUT,
                                creationflags=subprocess.CREATE_NO_WINDOW | subprocess.CREATE_NEW_PROCESS_GROUP)
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        require(proc.poll() is None, f"Launch failed. See {log.name}")
        if (root / "runtime.json").exists():
            record = read_json(root / "runtime.json")
            if record.get("wrapper_pid") == proc.pid and record.get("automation") is True and running(record):
                atomic(logs / "managed.json", json.dumps(record).encode())
                return status(root) | {"log": log.name}
        time.sleep(0.2)
    raise RuntimeError(f"Launch acknowledgement timed out. Check {log.name} before retrying.")


def check(profile):
    subprocess.run(wrapper_command(profile, "--check"), cwd=profile, check=True,
                   timeout=100, capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)


def build(workspace):
    repo = safe(workspace / "VIckiMOD")
    # Never replace the DLL used by ordinary staging, even on a failed build.
    target = repo / "target" / "playground"
    target.parent.mkdir(exist_ok=True)
    safe(target.parent)
    target.mkdir(exist_ok=True)
    safe(target)
    atomic(target / RECEIPT, b"Pending tests and build\n")
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    for step in [("test", "--lib", "-p", "vickimod-sdk"), ("build", "--release")]:
        subprocess.run(["cargo", *step, "--locked", "--offline", "-p", "vickimod-core", "-p",
                        "vickimod-playground", "--features", "vickimod-core/validation"],
                       check=True, cwd=repo, env=env, timeout=900,
                       stdout=sys.stderr, creationflags=subprocess.CREATE_NO_WINDOW)
    require(VALIDATION_MARKER in safe(target / "release/vickimod_core.dll").read_bytes(),
            "Expected a validation build of VIckiMOD Core")
    hashes = [digest(target / "release" / name) for name in PLUGINS.values()]
    atomic(target / RECEIPT, ("\n".join(hashes) + "\n").encode())
    return {"built": dict(zip(PLUGINS, hashes))}


def update(profile, camera_sha256=None):
    ws = profile.parent
    target = safe(ws / "VIckiMOD" / "target" / "playground")
    manifest = safe(profile / "playground-build.json")
    old = read_json(manifest)
    for rel in (GAME, *PLUGINS):
        require(digest(ws / rel) == old.get(rel), f"Installed binary changed: {rel}")
    hashes = safe(target / RECEIPT).read_text(encoding="ascii").split()
    contents = {}
    for rel, name in PLUGINS.items():
        src = safe(target / "release" / name)
        require(src.stat().st_size > 100_000, f"Invalid plugin size: {name}")
        contents[ws / rel] = src.read_bytes()
    require([hashlib.sha256(b).hexdigest() for b in contents.values()] == hashes,
            "Release binaries do not match tested hashes")
    require(VALIDATION_MARKER in contents[profile / "mods/vickimod_core.dll"],
            "Expected a validation build of VIckiMOD Core")
    updated = dict(zip(PLUGINS, hashes))
    game = ws / GAME
    updated[GAME] = old[GAME]
    if camera_sha256 is not None:
        source = safe(ws / CAMERA_BUILD)
        require(source.stat().st_size < 256 * 1024 * 1024, "Oversized validation runtime")
        runtime = source.read_bytes()
        require(hashlib.sha256(runtime).hexdigest() == camera_sha256
                and runtime.startswith(b"MZ") and b"vicki_playground_look_v1\0" in runtime,
                "Expected the tested camera build and matching digest")
        contents[game] = runtime
        updated[GAME] = camera_sha256
    updated.update({rel: digest(ws / rel) for rel in (WRAPPER, *SCRIPTS)})
    contents[manifest] = (json.dumps(updated, indent=2) + "\n").encode()
    saved = backup(profile)
    backup_hashes = read_json(saved / "sha256.json")

    def relative(dst):
        return "vicki-playground.exe" if dst == game else dst.relative_to(profile).as_posix()

    if game in contents:
        previous = safe(game).read_bytes()
        require(hashlib.sha256(previous).hexdigest() == old[GAME], "Runtime changed before backup")
        atomic(saved / relative(game), previous)
        require(digest(saved / relative(game)) == old[GAME], "Runtime backup mismatch")
        backup_hashes[relative(game)] = old[GAME]
        atomic(saved / "sha256.json", json.dumps(backup_hashes, indent=2).encode())
    idle()
    written = []
    try:
        for dst, data in contents.items():
            require(digest(dst) == backup_hashes[relative(dst)],
                    "Validation components changed after backup")
            atomic(dst, data)
            written.append(dst)
        verify(profile)
        check(profile)
        verify(profile)
    except BaseException:
        for dst in reversed(written):
            src = saved / relative(dst)
            require(digest(src) == backup_hashes[relative(dst)],
                    "Rollback backup failed verification")
            atomic(dst, src.read_bytes())
        raise
    return {"updated": updated, "backup": saved.name}


def control(root, action, *, camera_sha256=None):
    root = Path(root).absolute()
    require(os.name == "nt" and root == WORKSPACE / PROFILE / "playground",
            "Only the dedicated Windows validation profile is supported")
    profile = safe(root).parent
    require(action in ACTIONS, "Invalid session action")
    require(camera_sha256 is None or (action == "update" and re.fullmatch("[0-9a-f]{64}", camera_sha256)),
            "A camera digest is only accepted for an offline update")
    if action == "status":
        return status(root)
    if action == "stop":
        return stop(root)
    if action == "restart":
        require(stop(root)["exit_code"] == 0, "Unexpected exit. Review the logs before restarting.")
        return start(root)
    if action == "start":
        return start(root)
    if action == "build":
        return build(WORKSPACE)
    with exclusive(profile):
        idle()
        if action == "backup":
            return {"backup": backup(profile).name}
        if action == "update":
            return update(profile, camera_sha256)
        verify(profile)
        check(profile)
        return {"verified": True}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("action", choices=ACTIONS)
    parser.add_argument("--camera-sha256", help="Include the tested Windows playground-camera runtime in update")
    args = parser.parse_args()
    try:
        print(json.dumps(control(args.root, args.action, camera_sha256=args.camera_sha256)))
    except (OSError, RuntimeError, ValueError, KeyError, subprocess.SubprocessError) as exc:
        parser.error(str(exc))
