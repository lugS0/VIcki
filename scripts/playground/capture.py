"""On-demand client-area PNGs from a dedicated Windows Playground process.

Use PrintWindow on the title HWND, as in the visual regression probe. Never
read the desktop. The helper process bounds a synchronous PrintWindow call
even if the game stops pumping messages. It writes no images to disk.
"""
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import re
import stat
import struct
import subprocess
import sys
import time
import zlib


def _require(condition, message="No verified automated Playground session"):
    if not condition:
        raise RuntimeError(message)


def _read(path, limit):
    info = path.lstat()
    _require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
             and not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    _require(len(data) <= limit)
    result = json.loads(data)
    _require(isinstance(result, dict))
    return result


def _target(root):
    _require(root.name == "playground" and root.parent.name == "validation-7d"
             and root.resolve(strict=True) == root)
    runtime = _read(root / "runtime.json", 4096)
    # The title displays the account picker before the first plugin tick.
    # The worker still verifies the wrapper, controller and game identities.
    try:
        state = _read(root / "state.json", 65536)
    except FileNotFoundError:
        _require(runtime == _read(root.parent / "logs" / "managed.json", 4096))
        state = {"session": runtime.get("session"), "utc_ms": time.time_ns() // 1_000_000}
    sid, pid, created = (runtime.get(key) for key in ("session", "pid", "created"))
    _require(runtime.get("automation") is True and isinstance(sid, str)
             and re.fullmatch("[a-fA-F0-9]{32}", sid) and state.get("session") == sid
             and type(pid) is int and 0 < pid < 2**32
             and type(created) is int and 0 < created < 2**64)
    _require(type(state.get("utc_ms")) is int
             and 0 <= time.time_ns() // 1_000_000 - state["utc_ms"] <= 3000,
             "Wait for a fresh Playground snapshot before capture")
    return sid, pid, created


def _bind(dll, name, result, *args):
    fn = getattr(dll, name)
    fn.restype, fn.argtypes = result, args
    return fn


if sys.platform == "win32":
    _user = c.WinDLL("user32")
    _gdi = c.WinDLL("gdi32")
    _visit = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    _enum = _bind(_user, "EnumWindows", w.BOOL, _visit, w.LPARAM)
    _owner = _bind(_user, "GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
    _prop = _bind(_user, "GetPropW", w.HANDLE, w.HWND, w.LPCWSTR)
    _visible = _bind(_user, "IsWindowVisible", w.BOOL, w.HWND)
    _minimized = _bind(_user, "IsIconic", w.BOOL, w.HWND)
    _rect = _bind(_user, "GetClientRect", w.BOOL, w.HWND, c.POINTER(w.RECT))
    _print = _bind(_user, "PrintWindow", w.BOOL, w.HWND, w.HDC, w.UINT)
    _dc = _bind(_gdi, "CreateCompatibleDC", w.HDC, w.HDC)
    _delete_dc = _bind(_gdi, "DeleteDC", w.BOOL, w.HDC)
    _dib = _bind(_gdi, "CreateDIBSection", w.HBITMAP, w.HDC, c.c_void_p, w.UINT,
                 c.POINTER(c.c_void_p), w.HANDLE, w.DWORD)
    _select = _bind(_gdi, "SelectObject", w.HGDIOBJ, w.HDC, w.HGDIOBJ)
    _delete = _bind(_gdi, "DeleteObject", w.BOOL, w.HGDIOBJ)
    _mode = _bind(_gdi, "SetStretchBltMode", c.c_int, w.HDC, c.c_int)
    _origin = _bind(_gdi, "SetBrushOrgEx", w.BOOL, w.HDC, c.c_int, c.c_int, c.c_void_p)
    _stretch = _bind(_gdi, "StretchBlt", w.BOOL, w.HDC, *([c.c_int] * 4),
                     w.HDC, *([c.c_int] * 4), w.DWORD)
    _flush = _bind(_gdi, "GdiFlush", w.BOOL)


def _dimensions(hwnd, pid):
    owner, rect = w.DWORD(), w.RECT()
    # The same window property used by larp-gpu to exclude mod windows.
    if (_owner(hwnd, c.byref(owner)) and owner.value == pid and _visible(hwnd)
            and _prop(hwnd, "larp.wndproc") and _rect(hwnd, c.byref(rect))
            and rect.right >= 320 and rect.bottom >= 200):
        return rect.right, rect.bottom
    return None


def window(pid: int) -> int | None:
    """Require an unambiguous visible title window even for an exact PID."""
    matches = []

    @_visit
    def visit(hwnd, unused):
        if _dimensions(hwnd, pid):
            matches.append(hwnd)
        return True

    if _enum(visit, 0) and len(matches) == 1:
        return matches[0]
    return None


@contextmanager
def _bitmap(width, height):
    # Top-down, uncompressed BGRX. A memory DC is never a desktop source.
    header = struct.pack("<IiiHH6I", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
    dc = _dc(None)
    _require(dc, "Cannot create capture surface")
    old = bitmap = None
    try:
        bits = c.c_void_p()
        bitmap = _dib(dc, header, 0, c.byref(bits), None, 0)
        _require(bitmap and bits.value, "Cannot create capture bitmap")
        old = _select(dc, bitmap)
        _require(old, "Cannot select capture bitmap")
        c.memset(bits, 0, width * height * 4)
        yield dc, bits
    finally:
        if old:
            _select(dc, old)
        if bitmap:
            _delete(bitmap)
        _delete_dc(dc)


def _png(bgrx, width, height):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rgb = bytearray(width * height * 3)
    rgb[0::3], rgb[1::3], rgb[2::3] = bgrx[2::4], bgrx[1::4], bgrx[0::4]
    _require(rgb.count(rgb[:3]) < width * height, "Empty or solid game frame")
    stride = width * 3
    rows = b"".join(b"\0" + rgb[i:i + stride] for i in range(0, len(rgb), stride))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b""))


def _scaled(source, width, height, multiple):
    scale = min(640 / width, 360 / height) * (1 if multiple else 2)
    x, y = (max(1, int(n * min(1, scale))) for n in (width, height))
    with _bitmap(x, y) as (dest, bits):
        _require(_mode(dest, 4) and _origin(dest, 0, 0, None)  # HALFTONE
                 and _stretch(dest, 0, 0, x, y, source, 0, 0, width, height, 0x00CC0020)
                 and _flush(), "Failed to scale game frame")
        return _png(c.string_at(bits, x * y * 4), x, y)


def _frame(hwnd, pid, multiple):
    size = _dimensions(hwnd, pid)
    _require(size and not _minimized(hwnd), "Restore the Playground window for capture")
    width, height = size
    _require(width <= 8192 and height <= 8192 and width * height <= 34_000_000,
             "Game frame is too large")
    with _bitmap(width, height) as (source, _):
        _require(_dimensions(hwnd, pid) == size
                 and _print(hwnd, source, 3)  # PW_CLIENTONLY | PW_RENDERFULLCONTENT
                 and _dimensions(hwnd, pid) == size and not _minimized(hwnd),
                 "Cannot capture the Playground client")
        return _scaled(source, width, height, multiple)


def _check(count, interval_ms):
    _require(type(count) is int and 1 <= count <= 5 and type(interval_ms) is int
             and 100 <= interval_ms <= 1000, "Invalid capture count or interval")


def _frames(root, session_id, count, interval_ms, identity):
    _check(count, interval_ms)
    target = _target(root)
    sid, pid, created = target
    exe = root.parent.parent / "vodka-runtime" / "vodka-playground.exe"
    _require(sid == session_id and exe.resolve(strict=True) == exe
             and identity(pid) == (created, exe))
    hwnd = window(pid)
    _require(hwnd, "No unique Playground title window")
    frames = []
    for i in range(count):
        if i:
            time.sleep(max(0, start + interval_ms / 1000 - time.monotonic()))
        start = time.monotonic()
        _require(_target(root) == target and identity(pid) == (created, exe))
        frames.append(_frame(hwnd, pid, count > 1))
        _require(_target(root) == target and identity(pid) == (created, exe))
    return frames


def capture(root: Path, count: int = 1, interval_ms: int = 250) -> list[bytes]:
    _check(count, interval_ms)
    _require(sys.platform == "win32", "Game frame capture requires Windows")
    try:
        target = _target(root)
        worker = subprocess.run(
            [sys.executable, "-I", "-B", Path(__file__).resolve(), root, target[0],
             str(count), str(interval_ms)], stdin=subprocess.DEVNULL, capture_output=True,
            creationflags=subprocess.CREATE_NO_WINDOW, timeout=5 + (count - 1) * interval_ms / 1000)
        _require(_target(root) == target)
        if worker.returncode:
            raise RuntimeError("Capture failed. Check the game is running and not minimized")
        data = worker.stdout
        frames = []
        for _ in range(count):
            size = int.from_bytes(data[:4], "big")
            _require(0 < size <= len(data) - 4 and data[4:12] == b"\x89PNG\r\n\x1a\n")
            frames.append(data[4:size + 4])
            data = data[size + 4:]
        _require(not data)
        return frames
    except subprocess.TimeoutExpired:
        raise RuntimeError("Playground frame capture timed out") from None
    except (OSError, ValueError, RecursionError):
        raise RuntimeError("Cannot verify Playground session") from None


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import session

    root = Path(sys.argv[1])
    _require(root == session.WORKSPACE / session.PROFILE / "playground")
    record = session.read_json(root / "runtime.json")
    _require(record == session.read_json(root.parent / "logs" / "managed.json")
             and record.get("session") == sys.argv[2] and record.get("automation") is True
             and session.running(record))
    c.windll.user32.SetProcessDPIAware()
    for png in _frames(root, sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), session.identity):
        sys.stdout.buffer.write(struct.pack(">I", len(png)) + png)
