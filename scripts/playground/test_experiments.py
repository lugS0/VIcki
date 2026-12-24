"""Run with python -I -B. Fixtures never target a real game or profile."""
from pathlib import Path
import importlib.util
import json
import os
import io
import tempfile
import time
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("bridge", Path(__file__).with_name("bridge.py"))
b = importlib.util.module_from_spec(spec)
spec.loader.exec_module(b)
e = b.experiments


class Tests(unittest.TestCase):
    def placement_state(self, seq=4, active=True):
        state = self.prop_state("idle", seq, serial=0)
        origin = dict(x=1., y=2., z=1.)
        state["frame"] = self.state["frame"] | dict(position=origin)
        rows = []
        if active:
            for i, name in enumerate(b.placements.NAMES):
                p = dict(x=1 + (i-1)*2, y=6., z=1.)
                rows.append(dict(name=name, point=p, position=p, radius=5.300000190734863, owner=None, locked=False,
                                 model_key=e.REGISTERED["spawnsupply" if not i else "spawncase"][1],
                                 stage="present", verified=True, serial=i + 10,
                                 renewals=0, access=("allowed", "denied", "payment")[i], inspections=0,
                                 consumed=False, cooldown_ms=0, label=name,
                                 loot=[dict(item=k, count=n) for k, n in zip(e.LOOSE_ITEMS, (3, 2))]))
        state["diagnostics"].update(travel=dict(status="idle"), placements=dict(
            available=True, active=active, clearing=False, config="world.json",
            anchor=origin if active else None, rows=rows, checkout=dict(stage="idle")))
        return state

    def test_named_placement_schemas_and_guards(self):
        name = "playground.supply"
        schemas = {tool["name"]: tool["inputSchema"] for tool in b.tools()}
        for op in b.placements.ACTIONS:
            fields = {"session": self.sid}
            if op in b.placements.NAMED:
                fields.update(name=name)
            if op == "placement_lifecycle":
                fields.update(x=18, y=4, z=1)
            self.assertTrue(b.valid_args(op, fields))
            self.assertEqual(set(schemas["playground_" + op]["required"]), set(fields))
            self.assertFalse(b.valid_args(op, fields | {"file": "other"}))
            self.assertFalse(b.valid_args(op, fields | {"name": "playground.unknown"}))
            self.assertFalse(b.valid_args("experiment", dict(session=self.sid, steps=[op])))
        target = self.placement_state()
        data = target["diagnostics"]["placements"]
        self.state = target
        self.write()
        self.assertEqual(self.client.call("placements")["placements"], data)
        with patch.object(self.client, "publish") as send:
            for row in data["rows"]:
                with self.assertRaises(b.Unavailable):
                    self.client.call("openplacement", session=self.sid, name=row["name"])
            data["rows"][1]["inspections"] = 1
            data["rows"][2].update(inspections=1, access="allowed")
            self.write()
            for label in b.placements.NAMES[1:]:
                with self.assertRaises(b.Unavailable):
                    self.client.call("openplacement", session=self.sid, name=label)
            data["checkout"]["stage"] = "confirm"
            self.write()
            with self.assertRaises(b.Unavailable):
                self.client.call("inspectplacement", session=self.sid, name=name)
            data["checkout"]["stage"] = "idle"
            data["rows"][0].update(consumed=True, inspections=1)
            self.write()
            with self.assertRaises(b.Unavailable):
                self.client.call("openplacement", session=self.sid, name=name)
            data["rows"][1]["name"] = name
            self.write()
            with self.assertRaises(b.Unavailable):
                self.client.call("inspectplacement", session=self.sid, name=name)
            send.assert_not_called()

    def test_activation_inspection_and_release_require_receipts(self):
        fresh = self.placement_state(active=False)
        live = self.placement_state(5)
        inspected = self.placement_state(6)
        inspected["diagnostics"]["placements"]["rows"][2]["inspections"] = 1
        gone = self.placement_state(7, False)
        for op, first, last in [("loadplacements", fresh, live), ("inspectplacement", live, inspected),
                                ("clearplacements", inspected, gone)]:
            args = dict(session=self.sid)
            if op == "inspectplacement":
                args["name"] = "playground.pass"
            with (patch.object(self.client, "snapshot", side_effect=[first, first, last]),
                  patch.object(self.client, "exchange", return_value=dict(id="abc", result=b.placements.ACKS[op])) as publish,
                  patch.object(time, "sleep")):
                proof = self.client.call(op, **args)
            self.assertEqual(proof["status"], "pass")
            publish.assert_called_once_with(op, first, args)

    def test_openplacement_requires_inspection_and_confirmed_native_contents(self):
        old = self.placement_state()
        old["diagnostics"]["placements"]["rows"][0]["inspections"] = 1
        after = self.placement_state(6)
        after["diagnostics"]["placements"]["rows"][0].update(inspections=1, consumed=True)
        after["diagnostics"].update(self.prop_state("present", 6, bag=True)["diagnostics"])
        bag = after["diagnostics"]["physical"]
        bag.update(bound=True, source="native_inventory", inventory_probe=8)
        for bad in (False, True):
            if bad:
                bag.update(contents=e.JEWEL_CONTENTS, quantity=3)
            with (patch.object(self.client, "snapshot", side_effect=[old, old, after]),
                  patch.object(self.client, "exchange", return_value=dict(id="abc", result="Physical spawn queued")) as publish,
                  patch.object(time, "sleep")):
                if bad:
                    with self.assertRaises(b.Unavailable):
                        self.client.call("openplacement", session=self.sid, name="playground.supply")
                else:
                    proof = self.client.call("openplacement", session=self.sid, name="playground.supply")
                    self.assertEqual(proof["physical"], bag)
                publish.assert_called_once()

    def test_placement_lifecycle_confirms_release_return_and_serial_replacement(self):
        old = self.placement_state(4)
        origin = old["frame"]["position"]
        away = dict(x=18., y=4., z=1.)
        departure = dict(id="abc", status="confirmed", action="teleport_to_coordinates", actor=0,
                         origin=origin, observed=away, target=away, previous=origin)
        arrival = dict(id="def", status="confirmed", action="return_to_previous_position", actor=0,
                       origin=away, observed=origin, target=origin, previous=None)
        gone = self.placement_state(6)
        gone["frame"]["position"] = away
        gone["diagnostics"]["travel"] = departure
        home = self.placement_state(8)
        home["diagnostics"]["travel"] = arrival
        for r in gone["diagnostics"]["placements"]["rows"]:
            r.update(stage="removed", verified=False)
        for r in home["diagnostics"]["placements"]["rows"]:
            r["serial"] += 3
        for s in (old, gone, home):
            s["diagnostics"]["placements"]["rows"][0].update(consumed=True, access="unavailable")
        args = dict(session=self.sid, name="playground.supply", **away)
        for bad in (False, True):
            if bad:
                gone["diagnostics"]["travel"] = departure | dict(id="moved")
            with (patch.object(self.client, "snapshot", side_effect=[old, old, gone, home]),
                  patch.object(self.client, "exchange", side_effect=[dict(seq=5, id="abc", travel=departure),
                                                                    dict(seq=7, id="def", travel=arrival)]) as send,
                  patch.object(time, "sleep"),
                  patch.object(time, "monotonic", side_effect=[0, 1.5, 1.5, 2, 2.5])):
                if bad:
                    with self.assertRaises(b.Unavailable):
                        self.client.call("placement_lifecycle", **args)
                    self.assertEqual(send.call_count, 1)
                else:
                    proof = self.client.call("placement_lifecycle", **args)
                    self.assertEqual(proof["placement"]["serial"], 13)
                    self.assertTrue(proof["placement"]["consumed"])
                    self.assertEqual(proof["prior_serial"], 10)
                    self.assertEqual([c.args[0] for c in send.call_args_list],
                                     ["teleport_to_coordinates", "return_to_previous_position"])

    def test_initial_grounding_is_bounded_and_does_not_relax_live_identity(self):
        old = self.placement_state()["diagnostics"]["placements"]["rows"][1]
        ground = dict(old, point=dict(old["point"], z=.083))
        self.assertFalse(b.placements.same_point(old, ground))
        old.update(serial=0, stage="ready", verified=False)
        self.assertTrue(b.placements.same_point(old, ground))
        for delta in (dict(x=2.), dict(z=-1.)):
            bad = dict(ground, point=dict(ground["point"], **delta))
            self.assertFalse(b.placements.same_point(old, bad))

    def test_placement_approach_uses_recorded_anchor_and_preserves_return(self):
        before, after = self.placement_state(), self.placement_state(6)
        origin = before["frame"]["position"] = dict(x=22., y=2., z=1.)
        anchor = after["diagnostics"]["placements"]["anchor"]
        receipt = dict(id="abc", action="teleport_to_coordinates", status="confirmed", actor=0,
                       origin=origin, target=anchor, observed=anchor, previous=origin)
        after["diagnostics"]["travel"] = receipt
        args = dict(session=self.sid, name="playground.locked")
        before["diagnostics"]["placements"]["rows"][1].update(stage="ready", serial=0, verified=False)
        after["diagnostics"]["placements"]["rows"][1]["point"]["z"] = .083
        with (patch.object(self.client, "snapshot", side_effect=[before, before, after]),
              patch.object(self.client, "exchange", return_value=dict(seq=5, id="abc", travel=receipt)) as send,
              patch.object(time, "sleep")):
            proof = self.client.call("approachplacement", **args)
        self.assertEqual(proof["travel"]["previous"], origin)
        send.assert_called_once_with("teleport_to_coordinates", before, dict(session=self.sid, **anchor))
        before["diagnostics"]["travel"] = receipt
        with (patch.object(self.client, "snapshot", return_value=before),
              patch.object(self.client, "exchange") as send, self.assertRaises(b.Unavailable)):
            self.client.call("approachplacement", **args)
        send.assert_not_called()

    def test_placement_commands_publish_only_expected_wire_arguments(self):
        state = self.placement_state()
        for op in b.placements.ACKS:
            args = dict(session=self.sid)
            if op in b.placements.NAMED:
                args["name"] = "playground.supply"
            ack = dict(id="id", result=b.placements.ACKS[op])
            with (patch.object(self.client, "snapshot", return_value=state | dict(ack=ack)),
                  patch.object(self.client, "publish") as send, patch.object(time, "sleep"),
                  patch.object(b.secrets, "token_hex", return_value="id")):
                self.assertEqual(self.client.exchange(op, state, args), ack)
            request = send.call_args.args[0]
            self.assertEqual(request, dict(seq=state["seq"], utc_ms=request["utc_ms"], action=op, id="id", **args))

    def pair(self, serial=1, **fields):
        assets = {n: {"model": m, "status": 3} for n, m in e.REGISTERED.values()}
        rows = dict(saved=False, placements=None, streaming=fields.get("streaming", False))
        for i, (side, (_, model)) in enumerate(zip(e.SIDES, e.REGISTERED.values())):
            rows[side] = dict(serial=serial + i if serial else 0, model_key=model,
                              verified=bool(serial), stage="present" if serial else "idle",
                              position=dict(x=3 * i, y=4, z=1), heading=350,
                              changes=1, inspections=0, consumed=False, cooldown_ms=0, renewals=0)
            rows[side].update(fields.get(side, {}))
        if fields.get("saved"):
            rows["saved"] = True
            rows["placements"] = [dict(key=i, model=int(r["model_key"], 16), point=r["position"],
                                       heading=r["heading"], consumed=r["consumed"],
                                       cooldown_ms=r["cooldown_ms"]) for i, r in enumerate((rows["left"], rows["right"]), 1)]
        return self.state | dict(seq=fields.get("seq", 3), diagnostics=dict(
            automation=True, object=dict(assets=assets), entities=rows))

    def test_streaming_suite_observes_auto_return_without_sending_respawn(self):
        active = dict(saved=True, streaming=True)
        start = self.pair(0)
        live = self.pair(**active)
        left = dict(inspections=1)
        removed = dict(stage="removed", verified=False)
        consumed = left | removed | dict(consumed=True, cooldown_ms=3970)
        waiting = self.pair(**active, left=consumed)
        renewed = dict(renewals=1)
        returned = self.pair(**active, left=dict(serial=3), right=renewed)
        stopped = self.pair(saved=True, left=removed | dict(serial=3), right=removed | renewed)
        stream = iter(enumerate([
            start, self.pair(), self.pair(), self.pair(saved=True),
            self.pair(saved=True), live, live, self.pair(**active, left=left),
            self.pair(**active, left=left), waiting, waiting,
            self.pair(**active, left=consumed | dict(cooldown_ms=100), right=renewed),
            self.pair(**active, left=consumed | dict(cooldown_ms=0, stage="creating", serial=3), right=renewed),
            returned, returned, stopped, stopped, self.pair(0),
        ], start["seq"]))
        calls = []

        def read():
            seq, state = next(stream)
            elapsed = 4000 if seq >= start["seq"] + 12 else 0
            return state | dict(seq=seq, utc_ms=start["utc_ms"] + elapsed)

        def send(step, state):
            calls.append(step)
            return dict(id=step, result=e.ACKS[step][0])

        with patch.object(time, "sleep"):
            report = e.run(e.SUITES["streaming"], start, read, send, lambda _: True, b.Unavailable)
        self.assertEqual(report["status"], "pass", report)
        self.assertEqual(calls, ["spawnpair", "keeppair", "streampair", "inspectleft",
                                 "consumeleft", "stopstream", "forgetpair"])
        self.assertNotIn("id", report["steps"][5])
        self.assertNotIn("awaitleft", b.ACTIONS)
        self.assertIn("streaming", e.inspect(start, "capabilities", True, True)["suites"])
        del start["diagnostics"]["entities"]["streaming"]
        self.assertNotIn("streaming", e.inspect(start, "capabilities", True, True)["suites"])

    def test_streaming_rejects_manual_conflicts_and_changed_receipts(self):
        active = dict(saved=True, streaming=True)
        stream = self.pair(**active)
        for action in ("spawnpair", "keeppair", "restorepair", "removepair", "forgetpair",
                       "respawnleft", "streampair"):
            with self.assertRaises(b.Unavailable):
                e.guard_pair(action, stream, b.Unavailable)
        with self.assertRaises(b.Unavailable):
            e.guard_pair("streampair", self.pair(), b.Unavailable)
        with self.assertRaises(b.Unavailable):
            e.guard_pair("stopstream", self.pair(saved=True), b.Unavailable)
        self.assertIsNone(e.proof("streampair", self.pair(saved=True), self.pair(seq=4, saved=True)))
        consumed = self.pair(**active, left=dict(stage="removed", verified=False, consumed=True, cooldown_ms=700))
        e.guard_pair("inspectright", consumed, b.Unavailable)
        with self.assertRaises(b.Unavailable):
            e.guard_pair("inspectleft", consumed, b.Unavailable)
        inspected = self.pair(**active, seq=4, left=dict(stage="removed", verified=False, consumed=True, cooldown_ms=200),
                              right=dict(inspections=1))
        self.assertEqual(e.proof("inspectright", consumed, inspected)[0], "pass")
        for after in (self.pair(**active, seq=4), self.pair(**active, seq=4, left=dict(serial=3), right=dict(serial=5)),
                      self.pair(saved=True, seq=4, left=dict(serial=3))):
            self.assertEqual(e.proof("awaitleft", consumed, after | dict(utc_ms=consumed["utc_ms"] + 900))[0], "uncertain")
        with patch.object(time, "monotonic", side_effect=[0, 0, 0, 15]):
            report = e.run(["awaitleft", "stopstream"], consumed, lambda: consumed,
                           lambda *_: self.fail("Unexpected send"), lambda _: True, b.Unavailable)
        self.assertEqual(report["status"], "uncertain")
        self.assertEqual(report["remaining"], ["stopstream"])

    def test_awaitleft_rejects_early_creation_and_missing_timestamp(self):
        active = dict(saved=True, streaming=True)
        old = self.pair(**active, left=dict(stage="removed", verified=False, consumed=True, cooldown_ms=3900))
        for stage in ("requested", "streaming", "creating", "present"):
            new = self.pair(**active, seq=4, left=dict(stage=stage, verified=stage == "present", serial=3))
            new["utc_ms"] = old["utc_ms"] + 3719
            self.assertEqual(e.proof("awaitleft", old, new)[0], "fail")
        new["utc_ms"] += 1
        self.assertEqual(e.proof("awaitleft", old, new)[0], "pass")
        del new["utc_ms"]
        self.assertEqual(e.proof("awaitleft", old, new)[0], "uncertain")

    def test_cleanup_survives_missing_assets_without_recycling_uncertain_slots(self):
        removed = dict(stage="removed", verified=False)
        active = self.pair(saved=True, streaming=True)
        active["diagnostics"]["object"]["assets"].clear()
        unsure = self.pair(saved=True, streaming=True, left=dict(stage="uncertain", verified=False))
        gone = self.pair(seq=4, saved=True, left=removed, right=removed)
        for state in (active, unsure):
            e.guard_pair("stopstream", state, b.Unavailable)
            self.assertEqual(e.proof("stopstream", state, gone)[0], "uncertain")
            caps = e.inspect(state, "capabilities", True, True)
            self.assertEqual(set(caps["actions"]) & set(e.ENTITIES), {"stopstream"})
            self.assertNotIn("streaming", caps["suites"])
            state["diagnostics"]["entities"]["streaming"] = False
            with self.assertRaises(b.Unavailable):
                e.guard_pair("forgetpair", state, b.Unavailable)
            self.assertNotIn("forgetpair", e.inspect(state, "capabilities", True, True)["actions"])
        gone["diagnostics"]["object"]["assets"].clear()
        self.assertIn("forgetpair", e.inspect(gone, "capabilities", True, True)["actions"])
        e.guard_pair("forgetpair", gone, b.Unavailable)
        forgotten = self.pair(0, seq=5)
        forgotten["diagnostics"]["object"]["assets"].clear()
        self.assertEqual(e.proof("forgetpair", gone, forgotten)[0], "pass")
        gone["diagnostics"]["entities"]["placements"][0]["model"] = 123
        with self.assertRaises(b.Unavailable):
            e.guard_pair("forgetpair", gone, b.Unavailable)

    def test_stopstream_releases_partial_and_unmaterialized_pairs(self):
        inactive = dict(serial=0, verified=False, stage="ready")
        for right in ({}, inactive):
            start = self.pair(saved=True, streaming=True, left=inactive, right=right)
            e.guard_pair("stopstream", start, b.Unavailable)
            stopped = self.pair(saved=True, seq=4, left=inactive,
                                right=right or dict(stage="removed", verified=False))
            self.assertEqual(e.proof("stopstream", start, stopped)[0], "pass")
            stopped["diagnostics"]["entities"]["placements"] = None
            self.assertEqual(e.proof("stopstream", start, stopped)[0], "fail")

    def test_entity_pair_suite_waits_for_confirmation_and_cooldown(self):
        left = dict(inspections=1)
        right = dict(inspections=1)
        moved = left | dict(changes=2, heading=20, position=dict(x=-.65, y=4, z=1))
        removed = dict(stage="removed", verified=False)
        consumed = moved | removed | dict(consumed=True, cooldown_ms=4000)
        new = moved | dict(serial=3, changes=1)
        start = self.pair(0)
        calls = []
        frames = iter(enumerate([
            start, self.pair(right=dict(stage="creating", verified=False)), self.pair(),
            self.pair(), self.pair(left=left), self.pair(left=left), self.pair(left=left, right=right),
            self.pair(left=left, right=right), self.pair(left=moved, right=right),
            self.pair(left=moved, right=right), self.pair(left=consumed, right=right),
            self.pair(left=consumed, right=right),
            self.pair(left=consumed | dict(cooldown_ms=15), right=right),
            self.pair(left=consumed | dict(cooldown_ms=0), right=right), self.pair(left=new, right=right),
            self.pair(left=new, right=right), self.pair(left=new | removed, right=right | removed),
        ], start["seq"]))

        def read():
            seq, state = next(frames)
            return state | dict(seq=seq)

        def send(step, state):
            calls.append(step)
            if step == "respawnleft":
                self.assertEqual(state["diagnostics"]["entities"]["left"]["cooldown_ms"], 0)
            return dict(id=step, result=e.ACKS[step][0])

        with patch.object(time, "sleep"):
            report = e.run(e.SUITES["entity_pair"], start, read, send, lambda _: True, b.Unavailable)
        self.assertEqual(report["status"], "pass", report)
        self.assertEqual(calls, e.SUITES["entity_pair"])
        self.assertIn("entity_pair", e.inspect(start, "capabilities", True, True)["suites"])
        self.assertNotIn("entity_pair", e.inspect(self.state, "capabilities", True, True)["suites"])
        self.assertEqual(e.inspect(start, "entities", True, False)["entities"], start["diagnostics"]["entities"])

    def test_pair_identity_model_and_sibling_must_survive(self):
        old = self.pair()
        for bad in (dict(serial=1), dict(serial=4), dict(inspections=2), dict(changes=2),
                    dict(model_key="other"), dict(position=dict(x=4, y=4, z=1))):
            after = self.pair(seq=4, left=dict(inspections=1), right=bad)
            self.assertEqual(e.proof("inspectleft", old, after)[0], "uncertain")
            with patch.object(self.client, "snapshot", return_value=after), self.assertRaises(b.Unavailable):
                self.client.send_step("inspectleft", old)
        self.assertIsNone(e.proof("inspectleft", old, self.pair(seq=4)))
        missing = self.pair(0)
        missing["diagnostics"]["object"]["assets"].clear()
        with self.assertRaises(b.Unavailable):
            e.guard_pair("spawnpair", missing, b.Unavailable)
        consumed = self.pair(left=dict(consumed=True, stage="removed", verified=False))
        self.assertEqual(e.proof("respawnleft", consumed, self.pair(seq=4))[0], "uncertain")

    def test_pair_restore_keeps_consumed_left_and_saved_pose(self):
        removed = dict(stage="removed", verified=False)
        left = removed | dict(consumed=True, cooldown_ms=1000, serial=0)
        old = self.pair(0, saved=True, left=left)
        new = self.pair(4, seq=4, saved=True, left=left | dict(cooldown_ms=900))
        self.assertEqual(e.proof("keeppair", self.pair(), self.pair(seq=4, saved=True))[0], "pass")
        e.guard_pair("restorepair", old, b.Unavailable)
        self.assertEqual(e.proof("restorepair", old, new)[0], "pass")
        with self.assertRaises(b.Unavailable):
            e.guard_pair("respawnleft", new, b.Unavailable)
        e.guard_pair("removepair", new, b.Unavailable)
        gone = self.pair(4, seq=5, saved=True, left=left, right=removed)
        self.assertEqual(e.proof("removepair", new, gone)[0], "pass")
        self.assertEqual(e.proof("forgetpair", gone, self.pair(0, seq=6))[0], "pass")
        new["diagnostics"]["entities"]["right"]["position"]["x"] = 6
        self.assertEqual(e.proof("restorepair", old, new)[0], "fail")

    def test_registered_objects_require_the_expected_model_before_and_after(self):
        rows = {n: {"model": m, "status": 3} for n, m in e.REGISTERED.values()}
        old = dict(seq=1, diagnostics=dict(object=dict(serial=0, stage="ready", assets=rows)))
        for cmd, (name, model) in e.REGISTERED.items():
            obj = dict(serial=1, stage="present", samples=2, frozen=True, verified=True,
                       model="custom", asset=name, model_key=model, stream=3, assets=rows)
            new = dict(seq=2, diagnostics=dict(object=obj))
            self.assertEqual(e.proof(cmd, old, new)[0], "pass")
            for key, bad in (("asset", "other_asset"), ("model_key", "0000"), ("assets", {})):
                new["diagnostics"]["object"] = obj | {key: bad}
                self.assertEqual(e.proof(cmd, old, new)[0], "fail")
        self.assertEqual(e.inspect(old, "nativeassets", True, True)["assets"], rows)

    def test_native_object_requires_serial_identity_and_readback(self):
        def state(seq, serial, **fields):
            return {"seq": seq, "diagnostics": {"object": {"serial": serial, **fields}}}
        start = state(1, 0, stage="ready")
        live = dict(stage="present", verified=True, model="custom", stream=3,
                    samples=3, frozen=True, changes=1, position=dict(x=0, y=0), heading=350)
        new = state(2, 1, **live)
        self.assertIsNone(e.proof("spawncustom", start, state(2, 1, stage="requested")))
        self.assertEqual(e.proof("spawncustom", start, new)[0], "pass")
        self.assertEqual(e.proof("spawnobject", start, new)[0], "fail")
        self.assertEqual(e.proof("spawncustom", start, state(2, 2, **live))[0], "uncertain")
        moved = state(3, 1, **(live | dict(changes=2, position=dict(x=.8, y=0), heading=35)))
        self.assertEqual(e.proof("moveobject", new, moved)[0], "pass")
        self.assertIsNone(e.proof("moveobject", new, state(3, 1, **live)))
        self.assertEqual(e.proof("removeobject", moved, state(4, 1, stage="removed", reason=0))[0], "pass")
        self.assertNotIn("openobject", e.STEPS)

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "playground"
        self.root.mkdir()
        self.client = b.Bridge(self.root)
        self.sid = "af" * 16
        self.state = {"session": self.sid, "seq": 2, "utc_ms": b.now_ms(), "ready": True,
                      "history_truncated": False, "frame": {
                          "time": [12, 1, 3], "actor": 0, "clock_paused": False,
                          "interior": False, "wanted": 0, "vehicle": None, "mission": False,
                          "position": dict(x=0, y=0, z=1), "heading": 0, "velocity": dict(x=0, y=0, z=0)},
                      "diagnostics": {"automation": True, "busy": False, "registry": {"status": "captured"}},
                      "save": {"revision": 1}, "inventory_tree": {"actor": 0}, "balances": [0, 100, 99]}
        self.write()
        (self.root / "runtime.json").write_bytes(b.encode({"session": self.sid, "automation": True}))

    def write(self):
        (self.root / "state.json").write_bytes(b.encode(self.state))

    def test_startup_waits_for_late_inventory_without_resubmitting_actions(self):
        spec = importlib.util.spec_from_file_location("monitor", Path(__file__).with_name("monitor.py"))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        calls = []

        class Client:
            def call(inner, name):
                calls.append(name)
                self.state["seq"] += 1
                return self.state

        monitor = module.Monitor(Client(), io.BytesIO(), self.root)
        monitor.context = (True, 0, None)
        monitor.started = monitor.completed = True
        monitor.baseline = module.summary(self.state)
        monitor.deadline = time.monotonic() - 1
        with patch.dict(os.environ, VICKIMOD_PLAYGROUND_SESSION=self.sid):
            self.state.pop("inventory_tree")
            monitor.tick(None)
            self.assertIsNone(monitor.verdict)
            self.state["inventory_tree"] = {"actor": 0}
            monitor.tick(None)
            self.assertEqual(monitor.verdict["status"], "pass")
            self.assertEqual(monitor.report.getvalue().count(b'"comparison"'), 1)
            monitor.baseline = module.summary(self.state)
            monitor.verdict = None
            monitor.deadline -= 11
            self.state.pop("balances")
            monitor.tick(None)
            self.assertEqual(monitor.verdict["status"], "incomplete")
            self.assertEqual(calls, ["state"] * 3)

    def test_monitor_defers_unpublished_probe_but_never_replays_an_ambiguous_one(self):
        spec = importlib.util.spec_from_file_location("monitor", Path(__file__).with_name("monitor.py"))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        calls = []

        class Client:
            def call(inner, name):
                if name == "state":
                    self.state["seq"] += 1
                    return self.state
                calls.append(name)
                if calls == ["ping", "sample"]:
                    raise module.bridge.Unavailable(module.bridge.QUEUE_BUSY)
                return {"result": "ok"}

        monitor = module.Monitor(Client(), io.BytesIO(), self.root)
        with patch.dict(os.environ, VICKIMOD_PLAYGROUND_SESSION=self.sid):
            from threading import Event
            stop = Event()
            monitor.tick(stop)
            monitor.since -= 4
            monitor.tick(stop)
            self.assertFalse(monitor.started)
            self.assertFalse(monitor.locked)
            self.assertEqual(calls, ["ping", "sample"])
            monitor.tick(stop)
            monitor.since -= 4
            monitor.last_run -= 9
            monitor.tick(stop)
            self.assertTrue(monitor.completed)
            self.assertEqual(calls, ["ping", "sample", "sample", "survey"])
            with patch.object(monitor.client, "call", side_effect=module.bridge.Unavailable("timeout")):
                self.assertFalse(monitor.action("sample"))
                self.assertTrue(monitor.locked)

    def test_crate_requires_a_new_serial_depth_and_renderer_reset(self):
        def sample(seq, stage, serial, **updates):
            crate = dict(asset="vickimod_playground.crate", enabled=True, stage=stage,
                         serial=serial, depth=True, depth_mode=2, renderer_status=2,
                         draws=1, inspections=0, position=dict(x=1, y=2, z=3))
            crate.update(updates)
            return self.state | dict(seq=seq, diagnostics=dict(props=crate))
        initial = sample(3, "idle", 0)
        live = sample(4, "drawn", 1)
        inspect = sample(5, "drawn", 1, inspections=1)
        removed = sample(6, "removed", 1, renderer_status=0, position=None)
        self.assertEqual(e.proof("spawncrate", initial, live)[0], "pass")
        self.assertEqual(e.proof("inspectcrate", live, inspect)[0], "pass")
        self.assertEqual(e.proof("clearcrate", inspect, removed)[0], "pass")
        self.assertIsNone(e.proof("spawncrate", live, inspect))
        for update in [dict(depth_mode=0), dict(depth=False), dict(draws=0), dict(renderer_status=3)]:
            self.assertIsNone(e.proof("spawncrate", initial, sample(4, "drawn", 1, **update)))
        self.assertIsNone(e.proof("clearcrate", live, sample(5, "removed", 1, position=None)))
        self.assertEqual(e.proof("clearcrate", live, sample(5, "removed", 2))[0], "uncertain")
        with self.assertRaises(b.Unavailable):
            e.guard_feature("spawncrate", live, b.Unavailable)

    def test_permit_preview_and_cancellation_require_unchanged_balances(self):
        def permit(seq, stage, **changes):
            p = dict(ready=True, stage=stage, actor=0, method="cash", price=1,
                     holders=[dict(cash="available", checking="available")],
                     position=dict(x=1, y=2, z=3), receipt=None)
            p.update(changes)
            return self.state | dict(seq=seq, diagnostics=dict(permit=p))
        initial, offer, end = permit(3, "idle"), permit(4, "offered"), permit(5, "cancelled")
        e.guard_feature("permitcash", initial, b.Unavailable)
        self.assertEqual(e.proof("permitcash", initial, offer)[0], "pass")
        self.assertEqual(e.proof("permitcancel", offer, end)[0], "pass")
        self.assertIsNone(e.proof("permitbank", initial, offer))
        self.assertIsNone(e.proof("permitcancel", offer, end | dict(balances=[10, 20, 30])))
        for stage in ("locked", "pending", "delivered"):
            with self.assertRaises(b.Unavailable):
                e.guard_feature("permitcancel", permit(3, stage), b.Unavailable)
            self.assertEqual(e.proof("permitcancel", offer, permit(5, stage))[0], "uncertain")
        with self.assertRaises(b.Unavailable):
            e.guard_feature("permitcash", permit(3, "idle", holders=[dict(cash="owned")]), b.Unavailable)
        for step, method in (("reviewcash", "cash"), ("reviewbank", "checking")):
            self.assertIn(step, b.ACTIONS)
            e.guard_feature(step, initial, b.Unavailable)
            review = permit(4, "review", method=method)
            self.assertEqual(e.proof(step, initial, review)[0], "pass")
            self.assertIsNone(e.proof(step, initial, offer))
            self.assertIsNone(e.proof(step, initial, review | dict(balances=[0, 99, 99])))
            self.assertEqual(e.proof(step, initial, permit(5, "pending", method=method))[0], "uncertain")
            with self.assertRaises(b.Unavailable):
                e.guard_feature(step, review, b.Unavailable)
            e.guard_feature("permitcancel", review, b.Unavailable)
            self.assertEqual(e.proof("permitcancel", review, permit(5, "cancelled", method=method))[0], "pass")
        self.assertNotIn("permitconfirm", b.ACTIONS)

    def test_placement_binds_bag_slot(self):
        old = self.prop_state("idle", 2, serial=0)
        old["diagnostics"]["physical"]["targeting"] = True
        e.guard_prop("keeppropb", old, b.Unavailable)
        live = self.site_state("present", 3, bag=False)
        obj = live["diagnostics"]["physical"]
        obj["destination"] = obj["site"]["destination"] = 456
        self.assertEqual(e.proof("keeppropb", old, live)[0], "pass")
        self.assertEqual(e.proof("keeppropa", old, live)[0], "fail")
        obj["site"]["destination"] = 123
        self.assertIsNone(e.proof("keeppropb", old, live))
        old["pickup"]["equipment"]["counts"][1] = [0, 0]
        with self.assertRaises(b.Unavailable):
            e.guard_prop("keeppropb", old, b.Unavailable)

    def test_vehicle_requires_identity_and_gesture(self):
        old = self.state
        old["diagnostics"].update(vehicle_demo=dict(owned=12, serial=1, state="present"), gesture=0)
        new = json.loads(json.dumps(old))
        new["seq"] += 1
        new["frame"]["vehicle"] = {"entity": 12}
        self.assertIsNone(e.proof("entervehicle",old,new))
        new["diagnostics"]["gesture"] = 1
        self.assertEqual(e.proof("entervehicle",old,new)[0], "pass")
        new["frame"]["vehicle"]["entity"] = 13
        self.assertEqual(e.proof("entervehicle",old,new)[0], "uncertain")
        self.assertTrue(e.eligible("exitvehicle", new, b.idle))
        self.assertFalse(e.eligible("entervehicle", new, b.idle))
        new["frame"]["velocity"]["x"] = 2
        self.assertFalse(e.eligible("exitvehicle", new, b.idle))
        self.assertNotIn("dropbag", e.AUTOMATION)
        new["diagnostics"]["vehicle_demo"] = dict(owned=None, serial=1, state="released", driven=True)
        self.assertEqual(e.proof("removevehicle", old, new)[0], "uncertain")
        new["diagnostics"]["vehicle_demo"]["driven"] = False
        status, evidence = e.proof("removevehicle", old, new)
        self.assertEqual(status, "pass")
        self.assertFalse(evidence["physical_removal_verified"])

    def test_wheel_drop_observation_requires_both_slots_and_same_serial(self):
        self.assertNotIn("watchdrop", e.STEPS)
        before = self.handoff(3)
        after = self.handoff(3, seq=5)
        self.assertIsNone(e.proof("watchdrop", before, after))
        after["pickup"] = self.handoff()["pickup"]
        result, proof = e.proof("watchdrop", before, after)
        self.assertEqual(result, "pass")
        self.assertFalse(proof["ground_object_verified"])
        after["diagnostics"]["physical"]["serial"] += 1
        self.assertEqual(e.proof("watchdrop", before, after)[0], "uncertain")

    def test_compare_named_suites_and_unpaired_runs(self):
        baseline = "ab" * 16
        self.assertTrue(b.valid_args("compare_runs", dict(session=self.sid, baseline=baseline)))
        self.assertFalse(b.valid_args("compare_runs", dict(session=self.sid, baseline=self.sid)))
        def row(status, name):
            return dict(steps=[dict(step=e.SUITES[name][0])], suite=name, status=status)
        data = dict(session=baseline, truncated=False, runs=[row("pass", "scene")])
        now = dict(session=self.sid, truncated=False, runs=[row("pass","scene"), row("blocked","scene"), row("pass","smoke")])
        self.assertEqual([s["change"] for s in e.compare(data, now)["suites"]], ["regression","unpaired"])

    def test_cleanup_requires_owner_and_does_not_retry(self):
        before = self.state
        before["diagnostics"]["props"] = dict(serial=2)
        report = dict(status="fail", steps=[dict(step="spawncrates", status="pass", evidence=dict(serial=1))],
                      remaining=["clearcrate"])
        with patch.object(e,"run",return_value={"status":"pass"}) as send:
            e.cleanup(report,before,lambda:before,None,b.idle,b.Unavailable)
            send.assert_not_called()
            before["diagnostics"]["props"]["serial"] = 1
            e.cleanup(report,before,lambda:before,None,b.idle,b.Unavailable)
            send.assert_called_once()
            report["steps"].append(dict(step="clearcrate",status="uncertain"))
            e.cleanup(report,before,lambda:before,None,b.idle,b.Unavailable)
            send.assert_called_once()

    def test_closed_grammar(self):
        for steps in [[], ["ping"] * 13, ["exec"], ["credit1", "credit25"],
                      ["addunit", "collectprop"], ["collectprop", "collectsite"],
                      ["collectprop", "removeunit", "collectprop"], ["collectprop", "removeunit", "removeunit"],
                      ["debit1", "debit1"], [{"op": "ping"}], "ping", [None]]:
            self.assertFalse(b.valid_args("experiment", dict(session=self.sid, steps=steps)))
        for arg in [{"steps": ["credit1"]}, {"suite": "invalid", "session": self.sid},
                    {"steps": ["ping"], "suite": "smoke", "session": self.sid}]:
            self.assertFalse(b.valid_args("experiment", arg))
        self.assertFalse(b.valid_args("capture", dict(count=True)))
        self.assertFalse(b.valid_args("capture", dict(interval_ms=99)))
        self.assertFalse(b.valid_args("session", dict(action="stop")))
        self.assertTrue(b.valid_args("experiment", dict(steps=["credit1", "debit1"], session=self.sid)))
        self.assertTrue(b.valid_args("experiment", dict(steps=["collectprop", "removeunit"], session=self.sid)))

    def test_capture_transport(self):
        class Stub:
            @staticmethod
            def capture(*args, **kwargs):
                return [b"frame"] * kwargs["count"]
        with patch.object(b, "sibling", return_value=Stub):
            server = b.Server(self.client)
            server.negotiated = server.ready = True
            msg = server.handle({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                                 "params": {"name": "playground_capture", "arguments": {"count": 2}}})
        self.assertEqual([part["type"] for part in msg["result"]["content"]], ["text", "image", "image"])
        self.assertEqual(msg["result"]["content"][1]["mimeType"], "image/png")

    def test_managed_and_monitor_separation(self):
        with patch.dict(os.environ, VICKIMOD_MONITOR_SESSION=self.sid):
            monitor = b.Bridge(self.root, manage=True)
        for client in [monitor, self.client]:
            with self.assertRaises(b.Unavailable):
                client.call("session", action="start")
        for action in ["credit5", "addunit", "placecase"]:
            with self.assertRaises(b.Unavailable):
                monitor.call(action, session=self.sid)
            with self.assertRaises(b.Unavailable):
                self.client.call(action, session="ab" * 16)
        (self.root / "runtime.json").unlink()
        for action in ["credit1", "approachsite", "addunit"]:
            with self.assertRaises(b.Unavailable):
                self.client.call(action, session=self.sid)
        self.assertFalse((self.root / "command.json").exists())

    def test_change_of_save_aborts_remaining_actions(self):
        def submit(name, state):
            self.state["seq"] += 1
            self.state["save"]["revision"] += 1
            self.write()
            return {"id": "a", "result": "Payment trial queued"}
        with patch.object(self.client, "send_step", side_effect=submit) as sent:
            report = self.client.call("experiment", session=self.sid, suite="payment_pair")
        self.assertEqual(sent.call_count, 1)
        self.assertEqual(report["status"], "uncertain")
        self.assertEqual(report["remaining"], ["debit1"])

    def test_refusal_is_not_a_pass(self):
        with patch.object(self.client, "send_step", return_value=dict(id="a", result="Wait for idle")):
            report = self.client.call("experiment", session=self.sid, suite="interaction")
        self.assertEqual(report["status"], "blocked")
        self.assertEqual(len(report["steps"]), 1)

    def test_transaction_proof(self):
        r = dict(token=4, actor=0, delta=5, submitted=True, report=42,
                 trial=dict(status=4, transaction=14, actor=0, delta=5, before=100, expected=105))
        new = self.state | dict(seq=3, balances=[0, 105, 99], payment=r)
        self.assertEqual(e.proof("credit5", self.state, new)[0], "pass")
        for change in [dict(actor=1), dict(report=0), dict(submitted=False), dict(delta=25)]:
            self.assertIsNone(e.proof("credit5", self.state, new | {"payment": r | change}))
        self.assertIsNone(e.proof("credit5", self.state | dict(payment=r), new))
        self.assertIsNone(e.proof("credit5", self.state, new | dict(balances=[0, 104, 99])))

    def test_identical_preview_rejection_is_a_result(self):
        self.state["diagnostics"]["visual"] = dict(active=False, status="No unique pickup match. Nothing spawned")
        after = self.state | dict(seq=3, ack={"id": "abc", "result": e.ACKS["billspreview"][0]})
        self.assertEqual(e.proof("billspreview", self.state, after)[0], "fail")

    def prop_state(self, stage, seq, bag=False, inspected=0, serial=12):
        item = e.FILLABLE_BAG if bag else 0xBEFB879F
        contents = {"vickimod.loot_befb879f": 3, "vickimod.loot_0e75d177": 2} if bag else {"vickimod.loot_befb879f": 1}
        physical = dict(enabled=True, stage=stage, kind="bag" if bag else "loose", item=item,
                        quantity=sum(contents.values()), contents=contents, inspections=inspected,
                        serial=serial, bound=False, description="Manifest", reason="",
                        persistent=False, site=None, handoff=0, handoff_enabled=False)
        visual = dict(active=stage == "present", resolution=dict(
            status=6 if stage == "present" else 8, item=item, serial=serial))
        pickup = dict(positions=[123, 456], receipts=[None, None], item_order=["Weed", "Marked Bills"],
                      equipment=dict(containers=[5, 6], counts=[[2, 0], [4, 1]], spent=0,
                                     trial=dict(actor=0, status=2)))
        return self.state | dict(seq=seq, pickup=pickup, world_loot=dict(collection_enabled=True),
                                 diagnostics=self.state["diagnostics"] | dict(physical=physical, visual=visual))

    def test_physical_must_be_available_and_enabled(self):
        self.assertNotIn("bag_inspect", self.client.call("capabilities")["suites"])
        with patch.object(self.client, "send_step") as send:
            self.assertEqual(self.client.call("spawnprop", session=self.sid)["status"], "blocked")
            send.assert_not_called()
        self.state = self.prop_state("idle", 3, serial=0)
        self.state["world_loot"]["collection_enabled"] = False
        self.write()
        caps = self.client.call("capabilities")
        self.assertIn("bag_inspect", caps["suites"])
        self.assertNotIn("prop_pair", caps["suites"])
        self.assertEqual(self.client.call("world")["physical"], self.state["diagnostics"]["physical"])
        self.assertFalse(b.valid_args("spawnprop", dict(session=self.sid, item=0xBEFB879F)))

    def test_bag_inspect_tracks_one_visible_pickup_and_removal(self):
        old = self.prop_state("idle", 2, serial=0)
        live = self.prop_state("present", 3, bag=True)
        inspected = self.prop_state("present", 4, bag=True, inspected=1)
        removed = self.prop_state("cleared", 5, bag=True, inspected=1)
        states = iter([old, live, live, inspected, inspected, removed])
        sent = []
        def submit(action, state):
            sent.append(action)
            return {"id": str(state["seq"]), "result": e.ACKS[action][0]}
        report = e.run(e.SUITES["bag_inspect"], old, lambda: next(states), submit, b.idle, b.Unavailable)
        self.assertEqual(report["status"], "pass")
        self.assertEqual(sent, ["spawnbag", "inspectprop", "clearprop"])
        self.assertFalse(report["steps"][1]["evidence"]["physical"]["bound"])
        self.assertIsNone(e.proof("inspectprop", live, live | dict(seq=4)))
        self.assertIsNone(e.proof("spawnbag", old | dict(seq=1), old))
        removed["diagnostics"]["visual"]["resolution"]["status"] = 12
        self.assertIsNone(e.proof("clearprop", inspected, removed))
        live["diagnostics"]["physical"]["contents"]["vickimod.loot_befb879f"] = 4
        self.assertIsNone(e.proof("spawnbag", old, live))

    def test_crate_open_requires_a_new_bound_bag_and_the_same_crate(self):
        before = self.prop_state("idle", 2, serial=0)
        after = self.prop_state("present", 3, bag=True)
        parent = dict(stage="present", verified=True, samples=4, serial=7, model="stock", opened=False)
        before["diagnostics"]["object"] = parent
        after["diagnostics"]["object"] = parent | dict(opened=True)
        self.assertIsNone(e.proof("openobject", before, after))
        after["diagnostics"]["physical"].update(bound=True, inventory_probe=8, source="native_inventory")
        self.assertEqual(e.proof("openobject", before, after)[0], "pass")
        after["diagnostics"]["object"]["serial"] = 8
        self.assertEqual(e.proof("openobject", before, after)[0], "uncertain")

    def test_native_fill_needs_bound_inventory_and_matching_source(self):
        old = self.prop_state("idle", 2, serial=0)
        live = self.prop_state("present", 3, bag=True)
        obj = live["diagnostics"]["physical"]
        obj.update(settling=True)
        self.assertIsNone(e.proof("spawnbag", old, live))
        obj.update(settling=False, bound=True, inventory_probe=8)
        self.assertIsNone(e.proof("spawnbag", old, live))
        obj.update(source="native_inventory")
        self.assertEqual(e.proof("spawnbag", old, live)[0], "pass")
        obj.update(inventory_probe=4)
        self.assertIsNone(e.proof("spawnbag", old, live))

    def site_state(self, stage, seq, bag=True, serial=12, state="available"):
        snapshot = self.prop_state(stage, seq, bag=bag, serial=serial)
        obj = snapshot["diagnostics"]["physical"]
        position = dict(x=0, y=2.25, z=1)
        obj.update(persistent=True, position=position,
                   site=dict(position=position, state=state, kind=obj["kind"],
                             contents=obj["contents"], remaining=60 if state == "cooldown" else None))
        return snapshot

    def test_explicit_slots_require_idle_and_do_not_overwrite_a_peer(self):
        old = self.site_state("cleared", 2)
        data = old["diagnostics"]["physical"]
        with self.assertRaises(b.Unavailable):
            e.guard_prop("site2", old, b.Unavailable)
        data.update(selected=1, sites=[data["site"], None, None, None])
        selected = self.prop_state("idle", 3, serial=0)
        other = selected["diagnostics"]["physical"]
        other.update(selected=2, sites=data["sites"].copy())
        e.guard_prop("site2", old, b.Unavailable)
        self.assertEqual(e.proof("site2", old, selected)[0], "pass")
        self.assertIsNone(e.proof("site3", old, selected))
        other.update(stage="present")
        with self.assertRaises(b.Unavailable):
            e.guard_prop("site1", selected, b.Unavailable)
        other.update(stage="idle")
        e.guard_prop("keepjewels", selected, b.Unavailable)
        now = self.site_state("present", 4)
        prop = now["diagnostics"]["physical"]
        prop.update(contents=e.JEWEL_CONTENTS.copy(), quantity=3, selected=2)
        prop["site"].update(contents=prop["contents"])
        prop["position"]["x"] = 50
        prop["sites"] = [data["site"], prop["site"], None, None]
        self.assertEqual(e.proof("keepjewels", selected, now)[0], "pass")
        self.assertEqual(e.proof("keepbag", selected, now)[0], "fail")
        prop["sites"][0] = None
        self.assertEqual(e.proof("keepjewels", selected, now)[0], "uncertain")
        prop["selected"] = 5
        with self.assertRaises(b.Unavailable):
            e.guard_prop("inspectprop", now, b.Unavailable)

    def test_jewelry_handoff_requires_all_three_item_identities_and_exact_counts(self):
        old, new = self.handoff(), self.handoff(3, 4)
        for state in (old, new):
            p = state["diagnostics"]["physical"]
            p.update(contents=e.JEWEL_CONTENTS.copy(), quantity=3)
            p["site"].update(contents=p["contents"])
            pickup = state["pickup"]
            pickup["item_order"] = ["Weed", "Marked Bills", "Jewelry 961E", "Jewelry C7E5", "Precious Jewelry", "Pills"]
            pickup["equipment"]["counts"] = [[0] * 6, [0] * 6]
        new["pickup"]["equipment"]["counts"][1] = [0, 0, 1, 1, 1, 0]
        self.assertEqual(e.proof("takebag", old, new)[0], "pass")
        new["pickup"]["equipment"]["counts"][1] = [0, 0, 2, 1, 0, 0]
        self.assertIsNone(e.proof("takebag", old, new))
        old["diagnostics"]["physical"]["contents"]["vickimod.loot_961ede90"] = True
        self.assertFalse(e.handoff_ready(old))

    def test_keep_withdraw_show_forget(self):
        for bag, keep in [(True, "keepbag"), (False, "keepprop")]:
            empty = self.prop_state("idle", 2, serial=0)
            placed = self.site_state("present", 3, bag)
            cleared = self.site_state("cleared", 4, bag)
            shown = self.site_state("present", 5, bag, serial=13)
            withdrawn = self.site_state("cleared", 6, bag, serial=13)
            forgotten = self.prop_state("idle", 7, serial=0)
            snapshots = iter([empty, placed, placed, cleared, cleared, shown, shown, withdrawn, withdrawn, forgotten])
            steps = [keep, "clearprop", "showprop", "clearprop", "forgetprop"]
            def submit(action, state):
                return dict(id=str(state["seq"]), result=e.ACKS[action][0])
            report = e.run(steps, empty, lambda: next(snapshots), submit, b.idle, b.Unavailable)
            self.assertEqual(report["status"], "pass", report)
            self.assertEqual(report["steps"][0]["result"], "Persistent spawn queued")
            self.assertEqual(report["steps"][-1]["result"], "Persistent site cleared")
            shown["diagnostics"]["physical"]["position"]["x"] += 1
            self.assertEqual(e.proof("showprop", cleared, shown)[0], "uncertain")
            cleared["diagnostics"]["physical"]["site"] = None
            self.assertEqual(e.proof("clearprop", placed, cleared)[0], "uncertain")

    def test_saved_placement_guards(self):
        for state, names in [
            (self.site_state("present", 3), ("forgetprop", "showprop")),
            (self.site_state("cleared", 3), ("keepbag", "keepprop")),
            (self.site_state("cleared", 3, state="cooldown"), ("showprop",)),
            (self.site_state("cleared", 3, state="locked"), ("showprop", "forgetprop", "spawnbag")),
            (self.prop_state("idle", 3), ("forgetprop", "showprop")),
        ]:
            self.state = state
            self.write()
            for name in names:
                with patch.object(self.client, "send_step") as send:
                    self.assertEqual(self.client.call(name, session=self.sid)["status"], "blocked")
                    send.assert_not_called()
        self.state = self.site_state("cleared", 4, serial=13)
        self.write()
        with self.assertRaises(b.Unavailable):
            self.client.send_step("forgetprop", self.site_state("cleared", 3))
        self.assertFalse((self.root / "command.json").exists())

    def handoff(self, progress=0, seq=3):
        taken = progress == 3
        stage = "equipped" if taken else "present"
        state = self.site_state(stage, seq, state="cooldown" if taken else "available")
        obj = state["diagnostics"]["physical"]
        obj.update(bound=True, source="native_inventory", inventory_probe=8,
                   handoff_enabled=True, handoff=progress)
        state["pickup"]["item_order"].append("Pills")
        if not taken:
            state["pickup"]["equipment"]["trial"]["status"] = 1
            state["pickup"]["equipment"]["reason"] = 1
        state["pickup"]["equipment"].update(containers=[0, 6 if taken else 0],
                                           counts=[[0, 0, 0], [3, 2, 0] if taken else [0, 0, 0]])
        return state

    def test_takebag_requires_standalone_managed_command_and_slot(self):
        self.assertNotIn("takebag", self.client.call("capabilities")["actions"])
        self.assertFalse(b.valid_args("experiment", dict(session=self.sid, steps=["takebag"])))
        self.assertTrue(all("takebag" not in steps for steps in e.SUITES.values()))
        self.assertFalse(b.valid_args("takebag", {}))
        for changes in [dict(handoff_enabled=False), dict(bound=False), dict(handoff=2),
                        dict(source="vickimod_manifest"), dict(handoff=6), dict(settling=True)]:
            state = self.handoff()
            state["diagnostics"]["physical"].update(changes)
            with self.assertRaises(b.Unavailable):
                e.guard_prop("takebag", state, b.Unavailable)
        for reason in (None, 0, 2, 3):
            state = self.handoff()
            state["pickup"]["equipment"]["reason"] = reason
            with self.assertRaises(b.Unavailable):
                e.guard_prop("takebag", state, b.Unavailable)
        for ids in ([0, 7], [7, 0], [7, 8]):
            state = self.handoff()
            state["pickup"]["equipment"]["containers"] = ids
            with self.assertRaises(b.Unavailable):
                e.guard_prop("takebag", state, b.Unavailable)
        self.state = self.handoff()
        self.write()
        self.assertIn("takebag", self.client.call("capabilities")["actions"])
        (self.root / "runtime.json").unlink()
        with self.assertRaises(b.Unavailable):
            self.client.call("takebag", session=self.sid)

    def test_takebag_exact_slot_and_contents(self):
        old = self.handoff()
        live = self.handoff(3, 5)
        self.assertEqual(e.proof("takebag", old, live)[1]["equipped_slot"], 456)
        for change in [dict(serial=91), dict(bound=False), dict(handoff=0),
                       dict(source="vickimod_manifest"), dict(stage="present"), dict(quantity=3)]:
            bad = self.handoff(3, 5)
            bad["diagnostics"]["physical"].update(change)
            self.assertNotEqual((e.proof("takebag", old, bad) or (None,))[0], "pass")
        for change in [dict(containers=[1, 6]), dict(counts=[[0,0,0], [3,2,1]]),
                       dict(counts=[[0,0,0], [3,1,0]]), dict(counts=[[0,0,5], [3,2,0]]),
                       dict(trial=dict(status=2, actor=1))]:
            bad = self.handoff(3, 5)
            bad["pickup"]["equipment"].update(change)
            self.assertIsNone(e.proof("takebag", old, bad))
        old["pickup"]["equipment"]["trial"]["status"] = 1
        self.assertEqual(e.proof("takebag", old, live)[0], "pass")

    def test_pending_never_retries_or_clears(self):
        old = self.handoff()
        for progress in (2, 6):
            pending = self.handoff(progress, 4)
            for action in ("takebag", "clearprop", "previewclear", "forgetprop"):
                with self.assertRaises(b.Unavailable):
                    e.guard_prop(action, pending, b.Unavailable)
            snapshots = iter([old, pending])
            ack = dict(id="a", result="Whole bag pickup queued")
            with (patch.object(time, "monotonic", side_effect=[0, 0, 0, 1, 11]),
                  patch.object(time, "sleep"),
                  patch.object(self.client, "send_step", return_value=ack) as sent):
                report = e.run(["takebag"], old, lambda: next(snapshots),
                               self.client.send_step, b.idle, b.Unavailable)
            self.assertEqual(report["status"], "pending")
            sent.assert_called_once_with("takebag", old)
        snapshots = iter([old, self.handoff(2, 4), self.handoff(6, 5), self.handoff(3, 6)])
        with patch.object(time, "sleep"):
            report = e.run(["takebag"], old, lambda: next(snapshots), lambda *_: ack, b.idle, b.Unavailable)
        self.assertEqual(report["status"], "pass")

    def test_prop_pair_requires_removed_pickup_and_verified_receipt(self):
        old = self.prop_state("idle", 2, serial=0)
        live = self.prop_state("present", 3)
        plus = self.prop_state("confirmed", 4)
        minus = self.prop_state("confirmed", 5)
        trial = dict(transaction=1, report=2, actor=0, before=2, after=3, item=0xBEFB879F, status=5)
        add = dict(routed=123, delta=1, trial=trial, before=[2, 4], observed=[3, 4], containers=[5, 6])
        remove = add | dict(delta=-1, trial=trial | dict(transaction=3, before=3, after=2),
                            before=[3, 4], observed=[2, 4])
        self.assertIsNone(e.proof("collectprop", live, plus))
        plus["pickup"]["receipts"] = [add, None]
        minus["pickup"]["receipts"] = [add, remove]
        states = iter([old, live, live, plus, plus, minus])
        sent = []
        def submit(action, state):
            sent.append(action)
            return {"id": str(state["seq"]), "result": e.ACKS[action][0]}
        report = e.run(e.SUITES["prop_pair"], old, lambda: next(states), submit, b.idle, b.Unavailable)
        self.assertEqual(report["status"], "pass")
        self.assertEqual(sent, ["spawnprop", "collectprop", "removeunit"])
        trial["item"] = 0x0E75D177
        self.assertEqual(e.proof("collectprop", live, plus)[0], "fail")
        plus["diagnostics"]["visual"]["active"] = True
        self.assertIsNone(e.proof("collectprop", live, plus))
        self.assertEqual(e.proof("collectprop", live, self.prop_state("locked", 4))[0], "uncertain")

    def test_prop_inspector_timeout_never_retries_or_clears(self):
        live = self.prop_state("present", 4, bag=True)
        # The pickup is still visible after the ACK, but the inspection counter never advanced.
        snapshots = iter([live, live | dict(seq=5)])
        ack = dict(id="a", result="Physical contents inspected")
        with (patch.object(time, "monotonic", side_effect=[0, 0, 0, 1, 11]),
              patch.object(time, "sleep"),
              patch.object(self.client, "send_step", return_value=ack) as sent):
            report = e.run(["inspectprop", "clearprop"], live, lambda: next(snapshots),
                           self.client.send_step, b.idle, b.Unavailable)
        sent.assert_called_once_with("inspectprop", live)
        self.assertEqual(report["status"], "uncertain")
        self.assertEqual(report["remaining"], ["clearprop"])

    def test_no_collection_on_missing_stack_bag_or_changed_pickup(self):
        old = self.prop_state("idle", 2, serial=0)
        live = self.prop_state("present", 3)
        for state in (self.prop_state("present", 3, bag=True), self.prop_state("present", 3)):
            state["pickup"]["equipment"]["counts"] = [[0, 0], [0, 0]]
            report = e.run(["collectprop"], state, lambda: state, lambda *_: self.fail("Unsafe collection"),
                           b.idle, b.Unavailable)
            self.assertEqual(report["status"], "blocked")
        states = iter([old, live, self.prop_state("present", 4, serial=13)])
        with patch.object(self.client, "send_step", return_value=dict(id="a", result="Physical spawn queued")) as sent:
            report = e.run(e.SUITES["prop_pair"], old, lambda: next(states), self.client.send_step, b.idle, b.Unavailable)
        self.assertEqual(sent.call_count, 1)
        self.assertEqual(report["status"], "blocked")
        self.assertEqual(report["remaining"], ["removeunit"])

    def test_payment_pair_waits_for_a_single_proven_commit(self):
        load = {"generation": 3, "sequence": 11, "slot": "SARC0015"}
        old = self.state | {"save": dict(revision=3, load=load)}
        receipt = dict(token=1, submitted=True, report=3, actor=0, delta=1,
                       trial=dict(status=4, transaction=2, actor=0, delta=1, before=100, expected=101))
        credit = old | dict(seq=3, balances=[0,101,99], payment=receipt)
        commit = load | {"sequence": 12}
        saved = credit | dict(seq=5, save=dict(revision=4, load=load, commit=commit))
        debit = saved | dict(seq=6, balances=[0,100,99], payment=receipt | dict(
            token=2, report=4, delta=-1, trial=receipt["trial"] | dict(
                delta=-1, transaction=5, before=101, expected=100)))
        for changed in (saved | dict(balances=[0,103,99]),
                        saved | dict(save=saved["save"] | dict(revision=5)),
                        saved | dict(save=saved["save"] | dict(commit=commit | dict(slot="SARC0003"))),
                        saved | dict(frame=self.state["frame"] | dict(actor=1)),
                        saved | dict(payment=None)):
            self.assertFalse(e.same_payment_save(old, changed, receipt))
        states = iter([old, credit, credit, saved | dict(balances=None), saved, saved, debit])
        sent = []
        def submit(action, state):
            sent.append((action, state["seq"]))
            return {"id":"ab", "result":"Payment trial queued"}
        report = e.run(["credit1","debit1"], old, lambda:next(states), submit, b.idle, b.Unavailable)
        self.assertEqual(report["status"], "pass")
        self.assertEqual(sent, [("credit1", 2), ("debit1", 5)])
        self.assertEqual(report["steps"][1]["after_commit"], commit)

    def test_replacing_snapshot_retries_read_only(self):
        reads = iter([self.state, PermissionError(), self.state | dict(seq=9)])
        def observe():
            state = next(reads)
            if isinstance(state, Exception):
                raise state
            return state
        calls = []
        def send(action, state):
            calls.append(action)
            return {"id":"01","result":"pong"}
        report = e.run(["ping"], self.state, observe, send, b.idle, b.Unavailable)
        self.assertEqual(report["status"], "pass")
        self.assertEqual(calls, ["ping"])

    def test_inventory_proof(self):
        r = dict(routed=123, delta=1, trial=dict(transaction=1, report=2, actor=0, before=2, after=3,
                                                status=5), before=[2, 6], observed=[3, 6])
        new = self.state | dict(seq=3, pickup=dict(positions=[123, 456], receipts=[r, None]))
        self.assertEqual(e.proof("addunit", self.state, new)[0], "pass")
        r["observed"] = [3, 4]
        self.assertEqual(e.proof("addunit", self.state, new)[0], "fail")

    def test_camera_and_nearby_evidence(self):
        before = self.state
        before["diagnostics"].update(camera={"ticket": 2, "position": dict(x=1, y=2, z=3)},
                                    nearby=[{"source": "pickup_request", "present": None}])
        self.write()
        self.assertIsNone(self.client.call("nearby")["objects"][0]["present"])
        self.assertIn("lookleft", self.client.call("capabilities")["actions"])
        same = before | dict(seq=3)
        self.assertIsNone(e.proof("lookleft", before, same))
        newer = same | dict(diagnostics=dict(camera=dict(ticket=3, position=dict(x=1, y=2, z=3))))
        self.assertEqual(e.proof("lookleft", before, newer)[1]["movement_m"], 0)
        newer["diagnostics"]["camera"]["position"]["x"] = 3
        self.assertEqual(e.proof("lookleft", before, newer)[1]["movement_m"], 2)
        self.assertFalse(b.valid_args("lookleft", {"session": self.sid, "angle": 10}))

    def test_collectsite_requires_confirmation_and_matching_unit(self):
        self.assertFalse(b.valid_args("experiment", dict(session=self.sid, steps=["collectsite", "addunit"])))
        self.assertNotIn("collection_pair", self.client.call("capabilities")["suites"])
        loc = dict(x=1, y=2, z=3)
        site = dict(temporary=True, collection_enabled=True, site=dict(position=loc))
        old = self.state | dict(world_loot=site)
        new = old | dict(seq=3, world_loot=site | dict(collection_result="confirmed",
                                                       site=dict(position=loc, collected_at=0)))
        self.assertIsNone(e.proof("collectsite", old, new))
        r = dict(routed=123, delta=1, trial=dict(transaction=1, report=2, actor=0, before=2, after=3,
                                                status=5), before=[2, 6], observed=[3, 6])
        new["pickup"] = dict(positions=[123, 456], receipts=[r, None])
        self.assertEqual(e.proof("collectsite", old, new)[0], "pass")
        r["observed"][1] = 4
        self.assertEqual(e.proof("collectsite", old, new)[0], "fail")
        new["world_loot"]["collection_result"] = "locked"
        self.assertEqual(e.proof("collectsite", old, new)[0], "uncertain")

    def test_fixture_replays_only_archived_observations(self):
        logs = self.root.parent / "logs"
        logs.mkdir()
        old = self.state | dict(bag=[[42, 2]], pickup=dict(positions=[1, 2], equipment=dict(containers=[5, 7])))
        new = old | dict(seq=10, bag=[[42, 3]], ack=dict(result="command"))
        (logs / "20261223-123456-123456-history.jsonl").write_bytes(
            b.encode(old) + b"\n" + b.encode(new) + b"\nmalformed")
        (logs / "20261223-123457-123456-previous-history.jsonl").write_bytes(b.encode(old))
        view = self.client.call("fixtures", session=self.sid)
        self.assertTrue(view["truncated"])
        self.assertEqual({r["kind"] for r in view["fixtures"]}, {"two_bags", "bag_contents"})
        self.assertTrue(all(r["seq"] == 10 and "ack" not in r for r in view["fixtures"]))
        self.assertFalse(self.client.call("fixtures", actor=1)["fixtures"])
        self.assertFalse((self.root / "command.json").exists())

    def test_approach_needs_same_marker_and_player_movement(self):
        target = dict(x=0, y=3.5, z=1)
        plan = dict(marker=True, temporary=True, site=dict(position=target), in_range=False, distance_m=3.5)
        old = self.state | dict(seq=3, world_loot=plan)
        self.assertEqual(e.proof("placeapproach", self.state, old)[0], "pass")
        near = old | dict(seq=4, world_loot=plan | dict(in_range=True, approach_used=True, distance_m=1.8))
        self.assertIsNone(e.proof("approachsite", old, near))
        near["frame"] = old["frame"] | dict(position=dict(x=0, y=1.7, z=1))
        self.assertEqual(e.proof("approachsite", old, near)[0], "pass")
        near["world_loot"]["site"] = dict(position=dict(x=0, y=4, z=1))
        self.assertIsNone(e.proof("approachsite", old, near))

    def test_removal_must_reverse_same_item(self):
        trial = dict(status=5, actor=0, transaction=32, report=1, item=71)
        add = dict(routed=123, delta=1, trial=trial | dict(before=2, after=3),
                   containers=[5, 6], before=[2, 4], observed=[3, 4])
        remove = dict(routed=123, delta=-1, trial=trial | dict(transaction=33, before=3, after=2),
                      containers=[5, 6], before=[3, 4], observed=[2, 4])
        before = self.state | dict(pickup=dict(positions=[123, 456], receipts=[add, None]))
        after = before | dict(seq=3, pickup=dict(positions=[123, 456], receipts=[add, remove]))
        self.assertEqual(e.proof("removeunit", before, after)[0], "pass")
        remove["trial"]["item"] = 72
        self.assertEqual(e.proof("removeunit", before, after)[0], "fail")

    def test_views(self):
        self.state.update(station=dict(x=3, y=4, z=1), pickup=dict(positions=[1, 2],
                          item_order=["Weed"], equipment=dict(containers=[5, 0], counts=[[0], [0]])))
        self.write()
        slots = self.client.call("containers")["slots"]
        self.assertEqual(slots[0]["items"], {"Weed": 0})
        self.assertIsNone(slots[1]["items"])
        self.assertEqual(self.client.call("world")["tracked"][0]["distance_m"], 5)
        self.assertEqual(set(self.client.call("checks")["checks"].values()), {"pass"})
        self.assertTrue(self.client.call("capabilities")["automation"])
        for name in e.VIEWS:
            self.assertEqual(self.client.call(name)["session"], self.sid)

    def test_report_identity(self):
        path = self.root / "report.json"
        path.write_text(json.dumps({"session": "ab" * 16}))
        with self.assertRaises(b.Unavailable):
            self.client.call("report")
        path.write_text(json.dumps({"session": self.sid}))
        self.assertEqual(self.client.call("report")["session"], self.sid)

    def test_plan_against_real_submission_path(self):
        logs = self.root.parent / "logs"
        logs.mkdir()
        sequence = []
        def plugin(t):
            cmd = self.root / "command.json"
            if not cmd.exists():
                self.fail("Unexpected poll after unverified change")
            command = json.loads(cmd.read_text())
            cmd.unlink()
            action = command["action"]
            sequence.append(action)
            self.state["seq"] += 1
            self.state["ack"] = dict(id=command["id"], result=e.ACKS[action][0])
            self.state["world_loot"] = dict(site={"position": [1, 2, 3]}, in_range=True, temporary=action != "clearsite",
                                            inspections=int(action == "inspectsite"))
            self.write()
        with patch.object(time, "sleep", side_effect=plugin):
            report = self.client.call("experiment", session=self.sid, suite="interaction")
        self.assertEqual(report["status"], "pass")
        self.assertEqual(sequence, ["placecase", "inspectsite", "clearsite"])
        archive, = logs.glob("experiment-*.json")
        self.assertEqual(json.loads(archive.read_text()), report)
        self.assertEqual(self.client.call("results")["runs"][0]["status"], "pass")
        self.assertEqual(self.client.call("results", session="dd"*16)["runs"], [])
        with self.assertRaises(b.Unavailable):
            self.client.call("results", session="../logs")
        archive.write_text(json.dumps(report | {"from": 99}))
        with self.assertRaises(b.Unavailable):
            self.client.call("results")


if __name__ == "__main__":
    unittest.main()
