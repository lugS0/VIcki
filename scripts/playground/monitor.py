"""Validation wrapper child. Keep one MCP stdio server alive until wrapper EOF."""
import argparse
import importlib.util
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import threading
import time

SCRIPT = Path(__file__).resolve().with_name("bridge.py")
spec = importlib.util.spec_from_file_location("bridge", SCRIPT)
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)


class Client:
    def __init__(self, proc):
        self.proc = proc
        self.serial = 0
        self.invoke("initialize", {"protocolVersion": bridge.VERSIONS[0], "capabilities": {},
                                    "clientInfo": {"name": "vickimod-monitor", "version": "1"}})
        self.invoke("notifications/initialized", {}, notification=True)

    def invoke(self, method, params, notification=False):
        self.serial += 1
        request = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notification:
            request["id"] = self.serial
        self.proc.stdin.write(bridge.encode(request) + b"\n")
        self.proc.stdin.flush()
        if not notification:
            reply = bridge.decode(self.proc.stdout.readline(1024 * 1024))
            if reply.get("id") != self.serial or "result" not in reply:
                raise RuntimeError("MCP response mismatch")
            return reply["result"]

    def call(self, name):
        result = self.invoke("tools/call", {"name": "playground_" + name, "arguments": {}})
        text = result["content"][0]["text"]
        if result["isError"]:
            raise bridge.Unavailable(text)
        return bridge.decode(text.encode("utf8"))


def summary(state):
    frame = state.get("frame") or {}
    diag = state.get("diagnostics") or {}
    pickup = state.get("pickup") or {}
    trial = pickup.get("trial") or {}
    props = diag.get("props") or {}
    physical = diag.get("physical") or {}
    return {"ready": state["ready"], "actor": frame.get("actor"),
            "mission": frame.get("mission"), "balances": state.get("balances"),
            "bag": state.get("bag"), "trial": trial.get("status"),
            "visual": (state.get("world_loot") or {}).get("native"),
            "equipment": pickup.get("equipment"), "receipts": pickup.get("receipts"),
            "positions": pickup.get("positions"), "item_order": pickup.get("item_order"),
            "target": pickup.get("target"), "reason": pickup.get("reason"),
            "permit": diag.get("permit"), "settlement": state.get("settlement"),
            # Keep state transitions, without a log entry for every frame.
            "props": {k: props.get(k) for k in ("serial", "stage", "renderer_status", "depth_mode", "inspections")},
            "physical": {k: physical.get(k) for k in ("serial", "stage", "destination", "review", "reason", "site")},
            "registry": diag.get("registry"),
            "merchants": diag.get("merchants")}


