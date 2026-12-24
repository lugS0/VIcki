"""Local VIckiMOD validation playground. Python standard library, stdio or CLI."""

import argparse
import base64
import importlib.util
import json
import os
from pathlib import Path
import re
import secrets
import stat
import sys
import time


def sibling(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).resolve().with_name(name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


experiments = sibling("experiments")
placements = sibling("placements")
READS = {**experiments.VIEWS,
         "compare_runs": "Compare the latest matching named scenarios from two session archives without replay.",
         "capture": "Capture 1 to 5 PNG frames from the managed game client only.",
         "report": "Read the latest automatic regression report in this session.",
         "fixtures": "Inspect archived validation observations. No game or save changes.",
         "results": "Summarize recent experiment steps for this or an archived session.",
         "diagnostics": "Inspect merchants, native previews and inventory checks.",
         "registry": "Page through pickup keys and load states for this validation session.",
         "state": "Read the current validation snapshot and last acknowledgement.",
         "events": "Read recent events or follow a session cursor in chronological order.",
         "watch": "Wait for a new event matching a topic. Pass the returned cursor as after to resume.",
         "money": "Inspect balances, payment receipts, debits, postings and settlements.",
         "inventory": "Inspect both equipment slots, inventory trials and receipts."}
ACTIONS = {"survey": "Queue a read-only pickup definition survey in outdoor free roam.",
           "bagpreview": "Manual experimental temporary bag visual. Stay back until removed.",
           "ping": "Check whether the playground processes commands.",
           "mark": "Place the playground test marker.",
           "clear": "Clear the playground test marker.",
           "notify": "Show the fixed playground test notification.",
           "sample": "Request one playground diagnostic sample."}
ACTIONS.update(experiments.AUTOMATION)
ACTIONS.update(experiments.TRAVEL)
ACTIONS.update(placements.ACTIONS)
ACTIONS["experiment"] = "Run an ordered test plan or suite in one world, stopping on first inconclusive step."
TOOLS = READS | ACTIONS
CONTROL = {"session": "Inspect or manage only the dedicated validation instance. Stop and restart require its current session ID."}
MONITOR_ACTIONS = ("ping", "sample", "survey")
QUEUE_BUSY = "Another command is pending. Check state before retrying"
VERSIONS = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")
MAX_BYTES = 65536
WINDOW = 1024 * 1024
CHANGE_TOPICS = ("actor", "vehicle", "interior", "world", "mission", "wanted", "clock", "sample")
CHANGES = ("actor_changed", "vehicle_entered", "vehicle_exited", "interior_entered",
           "interior_exited", "world_ready", "world_reset", "mission_started", "mission_ended",
           "wanted_changed", "clock_paused", "clock_resumed", "sample", "station_interaction")
FIELD_TOPICS = {"save": ("save",), "diagnostics": ("diagnostics",), "money": ("balances", "debit", "posting", "settlement", "payment"),
                "debit": ("debit",), "inventory": ("bag", "loot", "loot_observation", "pickup", "world_loot", "inventory_tree"),
                "experiment": ("experiment",), "marker": ("station",)}
QUERY = {
    "after": {"type": "integer", "minimum": 0, "maximum": 2**64 - 1,
              "description": "Exclusive event sequence. Use zero for the first page."},
    "limit": {"type": "integer", "minimum": 1, "maximum": 32},
    "topic": {"type": "string", "enum": ["all", *CHANGE_TOPICS, *FIELD_TOPICS]},
    "actor": {"type": "integer", "minimum": 0, "maximum": 1,
              "description": "Restrict events to Lucia (0) or Jason (1)."},
    "change": {"type": "string", "enum": list(CHANGES),
               "description": "Require an exact change recorded by the plugin."},
    "session": {"type": "string", "pattern": "^[0-9a-fA-F]{32}$"},
}
WATCH = QUERY | {"timeout_ms": {"type": "integer", "minimum": 0, "maximum": 10000}}
REGISTRY = {"offset": {"type": "integer", "minimum": 0, "maximum": 8192},
            "limit": QUERY["limit"], "session": QUERY["session"]}
OPTIONS = {"fixtures": {"session": QUERY["session"], "actor": QUERY["actor"]}, "events": QUERY, "watch": WATCH, "registry": REGISTRY}
CAPTURE = {"count": {"type": "integer", "minimum": 1, "maximum": 5},
           "interval_ms": {"type": "integer", "minimum": 100, "maximum": 1000}}
CONTROL_ACTIONS = ["status", "check", "backup", "start", "stop", "restart"]
MANAGE = {"action": {"type": "string", "enum": CONTROL_ACTIONS}, "session": QUERY["session"]}
PLAN = {"suite": {"type": "string", "enum": list(experiments.SUITES)},
        "steps": {"type": "array", "minItems": 1, "maxItems": 12,
                  "items": {"type": "string", "enum": list(experiments.STEPS)}},
        "session": QUERY["session"]}
OPTIONS.update({k: {"session": QUERY["session"]} for k in experiments.AUTOMATION})
OPTIONS.update(capture=CAPTURE, experiment=PLAN, session=MANAGE, results={"session": QUERY["session"]})
SITE = {"site": {"type": "string", "enum": ["physical_site", "loot_plan", "interaction",
                                            "curb_permit", "garage_permit", "demo_vehicle"]}}
XYZ = {"x": {"type": "number", "minimum": -15000, "maximum": 15000},
       "y": {"type": "number", "minimum": -15000, "maximum": 15000},
       "z": {"type": "number", "minimum": -200, "maximum": 2000}}
for operation in experiments.TRAVEL:
    OPTIONS[operation] = {"session": QUERY["session"]}
OPTIONS["teleport_to_site"].update(SITE)
OPTIONS["teleport_to_coordinates"].update(XYZ)
OPTIONS["set_waypoint"].update(XYZ)
TARGET = {"name": {"type": "string", "enum": list(placements.NAMES)}}
for operation in placements.ACTIONS:
    OPTIONS[operation] = {"session": QUERY["session"]}
    if operation in placements.NAMED:
        OPTIONS[operation].update(TARGET)
OPTIONS["placement_lifecycle"].update(XYZ)
OPTIONS["compare_runs"] = {"baseline": QUERY["session"], "session": QUERY["session"]}
CLI_OPTIONS = WATCH | REGISTRY | CAPTURE | MANAGE | PLAN | OPTIONS["compare_runs"] | SITE | XYZ | TARGET


def idle(state):
    frame, diag = state.get("frame"), state.get("diagnostics")
    if not (state.get("ready") is True and isinstance(frame, dict) and isinstance(diag, dict)
            and diag.get("busy") is False and frame.get("mission") is False
            and frame.get("clock_paused") is False and frame.get("interior") is False
            and "vehicle" in frame and frame["vehicle"] is None
            and frame.get("wanted") == 0 and type(frame.get("actor")) is int
            and frame["actor"] in (0, 1)):
        return False
    velocity = frame.get("velocity")
    return (isinstance(velocity, dict)
            and all(type(velocity.get(k)) in (float, int) and abs(velocity[k]) <= 1
                    for k in ("x", "y", "z"))
            and sum(velocity[k] ** 2 for k in ("x", "y", "z")) <= 1)



def valid_args(name, args):
    fields = OPTIONS.get(name, {})
    if not isinstance(args, dict) or args.keys() - fields.keys():
        return False
    for key, value in args.items():
        spec = fields[key]
        if spec["type"] == "array":
            if (not isinstance(value, list) or not 1 <= len(value) <= 12
                    or not all(isinstance(x, str) and x in spec["items"]["enum"] for x in value)):
                return False
        elif spec["type"] in ("integer", "number"):
            types = (int,) if spec["type"] == "integer" else (int, float)
            if type(value) not in types or not spec["minimum"] <= value <= spec["maximum"]:
                return False
        elif not isinstance(value, str):
            return False
        elif "enum" in spec:
            if value not in spec["enum"]:
                return False
        elif not re.fullmatch(spec["pattern"], value):
            return False
    if name == "compare_runs":
        return args.keys() == fields.keys() and args["baseline"] != args["session"]
    if name in experiments.TRAVEL or name in placements.ACTIONS:
        return args.keys() == fields.keys()
    if name in experiments.AUTOMATION or name == "experiment":
        if "session" not in args:
            return False
    if name == "experiment":
        if ("suite" in args) == ("steps" in args):
            return False
        steps = args.get("steps") or experiments.SUITES[args["suite"]]
        for group in (["addunit", "collectsite", "collectprop"], ["removeunit"], ["credit1", "credit5", "credit25"],
                      ["debit1", "debit5", "debit25"]):
            if sum(step in group for step in steps) > 1:
                return False
    if name == "session" and args.get("action") in ("stop", "restart"):
        return "session" in args
    return True


def inspect_sample(state, name):
    frame = state.get("frame")
    result = {key: state[key] for key in ("session", "seq", "utc_ms", "ready")}
    result["actor"] = frame.get("actor") if isinstance(frame, dict) else None
    result["experiment"] = state.get("experiment")
    if name == "diagnostics":
        return result | {k: state.get(k) for k in ("diagnostics", "pickup", "world_loot", "payment")}
    if name == "inventory":
        return result | {k: state.get(k) for k in FIELD_TOPICS["inventory"]}
    balances = state.get("balances")
    if isinstance(balances, list) and len(balances) == 3:
        result.update(zip(("cash", "checking", "savings"), balances))
    else:
        result.update(cash=None, checking=None, savings=None)
    debit = state.get("debit")
    result["debit"] = (dict(zip(("transaction", "method", "reason", "amount", "parts"), debit))
                       if isinstance(debit, list) and len(debit) == 5 else None)
    return result | {k: state.get(k) for k in ("settlement", "posting", "payment")}


def matches(event, previous, topic, actor, change):
    changes = event.get("changes")
    if not isinstance(changes, list):
        changes = []
    frame = event.get("frame")
    current_actor = frame.get("actor") if isinstance(frame, dict) else None
    if actor is not None and actor != current_actor:
        return False
    if change is not None and change not in changes:
        return False
    if topic == "all":
        return True
    if topic in FIELD_TOPICS:
        return any(event.get(k) != previous.get(k) for k in FIELD_TOPICS[topic])
    # Core can briefly lose the actor during a switch, then report a fresh world.
    if topic == "actor" and current_actor is not None and "world_ready" in changes:
        return True
    return any(isinstance(c, str) and (c == topic or c.startswith(topic + "_")) for c in changes)


def event_line(line, session):
    if len(line) > MAX_BYTES:
        return None
    try:
        event = decode(line)
    except (ValueError, RecursionError):
        return None
    if (isinstance(event, dict) and event.get("session") == session
            and type(event.get("seq")) is int and 0 <= event["seq"] < 2**64):
        return event
    return None


def window(stream, after, session):
    """Find a bounded journal page with one earlier record for field comparisons."""
    end = stream.seek(0, 2)
    start = 0
    if after is None:
        start = max(0, end - WINDOW)
    else:
        # Session journals are append-only, with strictly increasing sequences.
        # Keep low on the start of an earlier row rather than seeking past it.
        high = end
        while high - start > WINDOW // 2:
            mid = (start + high) // 2
            stream.seek(mid)
            stream.readline(MAX_BYTES + 1)
            pos = stream.tell()
            probe = event_line(stream.readline(MAX_BYTES + 1), session)
            if probe is None:
                raise Unavailable("Cannot locate cursor in invalid session journal")
            if probe["seq"] < after:
                start = pos
            else:
                high = mid
    stream.seek(start)
    data = stream.read(min(WINDOW, end - start))
    # The worker may be appending the final line as we read.
    return data.split(b"\n")[int(after is None and start > 0):-1], start > 0, start + len(data) < end


class Unavailable(Exception):
    """Safe message for the client, without local filenames or exception details."""


def now_ms():
    return time.time_ns() // 1_000_000


def encode(obj):
    return json.dumps(obj, separators=(",", ":"), allow_nan=False).encode("ascii")


def decode(data):
    obj = json.loads(data.decode("utf-8"))
    # Reject NaN and infinities, including floating-point overflow.
    encode(obj)
    return obj


def validate_path(path, directory=False):
    info = path.lstat()
    check = stat.S_ISDIR if directory else stat.S_ISREG
    if (not check(info.st_mode)
            or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            or (not directory and info.st_nlink != 1)):
        raise Unavailable("Expected an ordinary, unlinked playground directory or file")


class Bridge:
    def __init__(self, root, manage=False):
        self.monitor_session = os.environ.get("VICKIMOD_MONITOR_SESSION")
        self.manage = manage and self.monitor_session is None
        self.tools = TOOLS | CONTROL if self.manage else TOOLS
        self.root = Path(root).absolute()
        if self.root.name != "playground" or ".." in self.root.parts:
            raise Unavailable("Use the validation profile's playground directory")

    def snapshot(self):
        # The directory may appear after the server starts.
        validate_path(self.root.parent, directory=True)
        validate_path(self.root, directory=True)
        path = self.root / "state.json"
        validate_path(path)
        with path.open("rb") as f:
            data = f.read(MAX_BYTES + 1)
        if len(data) > MAX_BYTES:
            raise Unavailable("Oversized playground snapshot")
        s = decode(data)
        if (not isinstance(s, dict)
                or not isinstance(s.get("session"), str)
                or not re.fullmatch("[0-9a-fA-F]{32}", s["session"])
                or type(s.get("ready")) is not bool
                or any(type(s.get(k)) is not int or not 0 <= s[k] < 2**64
                       for k in ("seq", "utc_ms"))):
            raise Unavailable("Invalid playground snapshot")
        if not 0 <= now_ms() - s["utc_ms"] <= 3000:
            raise Unavailable("Stale playground snapshot. Wait for a fresh game update")
        if self.monitor_session is not None and s["session"] != self.monitor_session:
            raise Unavailable("Monitor session changed")
        return s

    def registry(self, state, *, offset=0, limit=32, session=None):
        path = self.root / "registry.json"
        validate_path(path)
        with path.open("rb") as f:
            raw = f.read(512 * 1024 + 1)
        if len(raw) > 512 * 1024:
            raise Unavailable("Oversized registry")
        data = decode(raw)
        if (not isinstance(data, dict) or data.get("session") != state["session"]
                or (session is not None and session != state["session"])
                or type(data.get("seq")) is not int or not 0 < data["seq"] <= state["seq"]):
            raise Unavailable("No matching registry in this session")
        primary, fallback = data.get("primary"), data.get("fallback")
        if not all(isinstance(x, list) and len(x) <= 4096 for x in (primary, fallback)):
            raise Unavailable("Invalid registry tables")
        total = len(primary) + len(fallback)
        rows = []
        for index in range(offset, min(total, offset + limit)):
            if index < len(primary):
                item = primary[index]
                if not isinstance(item, dict):
                    raise Unavailable("Invalid primary record")
                key, status = item.get("key"), item.get("status")
            else:
                key, status = fallback[index - len(primary)], "fallback"
            if (type(key) is not int or not 0 <= key < 2**32 or not isinstance(status, str)
                    or not re.fullmatch(r"[A-Za-z0-9_:-]{1,40}", status)):
                raise Unavailable("Invalid registry key or status")
            rows.append({"key": key, "status": status})
        return {"session": data["session"], "seq": data["seq"], "primary": len(primary),
                "fallback": len(fallback), "rows": rows,
                "next": offset + len(rows) if offset + len(rows) < total else None}

    def page(self, state, *, after=None, limit=32, topic="all", actor=None, change=None, session=None):
        if session is not None and session != state["session"]:
            raise Unavailable("Session changed. Request a new event cursor")
        session = state["session"]
        truncated = bool(state.get("history_truncated"))
        path = self.root / "history.jsonl"
        try:
            validate_path(path)
        except FileNotFoundError:
            path = None
        rows, clipped, more = [], False, False
        if path and (not truncated or after is not None):
            with path.open("rb") as f:
                # Exclusive creation can leave a previous session's journal on disk.
                # Never seek into it. The rolling file is still session-filtered.
                if not truncated or event_line(f.readline(MAX_BYTES + 1), session):
                    rows, clipped, more = window(f, after, session)
        if not path or (truncated and not more):
            # Fall back to the rolling file on older plugins or at a capped tail.
            path = self.root / "events.jsonl"
            try:
                validate_path(path)
                with path.open("rb") as f:
                    tail, lost, _ = window(f, None, session)
                rows.extend(tail)
                clipped |= lost
            except FileNotFoundError:
                pass
            truncated = True
        cursor = after or 0
        previous = {}
        results = []
        overflow = truncated or (after is None and clipped)
        for line in rows:
            event = event_line(line, session)
            if event is None:
                overflow = True
                continue
            seq = event["seq"]
            if previous and seq <= previous["seq"]:
                continue
            if seq > cursor and matches(event, previous, topic, actor, change):
                if after is not None and len(results) == limit:
                    more = True
                    break
                results.append(event)
                if len(results) > limit:
                    results.pop(0)
                    overflow = True
            cursor = max(cursor, seq)
            previous = event
        if more and cursor == after:
            raise Unavailable("No cursor progress in session journal")
        return {"session": session, "events": results, "cursor": cursor,
                "more": more, "overflow": overflow}

    def watch(self, state, *, timeout_ms=2000, **filters):
        filters.setdefault("session", state["session"])
        filters.setdefault("after", state["seq"])
        deadline = time.monotonic() + timeout_ms / 1000
        last_size = None
        while True:
            # Avoid reparsing old events on every poll of a quiet journal.
            size = None
            if not state.get("history_truncated"):
                try:
                    size = (self.root / "history.jsonl").lstat().st_size
                except FileNotFoundError:
                    pass
            if size is None or size != last_size:
                page = self.page(state, **filters)
                last_size = size
                if page["events"] or page["more"]:
                    return page | {"timed_out": False}
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                return page | {"timed_out": True}
            filters["after"] = page["cursor"]
            time.sleep(min(0.15, remaining))
            state = self.snapshot()
            if state["session"] != filters["session"]:
                raise Unavailable("Session changed. Request a new event cursor")

    def publish(self, request):
        tmp = self.root / "COMMAND.tmp"
        dest = self.root / "command.json"
        try:
            f = tmp.open("xb")
            moved = False
            try:
                with f:
                    f.write(encode(request))
                if os.name == "nt":
                    # Windows rename fails if the destination already exists.
                    os.rename(tmp, dest)
                    moved = True
                else:
                    os.link(tmp, dest)
            finally:
                if not moved:
                    tmp.unlink(missing_ok=True)
        except FileExistsError:
            raise Unavailable(QUEUE_BUSY) from None

    def automated(self, state):
        if self.monitor_session is not None or experiments.dig(state, "diagnostics", "automation") is not True:
            return False
        try:
            path = self.root / "runtime.json"
            validate_path(path)
            with path.open("rb") as f:
                record = decode(f.read(4097))
            return (isinstance(record, dict) and record.get("automation") is True
                    and record.get("session") == state["session"])
        except (OSError, ValueError, RecursionError, Unavailable):
            return False

    def call(self, name, /, **args):
        if name not in self.tools or not valid_args(name, args):
            raise Unavailable("Unsupported operation")
        try:
            return self._call(name, args)
        except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError):
            raise Unavailable("Cannot read or validate the Playground data") from None

    def fixtures(self, session=None, actor=None):
        """Keep one recent observation per fixture type and actor. Never replay commands."""
        import heapq
        if self.monitor_session is not None:
            raise Unavailable("Archive outside monitor scope")
        folder = self.root.parent / "logs"
        validate_path(self.root.parent, directory=True)
        validate_path(folder, directory=True)
        paths = heapq.nlargest(33, (p for p in folder.glob("*-history.jsonl")
                                  if re.fullmatch(r"[0-9]{8}-[0-9]{6}-[0-9]{6}-history\.jsonl", p.name)))
        budget = 32 * 1024 * 1024
        partial = len(paths) > 32
        found = {}
        for path in paths[:32]:
            validate_path(path)
            with path.open("rb") as stream:
                size = stream.seek(0, 2)
                offset = max(0, size - min(budget, 4 * 1024 * 1024))
                partial |= offset > 0
                stream.seek(offset)
                data = stream.read(size - offset)
                budget -= len(data)
            for line in reversed(data.splitlines()[int(bool(offset)):]):
                if len(line) > MAX_BYTES:
                    partial = True
                    continue
                try:
                    sample = decode(line)
                    if not isinstance(sample, dict):
                        raise ValueError
                    sid = sample.get("session")
                    who = experiments.dig(sample, "frame", "actor")
                    if (type(sid) is not str or not re.fullmatch("[a-fA-F0-9]{32}", sid)
                            or type(sample.get("seq")) is not int or not 0 <= sample["seq"] < 2**64):
                        raise ValueError
                    if (sample.get("ready") is not True or type(who) is not int or who not in (0, 1)
                            or actor not in (None, who) or session not in (None, sid)):
                        continue
                    # Exercise the same read-only parsers that handle a live sample.
                    slots = experiments.containers(sample)["slots"]
                    occupied = sum(bool(slot["container"]) for slot in slots)
                    tags = []
                    if len(slots) == 2 and experiments.dig(sample, "pickup", "equipment") is not None:
                        tags.append(("no_bag", "one_bag", "two_bags")[occupied])
                    if sample.get("bag"):
                        tags.append("bag_contents")
                    if experiments.dig(sample, "diagnostics", "visual", "active") is True:
                        tags.append("preview")
                    if experiments.dig(sample, "payment", "trial", "status") == 4:
                        tags.append("payment")
                    if experiments.dig(sample, "world_loot", "collection_result") == "confirmed":
                        tags.append("collection")
                    for tag in tags:
                        if (tag, who) in found:
                            continue
                        row = dict(kind=tag, actor=who, session=sid, seq=sample["seq"],
                                   checks=experiments.checks(sample), slots=slots, contents=sample.get("bag"),
                                   load=experiments.dig(sample, "save", "load"))
                        if len(encode(row)) <= 3500:
                            found[tag, who] = row
                        else:
                            partial = True
                except (AttributeError, ValueError, TypeError, KeyError, IndexError, RecursionError):
                    partial = True
            if not budget:
                partial = True
                break
        return {"archived": True, "truncated": partial, "fixtures": list(found.values())}

    def results(self, sid):
        # Only fixed local archive names. An archived report is evidence,
        # never an instruction to replay a missed step.
        validate_path(self.root.parent, directory=True)
        validate_path(self.root, directory=True)
        if sid is None:
            path = self.root / "runtime.json"
            validate_path(path)
            with path.open("rb") as stream:
                sid = decode(stream.read(4097)).get("session")
        if (not isinstance(sid, str) or not re.fullmatch("[a-fA-F0-9]{32}", sid)
                or self.monitor_session not in (None, sid)):
            raise Unavailable("No matching session")
        folder = self.root.parent / "logs"
        validate_path(folder, directory=True)
        import heapq
        files = heapq.nlargest(33, ((int(m[1]), p.name) for p in folder.glob(f"experiment-{sid}-*.json")
                                 if (m := re.fullmatch(rf"experiment-{sid}-([0-9]{{1,20}})-[a-f0-9]{{8}}\.json", p.name))))
        rows = []
        for seq, filename in reversed(files[:32]):
            source = folder / filename
            validate_path(source)
            with source.open("rb") as stream:
                raw = stream.read(MAX_BYTES + 1)
            if len(raw) > MAX_BYTES:
                raise Unavailable("Oversized experiment report")
            report = decode(raw)
            if (report["session"] != sid or report["from"] != seq
                    or not isinstance(report["steps"], list) or not 1 <= len(report["steps"]) <= 12):
                raise Unavailable("Invalid experiment report")
            rows.append({"from": seq, "status": str(report["status"])[:16],
                         **({"suite": report["suite"]} if report.get("suite") in experiments.SUITES else {}),
                         "steps": [{"step": str(r["step"])[:24], "status": str(r["status"])[:16],
                                    "result": str(r.get("reason") or r.get("result") or "")[:100]}
                                   for r in report["steps"]]})
        return {"session": sid, "truncated": len(files) > 32, "runs": rows}

    def _call(self, name, args):
        if name == "compare_runs":
            if self.monitor_session is not None:
                raise Unavailable("Outside monitor scope")
            return experiments.compare(self.results(args["baseline"]), self.results(args["session"]))
        if name == "fixtures":
            return self.fixtures(**args)
        if name == "results":
            return self.results(args.get("session"))
        if name == "session":
            import subprocess
            session = sibling("session")
            try:
                action = args.get("action", "status")
                if action in ("stop", "restart"):
                    if session.control(self.root, "status").get("session") != args["session"]:
                        raise Unavailable("Session changed. Check status first")
                return session.control(self.root, action)
            except RuntimeError as exc:
                raise Unavailable(str(exc)) from None
            except subprocess.SubprocessError:
                raise Unavailable("Controller failed. Check the validation logs") from None
        if name == "report" and (self.root / "runtime.json").exists():
            validate_path(self.root.parent, directory=True)
            validate_path(self.root, directory=True)
            path = self.root / "runtime.json"
            validate_path(path)
            with path.open("rb") as f:
                runtime = decode(f.read(4097))
            sid = runtime.get("session")
            if (not isinstance(sid, str) or not re.fullmatch("[a-fA-F0-9]{32}", sid)
                    or self.monitor_session not in (None, sid)):
                raise Unavailable("Invalid monitor session")
            state = {"session": sid}
        elif name == "capture" and self.monitor_session is None and not (self.root / "state.json").exists():
            startup = sibling("capture")
            try:
                sid, _, _ = startup._target(self.root)
            except RuntimeError as exc:
                raise Unavailable(str(exc)) from None
            state = {"session": sid, "seq": 0, "diagnostics": {"automation": True}}
        else:
            state = self.snapshot()
        if name in experiments.VIEWS:
            automation = self.automated(state)
            result = experiments.inspect(state, name, idle(state), automation)
            if name == "capabilities" and automation:
                result["actions"].extend(placements.capabilities(state))
            return result
        if name in placements.ACTIONS:
            return placements.Runner(self, experiments, idle, Unavailable).run(name, state, args)
        if name == "report":
            path = self.root / "report.json"
            validate_path(path)
            with path.open("rb") as f:
                data = decode(f.read(MAX_BYTES + 1))
            if not isinstance(data, dict) or data.get("session") != state["session"]:
                raise Unavailable("No current session report")
            if len(encode(data)) > MAX_BYTES:
                raise Unavailable("Oversized monitor report")
            return data
        if name == "capture":
            if not self.automated(state):
                raise Unavailable("Capture requires a managed validation session")
            try:
                frames = sibling("capture").capture(self.root, **args)
            except RuntimeError as exc:
                raise Unavailable(str(exc)) from None
            if state["seq"] and self.snapshot()["session"] != state["session"]:
                raise Unavailable("Session changed during capture")
            return {"session": state["session"], "seq": state["seq"],
                    "frames": [base64.b64encode(png).decode("ascii") for png in frames]}
        if name == "experiment" or name in experiments.AUTOMATION:
            if self.monitor_session is not None or args["session"] != state["session"]:
                raise Unavailable("Wrong session or monitor scope")
            steps = ([name] if name != "experiment" else
                     args.get("steps") or experiments.SUITES[args["suite"]])
            if any(step in experiments.AUTOMATION or step in experiments.PREVIEWS or step == "awaitleft"
                   for step in steps):
                if not self.automated(state):
                    raise Unavailable("Start a managed validation session first")
            report = experiments.run(steps, state, self.snapshot, self.send_step, idle, Unavailable)
            if "suite" in args:
                report["suite"] = args["suite"]
                experiments.cleanup(report, state, self.snapshot, self.send_step, idle, Unavailable)
            # One immutable file per run. Failure to archive must never mask a
            # submission or cause the same action to be sent a second time.
            if self.automated(state):
                report["archived"] = False
                try:
                    logs = self.root.parent / "logs"
                    validate_path(logs, directory=True)
                    key = f"{state['session']}-{state['seq']}-{secrets.token_hex(4)}"
                    with (logs / f"experiment-{key}.json").open("xb") as out:
                        out.write(encode(report | {"archived": True}))
                    report["archived"] = True
                except (OSError, Unavailable):
                    pass
            return report
        return self.exchange(name, state, args)

    def send_step(self, step, state):
        fresh = self.snapshot()
        if (experiments.context(fresh) != experiments.context(state) or fresh["seq"] < state["seq"]
                or (step not in experiments.CLEANUP and not experiments.eligible(step, fresh, idle))):
            raise Unavailable("World no longer eligible")
        if step in experiments.OBJECTS:
            old = experiments.dig(state, "diagnostics", "object") or {}
            live = experiments.dig(fresh, "diagnostics", "object") or {}
            if not live or any(old.get(k) != live.get(k) for k in
                               ("serial", "stage", "verified", "changes", "saved", "opened", "inspections", "model_key", "assets")):
                raise Unavailable("Native object changed before submission")
        if step in experiments.ENTITIES:
            experiments.guard_pair(step, fresh, Unavailable)
            if experiments.pair_identity(state) != experiments.pair_identity(fresh):
                raise Unavailable("Entity pair changed before submission")
        if step == "openobject":
            experiments.guard_prop("spawnbag", fresh, Unavailable)
        if step in experiments.AUTOMATION and not self.automated(fresh):
            raise Unavailable("Managed validation ended")
        if step in experiments.CRATES or step in experiments.PERMITS:
            experiments.guard_feature(step, fresh, Unavailable)
            if experiments.identity(step, state) != experiments.identity(step, fresh):
                raise Unavailable("Crate or permit changed before submission")
        if step in experiments.PHYSICAL or step in experiments.SELECTORS or step == "previewclear":
            experiments.guard_prop(step, fresh, Unavailable)
            prior = experiments.dig(state, "diagnostics", "physical") or {}
            live = experiments.dig(fresh, "diagnostics", "physical") or {}
            if (any(prior.get(k) != live.get(k) for k in ("serial", "persistent", "kind", "item", "selected"))
                    or experiments.site_identity(prior.get("site")) != experiments.site_identity(live.get("site"))
                    or step in ("takebag", *experiments.TARGETS) and experiments.equipment(state) != experiments.equipment(fresh)):
                raise Unavailable("Physical placement or equipment changed before submission")
        return self.exchange(step, fresh, {})

    def exchange(self, name, state, args):
        travel = name in experiments.TRAVEL
        try:
            if name == "state":
                return state
            if name == "registry":
                return self.registry(state, **args)
            if name in ("money", "inventory", "diagnostics"):
                return inspect_sample(state, name)
            if name == "events":
                return self.page(state, **args)
            if name == "watch":
                return self.watch(state, **args)
            if not state["ready"]:
                raise Unavailable("Playground is not ready for commands")
            if self.monitor_session is not None and name not in MONITOR_ACTIONS:
                raise Unavailable("Outside monitor scope")
            if (self.monitor_session is not None or travel or name in ("bagpreview", "survey")) and not idle(state):
                raise Unavailable("Wait for idle outdoor free roam on foot")
            request = {"session": state["session"], "seq": state["seq"], "utc_ms": now_ms(),
                       "id": secrets.token_hex(16), "action": name}
            if name in ("inspectplacement", "openplacement"):
                request["name"] = args["name"]
            physical = experiments.dig(state, "diagnostics", "physical") or {}
            if (name in experiments.PHYSICAL or name in experiments.SELECTORS or args.get("site") == "physical_site") and "selected" in physical:
                request["placement"] = physical["selected"]
            if travel:
                if args["session"] != state["session"] or not self.automated(state):
                    raise Unavailable("Travel requires the current managed validation session")
                if "travel" not in state["diagnostics"]:
                    raise Unavailable("This Playground build does not expose travel")
                request.update(actor=state["frame"]["actor"])
                for field in ("site", "x", "y", "z"):
                    if field in args:
                        request[field] = args[field]
            self.publish(request)
        except (OSError, ValueError, RecursionError):
            raise Unavailable("Cannot read the playground or publish the request") from None
        deadline = time.monotonic() + (6 if travel else 2)
        queued = False
        while time.monotonic() < deadline:
            time.sleep(0.05)
            try:
                current = self.snapshot()
            except (Unavailable, OSError, ValueError, RecursionError):
                continue
            if current["session"] != request["session"] or current["seq"] < request["seq"]:
                break
            ack = current.get("ack")
            if travel:
                if (not current["ready"] or experiments.context(current) != experiments.context(state)
                        or type(experiments.dig(current, "frame", "actor")) is not int
                        or not self.automated(current)):
                    break
                if current["seq"] == request["seq"]:
                    continue
                if isinstance(ack, dict) and ack.get("id") == request["id"]:
                    if ack.get("result") != "Travel queued":
                        raise Unavailable(f"Travel rejected: {ack.get('result')}")
                    queued = True
                receipt = experiments.dig(current, "diagnostics", "travel")
                if queued and isinstance(receipt, dict) and receipt.get("id") == request["id"]:
                    if receipt.get("status") == "failed":
                        raise Unavailable("Travel failed: " + encode(receipt).decode("ascii"))
                    if receipt.get("status") == "confirmed":
                        return {"session": current["session"], "seq": current["seq"], "actor": request["actor"],
                                "id": request["id"], "status": "confirmed", "travel": receipt,
                                "frame": current["frame"]}
                continue
            if isinstance(ack, dict) and ack.get("id") == request["id"] and "result" in ack:
                return {"id": request["id"], "result": ack["result"]}
        raise Unavailable(f"Outcome unknown for {request['id']}. Check state before any retry")


