"""Exercise the CLI and actual MCP stdio process against disposable files."""

import importlib.util
import json
import os
from pathlib import Path
from types import SimpleNamespace
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().with_name("bridge.py")
SPEC = importlib.util.spec_from_file_location("bridge", SCRIPT)
bridge = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(bridge)


def rpc(method, key=1, **params):
    req = {"jsonrpc": "2.0", "method": method, "params": params}
    if key is not None:
        req["id"] = key
    return json.dumps(req)


class Protocol(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "playground"
        self.root.mkdir()
        self.cli = [sys.executable, "-I", "-B", str(SCRIPT), "--root", str(self.root)]
        self.server = bridge.Bridge(self.root)
        self.command = self.root / "command.json"
        self.state = {"session": "ab" * 16, "seq": 24, "utc_ms": bridge.now_ms(),
                      "ready": True, "actor": "Lucia"}
        self.save()

    def save(self, **kwargs):
        path = self.root / "state.tmp"
        path.write_bytes(bridge.encode(self.state | kwargs))
        os.replace(path, self.root / "state.json")

    def stdio(self, *messages):
        seq = [rpc("initialize", 1, protocolVersion="2025-11-25",
                   capabilities={}, clientInfo={"name": "test", "version": "1"}),
               rpc("notifications/initialized", None), *messages]
        run = subprocess.run(self.cli, input="\n".join(seq) + "\n", capture_output=True,
                             text=True, timeout=5, check=True)
        self.assertFalse(run.stderr)
        return [json.loads(line) for line in run.stdout.splitlines()]

    def test_stdio_discovery_read_and_invalid_commands(self):
        replies = self.stdio(rpc("tools/list", 2),
                             rpc("tools/call", 3, name="playground_state", arguments={}),
                             rpc("tools/call", 4, name="playground_mark", arguments={"x": 0}),
                             rpc("tools/call", 5, name="playground_exec"),
                             rpc("tools/call", None, name="playground_notify"),
                             "{", rpc("ping", 6))
        self.assertEqual(replies[0]["result"]["protocolVersion"], "2025-11-25")
        names = {item["name"] for item in replies[1]["result"]["tools"]}
        self.assertEqual(names, {"playground_" + k for k in bridge.TOOLS})
        self.assertEqual(json.loads(replies[2]["result"]["content"][0]["text"]), self.state)
        self.assertEqual([row["error"]["code"] for row in replies[3:6]], [-32602, -32602, -32700])
        self.assertEqual(replies[-1]["result"], {})
        self.assertFalse(self.command.exists())

    def test_cli_and_stdio_with_plugin_ack(self):
        for mode in ("mark", "stdio"):
            with self.subTest(mode=mode):
                self.save(utc_ms=bridge.now_ms())
                with subprocess.Popen(self.cli + [mode], text=True, stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
                    try:
                        if mode == "stdio":
                            proc.stdin.write("\n".join([
                                rpc("initialize", protocolVersion="2025-06-18"),
                                rpc("notifications/initialized", None),
                                rpc("tools/call", 2, name="playground_mark")]) + "\n")
                            proc.stdin.flush()
                        deadline = time.monotonic() + 3
                        while not self.command.exists() and time.monotonic() < deadline:
                            time.sleep(0.01)
                        request = json.loads(self.command.read_bytes())
                        self.command.unlink()
                        self.assertRegex(request["id"], "^[a-f0-9]{32}$")
                        self.assertEqual(request["action"], "mark")
                        self.assertEqual(request["seq"], 24)
                        self.assertEqual(request["session"], self.state["session"])
                        self.assertEqual(set(request), {"session", "seq", "utc_ms", "action", "id"})
                        ack = {"id": request["id"], "result": "queued"}
                        self.save(seq=25, ack=ack)
                        out, err = proc.communicate(timeout=4)
                        self.assertEqual(proc.returncode, 0, err)
                        if mode == "stdio":
                            out = json.loads(out.splitlines()[-1])["result"]["content"][0]["text"]
                        self.assertEqual(json.loads(out), ack)
                    finally:
                        if proc.poll() is None:
                            proc.kill()

    def test_stale_unready_and_invalid_state(self):
        for values in ({"utc_ms": bridge.now_ms() - 3001},
                       {"utc_ms": bridge.now_ms() + 60000}, {"ready": False},
                       {"session": "abc\n"}, {"seq": True}, {"seq": -1}):
            self.save(**values)
            with self.assertRaises(bridge.Unavailable):
                self.server.call("clear")
            self.assertFalse(self.command.exists())
        self.save(utc_ms=0)
        replies = self.stdio(rpc("tools/call", name="playground_notify"))
        self.assertTrue(replies[1]["result"]["isError"])
        self.assertFalse(self.command.exists())

    def test_cannot_replace_a_pending_command(self):
        for target in (self.command, self.root / "COMMAND.tmp"):
            target.write_bytes(b"existing")
            with self.assertRaises(bridge.Unavailable):
                self.server.call("sample")
            self.assertEqual(target.read_bytes(), b"existing")
            target.unlink()
        with self.assertRaises(bridge.Unavailable):
            self.server.call("../notify")
        self.assertFalse(self.command.exists())

    def test_no_second_request_on_timeout_or_session_change(self):
        for new in (self.state | {"ack": {"id": "other", "result": "ok"}},
                    self.state | {"session": "00" * 16}):
            with patch.object(self.server, "snapshot", side_effect=[self.state, new]), \
                    patch.object(bridge.time, "monotonic", side_effect=[0, 1, 3]):
                with self.assertRaisesRegex(bridge.Unavailable, "Outcome unknown"):
                    self.server.call("ping")
            self.assertEqual(json.loads(self.command.read_bytes())["action"], "ping")
            self.command.unlink()

    def test_bounded_events(self):
        rows = [dict(self.state, seq=n) for n in range(800)]
        rows.append(dict(self.state, session="ff" * 16))
        (self.root / "events.jsonl").write_bytes(
            b"\n".join(map(bridge.encode, rows)) + b"\n{bad}\n{")
        events = self.server.call("events")["events"]
        self.assertEqual([s["seq"] for s in events], list(range(768, 800)))

    def journal(self, *rows):
        (self.root / "history.jsonl").write_bytes(
            b"".join(bridge.encode(self.state | row) + b"\n" for row in rows))

    def test_cursor_across_large_sparse_journal(self):
        self.journal(*[dict(seq=n * 5, changes=["vehicle_entered"] if n % 97 == 0 else [],
                            padding="x" * 900) for n in range(1, 2301)])
        self.save(seq=11500, utc_ms=bridge.now_ms())
        recent = self.server.call("events", limit=2)
        self.assertEqual([e["seq"] for e in recent["events"]], [11495, 11500])
        self.assertTrue(recent["overflow"])
        self.assertFalse(recent["more"])
        cursor = 0
        seen = []
        for _ in range(20):
            page = self.server.call("events", after=cursor, topic="vehicle",
                                    session=self.state["session"], limit=4)
            self.assertFalse(page["overflow"])
            self.assertGreater(page["cursor"], cursor)
            cursor = page["cursor"]
            seen.extend(e["seq"] for e in page["events"])
            if not page["more"]:
                break
        self.assertEqual(cursor, 11500)
        self.assertEqual(seen, list(range(485, 11501, 485)))
        self.assertFalse(self.command.exists())

    def test_filtered_history_and_rolling_fallback(self):
        base = dict(balances=[0, 10000, 0], bag=[])
        self.journal(dict(base, seq=1), dict(base, seq=6, changes=["vehicle_entered"]),
                     dict(base, seq=9, bag=[[15, 4]], debit=[1, 2, 3, 400, [400, 0]]))
        tail = self.root / "events.jsonl"
        tail.write_bytes(b"\n".join(bridge.encode(self.state | {"seq": i}) for i in (9, 15, 22))
                         + b"\n{bad}\n{")
        for topic in ("inventory", "money", "debit"):
            page = self.server.call("events", after=1, topic=topic)
            self.assertEqual([e["seq"] for e in page["events"]], [9])
        self.save(history_truncated=True)
        page = self.server.call("events", after=6)
        self.assertTrue(page["overflow"])
        self.assertEqual([e["seq"] for e in page["events"]], [9, 15, 22])
        with self.assertRaises(bridge.Unavailable):
            self.server.call("events", session="a" * 32, after=6)

    def test_declarative_watch_matches_only_requested_actor_and_change(self):
        self.journal(dict(seq=2, frame={"actor": 0}, changes=["world_ready"]),
                     dict(seq=8, frame=None, changes=["world_reset"]),
                     dict(seq=9, frame={"actor": 1}, changes=["world_ready"]),
                     dict(seq=11, frame={"actor": 1}, changes=["vehicle_entered"]),
                     dict(seq=15, frame={"actor": 1}, changes=["vehicle_exited"]))
        page = self.server.call("events", topic="actor", actor=1, after=0)
        self.assertEqual([e["seq"] for e in page["events"]], [9])
        page = self.server.call("watch", topic="vehicle", change="vehicle_exited",
                                actor=1, after=0, timeout_ms=0)
        self.assertEqual([e["seq"] for e in page["events"]], [15])
        self.assertFalse(self.command.exists())

    def test_stale_large_journal_falls_back_to_current_rolling_file(self):
        self.save(history_truncated=True)
        old = bridge.encode(self.state | {"session": "ff" * 16, "padding": "x" * 1000})
        (self.root / "history.jsonl").write_bytes((old + b"\n") * 1100)
        (self.root / "events.jsonl").write_bytes(bridge.encode(self.state) + b"\n")
        page = self.server.call("events", after=0)
        self.assertEqual(page["events"], [self.state])
        self.assertTrue(page["overflow"])

    def test_watch_starts_now_resumes_and_stops_on_session_change(self):
        self.journal(dict(seq=24, changes=["vehicle_entered"]))
        before = self.server.call("watch", topic="vehicle", timeout_ms=0)
        self.assertEqual(before["cursor"], 24)
        self.assertTrue(before["timed_out"])
        with patch.object(bridge.time, "sleep", side_effect=lambda t: self.journal(
                dict(seq=24), dict(seq=25, changes=["vehicle_exited"]))) as sleep:
            result = self.server.call("watch", after=24, topic="vehicle", timeout_ms=500)
            self.assertEqual(sleep.call_count, 1)
        self.assertFalse(result["timed_out"])
        self.assertEqual(result["cursor"], 25)
        with patch.object(bridge.time, "sleep",
                          side_effect=lambda t: self.save(session="cd" * 16)):
            with self.assertRaisesRegex(bridge.Unavailable, "Session changed"):
                self.server.call("watch", after=25, timeout_ms=500)
        self.assertFalse(self.command.exists())

    def test_read_only_views_and_cli(self):
        self.save(frame={"actor": 1}, balances=[7911, 468899, 1000000],
                  debit=[6543, 2, 33, 4400, [4400, 0]],
                  posting={"gross": 5250, "deduction": 25}, settlement={"reports": 5},
                  payment={"report": 1234}, pickup={"trial": {"status": 3}},
                  world_loot={"marker": True}, inventory_tree={"rows": [{"children": 3}]},
                  bag=[[42, 2]], loot=[{"id": 42, "count": 2, "name": "Jewelry"}],
                  loot_observation={"id": 42}, experiment={"status": "preview"})
        self.journal(dict(seq=5, changes=["world_ready"]))
        replies = self.stdio(rpc("tools/call", 2, name="playground_money"),
                             rpc("tools/call", 3, name="playground_inventory"),
                             rpc("tools/call", 4, name="playground_watch",
                                 arguments={"after": 0, "timeout_ms": 0, "topic": "world"}))
        money, inventory, watched = [json.loads(r["result"]["content"][0]["text"])
                                     for r in replies[1:]]
        self.assertEqual(money["checking"], 468899)
        self.assertEqual(money["debit"]["amount"], 4400)
        self.assertEqual(money["posting"]["deduction"], 25)
        self.assertEqual(money["settlement"]["reports"], 5)
        self.assertEqual(money["payment"]["report"], 1234)
        self.assertEqual(inventory["pickup"]["trial"]["status"], 3)
        self.assertTrue(inventory["world_loot"]["marker"])
        self.assertEqual(inventory["inventory_tree"]["rows"][0]["children"], 3)
        self.assertEqual(inventory["loot"][0]["name"], "Jewelry")
        self.assertEqual(inventory["loot_observation"]["id"], 42)
        self.assertEqual(inventory["experiment"]["status"], "preview")
        self.assertEqual(watched["cursor"], 5)
        out = subprocess.check_output(self.cli + ["events", "--topic", "world", "--after", "0",
                                                  "--session", self.state["session"]])
        self.assertEqual(json.loads(out)["events"], watched["events"])
        self.save()
        self.assertIsNone(self.server.call("money")["cash"])
        self.assertIsNone(self.server.call("inventory")["loot"])
        self.assertFalse(self.command.exists())

    def test_filters_never_expose_code_or_forward_arguments(self):
        requests = [rpc("tools/call", n, name="playground_watch", arguments=args)
                    for n, args in enumerate([
                        {"topic": "money or true"}, {"after": False}, {"limit": 33},
                        {"timeout_ms": 10001}, {"timeout_ms": -1}, {"session": "abc"},
                        {"path": "elsewhere"}, {"script": "run"}, {"action": "clear"},
                        {"name": "mark"}, {"topic": []}, [True], None], 2)]
        requests.extend([rpc("tools/call", 20, name="playground_notify", arguments={"limit": 1}),
                         rpc("tools/call", 21, name="playground_events", arguments={"timeout_ms": 1})])
        replies = self.stdio(*requests)
        self.assertEqual([r["error"]["code"] for r in replies[1:]], [-32602] * len(requests))
        self.assertFalse(self.command.exists())

    def test_declines_hardlinks_and_oversized_records(self):
        path = self.root / "state.json"
        path.write_bytes(b"x" * 65537)
        with self.assertRaises(bridge.Unavailable):
            self.server.call("state")
        self.save()
        try:
            os.link(path, self.root / "events.jsonl")
        except PermissionError:
            # Restricted Windows test runners can forbid creating hard links.
            info = SimpleNamespace(st_mode=path.stat().st_mode, st_nlink=2)
            with patch.object(Path, "lstat", return_value=info):
                with self.assertRaises(bridge.Unavailable):
                    bridge.validate_path(path)
            return
        with self.assertRaises(bridge.Unavailable):
            self.server.call("events")

    def idle_frame(self):
        return dict(actor=0, mission=False, interior=False, clock_paused=False,
                    vehicle=None, wanted=0, velocity={"x": 0, "y": 0, "z": 0})

    def travel_ready(self):
        self.state.update(frame=self.idle_frame(), diagnostics={"automation": True, "busy": False,
                                                               "travel": {"status": "idle"}})
        self.save()
        (self.root / "runtime.json").write_bytes(bridge.encode(dict(automation=True, session=self.state["session"])))
        return self.state["session"]

    def test_travel_schemas_and_limits(self):
        session = self.travel_ready()
        xyz = dict(session=session, x=-15000, y=15000, z=-200)
        schemas = {t["name"]: t["inputSchema"] for t in self.stdio(rpc("tools/list"))[1]["result"]["tools"]}
        for name in bridge.experiments.TRAVEL:
            schema = schemas["playground_" + name]
            self.assertEqual(set(schema["required"]), set(schema["properties"]))
            self.assertFalse(schema["additionalProperties"])
            self.assertIn(name, self.server.call("capabilities")["actions"])
            self.assertFalse(bridge.valid_args(name, {}))
            self.assertFalse(bridge.valid_args("experiment", dict(session=session, steps=[name])))
        for site in ("physical_site", "loot_plan", "interaction", "curb_permit", "garage_permit"):
            self.assertTrue(bridge.valid_args("teleport_to_site", dict(session=session, site=site)))
        for name in ("teleport_to_coordinates", "set_waypoint"):
            self.assertTrue(bridge.valid_args(name, xyz))
            self.assertTrue(bridge.valid_args(name, xyz | dict(z=2000.0)))
            for bad in (dict(x=True), dict(y="0"), dict(x=float("nan")), dict(z=float("inf")),
                        dict(x=15001), dict(y=-15001), dict(z=-201), dict(z=2000.1), dict(actor=1)):
                with self.assertRaises(bridge.Unavailable):
                    self.server.call(name, **(xyz | bad))
            for key in xyz:
                self.assertFalse(bridge.valid_args(name, {k: v for k, v in xyz.items() if k != key}))
        self.assertFalse(bridge.valid_args("teleport_to_site", dict(session=session, site="other")))
        self.assertFalse(bridge.valid_args("teleport_to_waypoint", xyz))
        self.assertFalse(self.command.exists())

    def test_travel_requires_idle_managed_world(self):
        session = self.travel_ready()
        for change in (dict(frame=dict(self.idle_frame(), vehicle=1)),
                       dict(frame=dict(self.idle_frame(), actor=False)),
                       dict(diagnostics=dict(self.state["diagnostics"], busy=True)),
                       dict(diagnostics=dict(self.state["diagnostics"], automation=False)),
                       dict(diagnostics=dict(busy=False, automation=True))):
            self.save(**change)
            with self.assertRaises(bridge.Unavailable):
                self.server.call("return_to_previous_position", session=session)
        self.save()
        with self.assertRaises(bridge.Unavailable):
            self.server.call("return_to_previous_position", session="ff" * 16)
        with patch.object(self.server, "monitor_session", session), self.assertRaises(bridge.Unavailable):
            self.server.call("return_to_previous_position", session=session)
        (self.root / "runtime.json").unlink()
        with self.assertRaises(bridge.Unavailable):
            self.server.call("return_to_previous_position", session=session)
        self.assertFalse(self.command.exists())

    def test_travel_round_trip(self):
        session = self.travel_ready()
        for name, params in (("teleport_to_coordinates", dict(x=2, y=-4.5, z=3.1)),
                             ("set_waypoint", dict(x=2, y=-4.5, z=3.1)),
                             ("teleport_to_site", dict(site="physical_site")),
                             ("teleport_to_waypoint", {}), ("return_to_previous_position", {})):
            self.save()
            def tick(_):
                cmd = json.loads(self.command.read_bytes())
                self.assertEqual(cmd, dict(session=session, seq=24, utc_ms=cmd["utc_ms"], action=name,
                                           id=cmd["id"], actor=0, **params))
                seq = self.server.snapshot()["seq"] + 1
                ack = dict(id=cmd["id"], result="Travel queued") if seq == 25 else None
                receipt = dict(id="old" if seq == 25 else cmd["id"], status="pending" if seq == 26 else "confirmed")
                self.save(seq=seq, ack=ack, diagnostics=dict(self.state["diagnostics"], travel=receipt))
            with patch.object(bridge.time, "sleep", side_effect=tick):
                result = self.server.call(name, session=session, **params)
            self.assertEqual(result["seq"], 27)
            self.assertEqual(result["travel"], self.server.call("player")["travel"])
            self.command.unlink()

    def test_travel_never_resubmits_on_failure_or_changed_context(self):
        session = self.travel_ready()
        key = "ab" * 16
        ack = dict(id=key, result="Travel queued")
        current = dict(self.state, seq=25, ack=ack)
        for change, error in ((dict(session="ff" * 16), "Outcome unknown"),
                              (dict(frame=dict(self.idle_frame(), actor=1)), "Outcome unknown"),
                              (dict(save=dict(revision=3)), "Outcome unknown"),
                              (dict(ack=dict(id=key, result="No site")), "Travel rejected"),
                              (dict(diagnostics=dict(automation=True, travel=dict(id=key, status="failed"))),
                               "Travel failed"),
                              ({}, "Outcome unknown")):
            with patch.object(self.server, "snapshot", side_effect=[self.state, current | change]), \
                    patch.object(bridge.secrets, "token_hex", return_value=key), \
                    patch.object(bridge.time, "monotonic", side_effect=[0, 1, 7]), \
                    patch.object(self.server, "publish") as submit, self.assertRaisesRegex(bridge.Unavailable, error):
                self.server.call("teleport_to_waypoint", session=session)
            submit.assert_called_once()

    def test_diagnostics_guard_and_registry_paging(self):
        diag = {"busy": False}
        frame = self.idle_frame()
        self.save(frame=frame, diagnostics=diag)
        self.assertEqual(self.server.call("diagnostics")["diagnostics"], diag)
        path = self.root / "registry.json"
        record = {"session": self.state["session"], "seq": 22, "extra": 123,
                  "primary": [{"key": n, "status": "loaded", "ignored": 123} for n in range(768)],
                  "fallback": [0xfffffffe]}
        path.write_bytes(bridge.encode(record))
        page = self.server.call("registry", offset=767, limit=1)
        self.assertEqual(page["next"], 768)
        self.assertEqual(page["rows"], [{"key": 767, "status": "loaded"}])
        self.assertNotIn("extra", page)
        page = self.server.call("registry", offset=768, limit=1)
        self.assertIsNone(page["next"])
        self.assertEqual(page["rows"], [{"key": 0xfffffffe, "status": "fallback"}])
        for kw in ({"offset": -1}, {"session": "00" * 16}, {"limit": 33}, {"file": "a"}):
            with self.assertRaises(bridge.Unavailable):
                self.server.call("registry", **kw)
        for kwargs in ({"session": "aa" * 16}, {"seq": 25}, {"fallback": [2**32], "primary": []},
                       {"primary": [{"key": 1, "status": "status?"}]}):
            path.write_bytes(bridge.encode(record | kwargs))
            with self.assertRaises(bridge.Unavailable):
                self.server.call("registry")
        path.write_bytes(b" " * (512 * 1024 + 1))
        with self.assertRaises(bridge.Unavailable):
            self.server.call("registry")
        self.assertFalse(self.command.exists())

    def test_retired_overlay_actions_are_unavailable(self):
        self.save(frame=self.idle_frame(), diagnostics={"busy": False})
        tools = {tool["name"] for tool in bridge.tools()}
        for name in ("beacon", "dismiss"):
            self.assertNotIn("playground_" + name, tools)
            with self.assertRaisesRegex(bridge.Unavailable, "Unsupported operation"):
                self.server.call(name)
        self.assertFalse(self.command.exists())

    def test_idle_gating_and_monitor_scope(self):
        diag = {"busy": False}
        frame = self.idle_frame()
        for changes in [{"actor": None}, {"mission": True}, {"interior": True}, {"wanted": 1},
                        {"clock_paused": True}, {"vehicle": {}}, {"velocity": {"x": 0}},
                        {"velocity": {"x": 0.8, "y": 0.8, "z": 0}}]:
            self.save(frame=frame | changes, diagnostics=diag)
            for tool in ("survey", "bagpreview"):
                with self.assertRaises(bridge.Unavailable):
                    self.server.call(tool)
        for changes in ({"busy": 0}, {"busy": True}):
            self.save(frame=frame, diagnostics=diag | changes)
            with self.assertRaises(bridge.Unavailable):
                self.server.call("survey")
        self.save(frame=frame, diagnostics=diag)
        with patch.dict(os.environ, VICKIMOD_MONITOR_SESSION=self.state["session"]):
            client = bridge.Bridge(self.root)
            for tool in ("mark", "clear", "notify", "bagpreview"):
                with self.assertRaises(bridge.Unavailable):
                    client.call(tool)
            self.save(frame=frame, diagnostics=diag, session="11" * 16)
            with self.assertRaises(bridge.Unavailable):
                client.call("survey")
        self.assertFalse(self.command.exists())

    def test_monitor_stdio_roundtrip_and_eof(self):
        # Real watcher and bridge, with a disposable plugin simulation.
        monitor = SCRIPT.with_name("monitor.py")
        report = self.root.parent / "monitor.jsonl"
        env = dict(os.environ, VICKIMOD_PLAYGROUND_SESSION=self.state["session"])
        frame = self.idle_frame()
        actions, ack = [], None
        start = time.monotonic()
        with subprocess.Popen([sys.executable, "-I", "-B", monitor, self.root, report],
                              stdin=subprocess.PIPE, stderr=subprocess.PIPE, env=env) as proc:
            try:
                while time.monotonic() < start + 18 and proc.poll() is None:
                    if self.command.exists():
                        request = bridge.decode(self.command.read_bytes())
                        self.command.unlink()
                        self.assertEqual(request["session"], self.state["session"])
                        name = request["action"]
                        actions.append(name)
                        ack = {"id": request["id"], "result": "ok"}
                    elapsed = time.monotonic() - start
                    self.state["seq"] += 1
                    try:
                        self.save(utc_ms=bridge.now_ms(), frame=frame, ack=ack,
                                  diagnostics={"busy": elapsed < 0.8},
                                  pickup={"equipment": {"counts": [[9], [13 + int("survey" in actions)]]},
                                          "receipts": [{"before": [9, 13], "observed": [9, 14]}, None]
                                          if "survey" in actions else [None, None]})
                    except PermissionError:
                        # Atomic replacement can conflict with an open Windows reader.
                        pass
                    # Comparison may precede the final verdict on cold loads.
                    if report.exists() and b'"regression"' in report.read_bytes():
                        break
                    time.sleep(0.025)
                _, err = proc.communicate(timeout=8)
                self.assertEqual(proc.returncode, 0, err)
            finally:
                if proc.poll() is None:
                    proc.kill()
        self.assertEqual(actions, ["ping", "sample", "survey"])
        rows = [json.loads(s) for s in report.read_text().splitlines()]
        self.assertEqual(rows[-1]["event"], "disconnected")
        last = json.loads((self.root / "report.json").read_text())
        self.assertEqual(last["phase"], "ended")
        self.assertEqual(last["last_completed"]["actions"]["survey"], "ok")
        diff, = [row for row in rows if row["event"] == "comparison"]
        self.assertCountEqual(diff["changed"], ["equipment", "receipts"])
        self.assertEqual(diff["after"]["equipment"]["counts"], [[9], [14]])
        self.assertEqual(diff["after"]["receipts"][0]["observed"], [9, 14])

    def test_preinit_and_unsupported_version(self):
        server = bridge.Server(self.server)
        call = json.loads(rpc("tools/call", name="playground_clear"))
        self.assertEqual(server.handle(call)["error"]["code"], -32002)
        reply = server.handle(json.loads(rpc("initialize", protocolVersion="unsupported")))
        self.assertEqual(reply["result"]["protocolVersion"], bridge.VERSIONS[0])
        self.assertEqual(server.handle(call)["error"]["code"], -32002)
        self.assertFalse(self.command.exists())


if __name__ == "__main__":
    unittest.main()