class Monitor:
    def __init__(self, client, report, root):
        self.client = client
        self.report = report
        self.previous = self.baseline = None
        self.actor = self.since = self.deadline = None
        self.last_seq = 0
        self.prev_time = None
        self.root = root
        self.phase = None
        self.context = None
        self.started = False
        self.checked = {}
        self.last_run = -100
        self.locked = False
        self.sessions = 0
        self.deferrals = 0
        self.verdict = None
        self.last_completed = None

    def log(self, event, **data):
        line = bridge.encode({"event": event, "utc_ms": bridge.now_ms(),
                              "seq": self.last_seq, **data})
        if self.report.tell() < 8 * 1024 * 1024:
            self.report.write(line + b"\n")
            self.report.flush()

    def publish(self):
        record = {"phase": self.phase, "session": os.environ["VICKIMOD_PLAYGROUND_SESSION"],
                  "seq": self.last_seq, "run": self.sessions, "utc_ms": bridge.now_ms(),
                  "last_completed": self.last_completed,
                  "actions": self.checked, "verdict": self.verdict, "locked": self.locked}
        path = self.root / ("report-" + secrets.token_hex(8) + ".tmp")
        try:
            with path.open("xb") as out:
                out.write(bridge.encode(record))
            os.replace(path, self.root / "report.json")
        except OSError:
            self.log("report_unavailable")
            path.unlink(missing_ok=True)

    def phase_change(self, value):
        if self.phase != value:
            self.phase = value
            self.log("phase", phase=value)
            self.publish()

    def action(self, name):
        try:
            ack = self.client.call(name)
        except bridge.Unavailable as exc:
            # Only atomic publication conflicts prove this probe never ran.
            # An acknowledgement timeout remains ambiguous and locks the run.
            if (name in bridge.MONITOR_ACTIONS and str(exc) == bridge.QUEUE_BUSY
                    and self.deferrals < 3):
                self.deferrals += 1
                self.log("queue_busy", action=name)
                self.since = None
                self.started = False
                self.publish()
                return False
            self.log("unconfirmed", action=name, reason=str(exc))
            self.checked[name] = "unconfirmed"
            self.locked = True
            self.publish()
            return False
        result = ack["result"]
        self.log("ack", action=name, result=result)
        self.checked[name] = result
        return result in bridge.experiments.ACKS[name] or result == "ok"

    def tick(self, stop):
        try:
            state = self.client.call("state")
        except bridge.Unavailable:
            self.since = None
            self.phase_change("stale" if self.last_seq else "waiting")
            return
        if state["seq"] <= self.last_seq:
            return
        self.last_seq = state["seq"]
        now = time.monotonic()
        if self.prev_time is None or now - self.prev_time > 1.5:
            self.since = None
        self.prev_time = now
        context = (state.get("ready"), bridge.experiments.dig(state, "frame", "actor"),
                   bridge.experiments.dig(state, "save", "load", "generation"))
        if context != self.context:
            self.context = context
            self.deferrals = 0
            self.started = False
            self.since = self.baseline = self.verdict = None
            self.checked = {}
        phase = ("loading" if not state["ready"] else "paused" if (state.get("frame") or {}).get("clock_paused")
                 else "idle" if bridge.idle(state) else "occupied")
        self.phase_change(phase)
        view = summary(state)
        if view != self.previous:
            self.log("change", **{k: v for k, v in view.items()
                                 if self.previous is None or self.previous[k] != v})
            self.previous = view
        if self.started:
            if self.verdict is None and now >= self.deadline:
                if self.baseline is not None:
                    self.log("comparison", changed=[k for k in view if view[k] != self.baseline[k]],
                             after=view)
                    self.baseline = None
                checks = bridge.experiments.checks(state)
                # On cold loads the world can be interactive before the first
                # wallet and inventory snapshots. Observe only, never repeat
                # the requests or defer a failure.
                if (self.completed and "fail" not in checks.values()
                        and now < self.deadline + 10
                        and any(checks[k] == "unavailable" for k in ("inventory_owner", "balances"))):
                    return
                self.verdict = {"checks": checks,
                                "status": ("blocked" if not self.completed else
                                           "fail" if "fail" in checks.values() else
                                           "incomplete" if "unavailable" in checks.values() else "pass")}
                self.last_completed = {"run": self.sessions, "seq": self.last_seq, "actions": self.checked.copy(),
                                       "verdict": self.verdict, "actor": self.actor}
                self.log("regression", **self.verdict)
                self.publish()
            return
        if not bridge.idle(state):
            self.since = None
            return
        if self.since is None or self.actor != view["actor"]:
            self.since, self.actor = now, view["actor"]
            return
        if self.locked or now - self.since < 3 or now - self.last_run < 8:
            return
        self.started = True
        self.sessions += 1
        self.last_run = now
        self.completed = False
        self.baseline = view
        self.log("baseline", **view)
        # Recheck current state before every command. Never resend an ambiguous action.
        for name in bridge.MONITOR_ACTIONS:
            if name in self.checked:
                continue
            try:
                current = self.client.call("state")
            except bridge.Unavailable:
                self.log("interrupted", action=name)
                self.since = None
                self.started = False
                return
            if stop.is_set() or not bridge.idle(current) or bridge.experiments.context(current) != bridge.experiments.context(state):
                self.log("interrupted", action=name)
                self.since = None
                self.started = False
                return
            if not self.action(name):
                break
        else:
            self.completed = True
        self.publish()
        self.deadline = time.monotonic() + 2


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    session = os.environ.get("VICKIMOD_PLAYGROUND_SESSION", "")
    if not re.fullmatch("[a-fA-F0-9]{32}", session):
        parser.error("Validation session required")
    stop = threading.Event()

    def wait_for_parent():
        try:
            os.read(sys.stdin.fileno(), 1)
        finally:
            stop.set()

    threading.Thread(target=wait_for_parent, daemon=True).start()
    with args.report.open("xb") as report, subprocess.Popen(
            [sys.executable, "-I", "-B", SCRIPT, "--root", args.root, "stdio"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            env=dict(os.environ, VICKIMOD_MONITOR_SESSION=session)) as proc:
        try:
            monitor = Monitor(Client(proc), report, args.root)
            monitor.log("connected")
            while not stop.wait(0.35):
                monitor.tick(stop)
            monitor.phase_change("ended")
            monitor.log("disconnected")
        finally:
            proc.stdin.close()
            proc.wait(timeout=5)


if __name__ == "__main__":
    main()