def tools(manage=False):
    return [{"name": "playground_" + name, "description": desc,
             "inputSchema": {"type": "object", "properties": OPTIONS.get(name, {}),
                             "additionalProperties": False,
                             **({"required": ["session"]} if name in experiments.AUTOMATION or name == "experiment" else {}),
                             **({"required": list(OPTIONS[name])} if name in experiments.TRAVEL or name in placements.ACTIONS or name == "compare_runs" else {}),
                             **({"oneOf": [{"required": ["steps"]}, {"required": ["suite"]}]} if name == "experiment" else {})},
             "annotations": {"readOnlyHint": name in READS, "openWorldHint": False}}
            for name, desc in (TOOLS | CONTROL if manage else TOOLS).items()]


class Server:
    def __init__(self, bridge):
        self.bridge = bridge
        self.negotiated = self.ready = False

    def handle(self, msg):
        if not isinstance(msg, dict):
            return error(None, -32600, "Invalid request")
        key = msg.get("id")
        method = msg.get("method")
        params = msg.get("params", {})
        if msg.get("jsonrpc") != "2.0" or not isinstance(method, str):
            return error(None, -32600, "Invalid request")
        if "id" not in msg:
            if method == "notifications/initialized" and self.negotiated:
                self.ready = True
            return None
        if type(key) not in (int, str):
            return error(None, -32600, "Invalid request ID")
        if not isinstance(params, dict):
            return error(key, -32602, "Expected parameter object")
        if method == "initialize" and not self.negotiated:
            version = params.get("protocolVersion")
            result = {"protocolVersion": version if version in VERSIONS else VERSIONS[0],
                      "capabilities": {"tools": {}},
                      "serverInfo": {"name": "vickimod-playground", "version": "0.3.0"}}
            self.negotiated = True
        elif method == "ping":
            result = {}
        elif not self.ready:
            return error(key, -32002, "Initialize the server first")
        elif method == "tools/list":
            result = {"tools": tools(self.bridge.manage)}
        elif method == "tools/call":
            name = params.get("name")
            args = params.get("arguments", {})
            if (not isinstance(name, str) or not name.startswith("playground_")
                    or name.removeprefix("playground_") not in self.bridge.tools
                    or not valid_args(name.removeprefix("playground_"), args)):
                return error(key, -32602, "Use an advertised tool and its declared arguments")
            try:
                value = self.bridge.call(name.removeprefix("playground_"), **args)
                images = value.pop("frames") if name == "playground_capture" else []
                text = encode(value).decode("ascii")
                failed = name == "playground_experiment" or name.removeprefix("playground_") in experiments.AUTOMATION
                failed = failed and value.get("status") not in ("pass", "pending")
            except Unavailable as exc:
                text, failed, images = str(exc), True, []
            content = [{"type": "text", "text": text}]
            content.extend({"type": "image", "mimeType": "image/png", "data": data} for data in images)
            result = {"content": content, "isError": failed}
        else:
            return error(key, -32601, "Method not found")
        return {"jsonrpc": "2.0", "id": key, "result": result}


def error(key, code, message):
    return {"jsonrpc": "2.0", "id": key, "error": {"code": code, "message": message}}


def serve(server):
    stream = sys.stdin.buffer
    while line := stream.readline(MAX_BYTES + 1):
        if len(line) > MAX_BYTES:
            while line and not line.endswith(b"\n"):
                line = stream.readline(MAX_BYTES + 1)
            reply = error(None, -32600, "Oversized request")
        else:
            try:
                reply = server.handle(decode(line))
            except (ValueError, RecursionError):
                reply = error(None, -32700, "Invalid JSON")
        if reply is not None:
            sys.stdout.buffer.write(encode(reply) + b"\n")
            sys.stdout.buffer.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--manage", action="store_true", help="Allow local validation lifecycle control")
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("operation", nargs="?", default="stdio", choices=["stdio", *TOOLS, *CONTROL])
    for field, spec in CLI_OPTIONS.items():
        parser.add_argument("--" + field.replace("_", "-"),
                            type={"integer": int, "number": float, "array": json.loads}.get(spec["type"], str),
                            choices=spec.get("enum"))
    args = parser.parse_args()
    options = {k: v for k, v in vars(args).items() if k in CLI_OPTIONS and v is not None}
    if not valid_args(args.operation, options):
        parser.error("Invalid tool options")
    try:
        bridge = Bridge(args.root, manage=args.manage)
        if args.operation == "stdio":
            serve(Server(bridge))
        else:
            print(encode(bridge.call(args.operation, **options)).decode("ascii"))
    except Unavailable as exc:
        print(str(exc), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
