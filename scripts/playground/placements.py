"""Fixed, managed validation scenarios for the named prop fixture."""
import math
import struct
import time


NAMES = ("playground.supply", "playground.locked", "playground.pass")
# Rust's JSON diagnostics widen a native f32 to a double before encoding.
MAX_RADIUS = struct.unpack("f", struct.pack("f", 5.3))[0]
NAMED = ("inspectplacement", "openplacement", "approachplacement", "placement_lifecycle")
ACTIONS = {
    "loadplacements": "Enable the trusted three-placement configuration near the player.",
    "clearplacements": "Remove the managed placements and forget their plans in memory.",
    "inspectplacement": "Inspect one nearby verified placement by name. Does not redeem anything.",
    "openplacement": "Open only the inspected free supply and verify the physical bag. No pickup.",
    "approachplacement": "Move to the original clear approach point for one named placement.",
    "placement_lifecycle": "Move to a known safe away point, confirm release and return to verify a fresh placement.",
}
ACKS = {"loadplacements": "Placements enabled", "clearplacements": "Placements clearing",
        "inspectplacement": "Placement inspected", "openplacement": "Physical spawn queued"}


def capabilities(state):
    data = state.get("diagnostics", {}).get("placements") or {}
    if (data.get("clearing") is not False or state["diagnostics"].get("busy") is not False
            or (data.get("checkout") or {}).get("stage") in ("pending", "confirm", "cancelling", "locked")):
        return []
    if data.get("active") is False:
        return ["loadplacements"] if data.get("available") is True else []
    if data.get("active") is not True:
        return []
    actions = ["clearplacements"]
    if data.get("available") is True:
        actions.append("inspectplacement")
        if "travel" in state["diagnostics"]:
            actions.extend(("approachplacement", "placement_lifecycle"))
        if (state["diagnostics"].get("physical") or {}).get("enabled") is True:
            actions.append("openplacement")
    return actions


def point(p):
    return (isinstance(p, dict) and all(type(p.get(k)) in (int, float)
            and -15000 <= p[k] <= 15000 for k in "xyz")
            and -200 <= p["z"] <= 2000 and any(p[k] != 0 for k in "xyz"))


def distance(a, b):
    return math.hypot(*(a[k] - b[k] for k in "xy"))


def near(a, b, radius=.8, height=1.75):
    return point(a) and point(b) and distance(a, b) <= radius and abs(a["z"] - b["z"]) <= height


def live(row):
    return row.get("stage") == "present" and row.get("verified") is True and row["serial"] > 0


def released(row):
    return row.get("stage") == "removed" and row.get("verified") is False and not row.get("reason")


def same_point(old, current):
    # A restored plan starts at anchor height. The first verified native
    # pose uses the ground probe (up to 1.5 m plus a 0.025 m offset).
    # Keep the tighter check for every previously observed placement.
    if old["stage"] == "ready" and old["serial"] == 0 and not old["verified"]:
        return near(current["point"], old["point"], .2, 1.526)
    return near(current["point"], old["point"], .2, .7)


class Runner:
    """One operation in one actor/save context. Only reads may repeat."""

    def __init__(self, client, experiments, idle, unavailable):
        self.client = client
        self.e = experiments
        self.idle = idle
        self.error = unavailable

    def require(self, ok, reason):
        if not ok:
            raise self.error(reason)

    def read(self):
        state = self.client.snapshot()
        self.require(self.client.automated(state) and self.e.context(state) == self.context
                     and state["ready"] and state["seq"] >= self.seq,
                     "Placement session, save or actor changed. Check state before any further action")
        self.seq = state["seq"]
        return state

    def rows(self, data):
        rows = data.get("rows")
        self.require(isinstance(rows, list) and len(rows) == len(NAMES)
                     and point(data.get("anchor")), "Need the complete anchored placement set")
        result = {}
        for r in rows:
            model = "spawnsupply" if r["name"] == "playground.supply" else "spawncase"
            self.require(r["name"] in NAMES and r["name"] not in result
                         and point(r["point"]) and r["model_key"] == self.e.REGISTERED[model][1]
                         and type(r["serial"]) is int and r["serial"] >= 0
                         and type(r["inspections"]) is int and r["inspections"] >= 0
                         and r["access"] in ("allowed", "denied", "payment", "unavailable")
                         and type(r["verified"]) is bool and type(r["consumed"]) is bool
                         and isinstance(r["loot"], list), "Invalid named placement")
            result[r["name"]] = r
        ids = [r["serial"] for r in rows if r["serial"]]
        self.require(len(set(ids)) == len(ids), "Placement receipts overlap")
        return result

    def guard(self, state):
        self.require(self.idle(state) and point(state["frame"].get("position")),
                     "Wait for idle outdoor free roam on foot with menus and checkouts closed")
        data = state["diagnostics"].get("placements") or {}
        self.require(self.action in capabilities(state) and data.get("config") == "world.json",
                     "Placement configuration unavailable or pending cleanup")
        if self.action == "loadplacements":
            self.require(not data.get("rows") and data.get("anchor") is None, "Existing plan detected")
            return {}
        rows = self.rows(data)
        if self.action == "clearplacements":
            self.require(all(r["stage"] != "uncertain" and not r.get("locked") for r in rows.values()),
                         "Uncertain or locked placement")
            return rows
        row = rows[self.name]
        pos = state["frame"]["position"]
        if self.action == "approachplacement":
            self.require(near(data["anchor"], row["point"], 5.3, 2)
                         and all(distance(data["anchor"], r["point"]) >= 2 for r in rows.values())
                         and distance(pos, data["anchor"]) > 1, "No clear recorded approach")
            return rows
        self.require(live(row) and near(row["position"], row["point"], .2, .7)
                     and 0 < row["radius"] <= MAX_RADIUS and math.dist(
                         [pos[k] for k in "xyz"], [row["position"][k] for k in "xyz"]) <= row["radius"],
                     "Need a live placement within reach")
        if self.action == "openplacement":
            self.require(self.name == "playground.supply" and row["access"] == "allowed" and not row["consumed"]
                         and not row.get("locked")
                         and row["inspections"] > 0 and distance(pos, row["point"]) >= 3.4,
                         "Only the inspected, unconsumed free supply can open from 3.4 to 5.3 m")
            self.require(len(row["loot"]) == 2 and all(
                type(part.get("item")) is int and type(part.get("count")) is int for part in row["loot"])
                and {f"vickimod.loot_{p['item']:08x}": p["count"] for p in row["loot"]} == self.e.BAG_CONTENTS,
                "Expected the fixed supply bag manifest")
            self.e.guard_prop("spawnbag", state, self.error)
            self.require(self.e.equipment(state) is not None, "Need both inventory observations")
        return rows

    def run(self, action, first, args):
        self.action = action
        self.name = args.get("name")
        self.context = self.e.context(first)
        self.seq = first["seq"]
        self.require(self.client.automated(first) and args["session"] == first["session"],
                     "Need the current managed session")
        self.guard(first)
        before = self.read()
        rows = self.guard(before)
        self.plan = before["diagnostics"]["placements"]
        self.origin = before["frame"]["position"]
        self.require(self.plan == first["diagnostics"]["placements"]
                     and near(self.origin, first["frame"]["position"], .25, .35),
                     "Player or placements changed before submission")
        self.config = self.plan["config"]
        if action in ("placement_lifecycle", "approachplacement"):
            return self.travel(before, rows, args)
        if action == "openplacement":
            self.require(self.e.dig(first, "diagnostics", "physical", "serial")
                         == self.e.dig(before, "diagnostics", "physical", "serial"),
                         "Physical pickup changed before submission")
        ack = self.client.exchange(action, before, args)
        self.require(ack["result"] == ACKS[action], "Placement command declined: " + ack["result"])
        deadline = time.monotonic() + 16
        while time.monotonic() < deadline:
            time.sleep(.12)
            state = self.read()
            if state["seq"] <= before["seq"]:
                continue
            data = state["diagnostics"]["placements"]
            self.require(data.get("config") == self.config, "Placement configuration changed")
            evidence = self.confirm(before, rows, state, data)
            if evidence is not None:
                return dict(session=state["session"], seq=state["seq"], status="pass", **ack, **evidence)
        raise self.error(f"Unconfirmed placement request {ack['id']}. Check state before any further action")

    def confirm(self, before, rows, state, data):
        if self.action == "clearplacements":
            if (data.get("active") is False and data.get("clearing") is False
                    and data.get("anchor") is None and data.get("rows") == []):
                return {"released": {name: r["serial"] for name, r in rows.items()}}
            return None
        if data.get("active") is not True or data.get("clearing") is not False:
            return None
        current = self.rows(data)
        if self.action == "loadplacements":
            self.require(near(self.origin, data["anchor"], .5, .5), "Unexpected placement origin")
            if all(live(r) and not r["consumed"] and near(r["position"], r["point"], .2, .7)
                   and near(self.origin, r["point"], 8, 2) for r in current.values()):
                return {"placements": data}
            return None
        self.require(data["anchor"] == self.plan["anchor"], "Placement origin changed")
        for key, old in rows.items():
            self.require(all(current[key][k] == old[k] for k in ("serial", "model_key", "loot", "point"))
                         and (key == self.name or all(current[key][k] == old[k] for k in ("inspections", "consumed"))),
                         "Unexpected placement change")
        row, previous = current[self.name], rows[self.name]
        if self.action == "inspectplacement":
            if (live(row) and row["consumed"] == previous["consumed"]
                    and row["inspections"] == previous["inspections"] + 1
                    and row["access"] == previous["access"]):
                return {"placement": row}
            return None
        proof = self.e.prop_proof("spawnbag", before, state)
        if proof:
            status, evidence = proof
            self.require(status == "pass", "Physical bag outcome uncertain. Do not open again")
            bag = evidence["physical"]
            if (row["consumed"] and live(row) and bag.get("bound") is True and bag.get("handoff") == 0
                    and self.e.equipment(before) == self.e.equipment(state)):
                return {"placement": row, "physical": bag}
        return None

    def travel(self, before, rows, args):
        receipt = before["diagnostics"].get("travel") or {}
        self.require(receipt.get("status") in ("idle", "confirmed") and receipt.get("previous") is None,
                     "Resolve previous travel or return to the previous position first")
        self.require(self.e.dig(before, "diagnostics", "physical", "stage") in self.e.INACTIVE
                     and self.e.dig(before, "diagnostics", "visual", "active") is False,
                     "Clear the active pickup before travel")
        self.inventory = self.e.equipment(before)
        self.require(self.inventory is not None, "Need both inventory observations")
        self.balances = before.get("balances")
        self.initial = rows
        approach = self.action == "approachplacement"
        if approach:
            destination = self.plan["anchor"]
        else:
            destination = {k: args[k] for k in "xyz"}
            self.require(point(destination) and all(distance(destination, r["point"]) >= 13 for r in rows.values())
                         and all(distance(self.origin, r["point"]) >= 2 for r in rows.values()),
                         "Need a clear origin and an away point at least 13 m from every prop")
        outward = self.move(before, destination, returning=False)
        if approach:
            final, row = self.wait_for(outward, destination, "approach")
            return dict(session=final["session"], status="pass", seq=self.seq, placement=row,
                        travel=outward["travel"])
        away, released_row = self.wait_for(outward, destination, "away")
        back = self.move(away, self.origin, returning=True)
        final, row = self.wait_for(back, self.origin, "home")
        return dict(session=final["session"], seq=self.seq, status="pass", placement=row,
                    prior_serial=rows[self.name]["serial"], released=released_row,
                    departure=outward["travel"], arrival=back["travel"],
                    inventory_unchanged=True)

    def move(self, state, target, returning):
        op = "return_to_previous_position" if returning else "teleport_to_coordinates"
        args = {"session": state["session"]}
        if not returning:
            args.update({k: target[k] for k in "xyz"})
        # Both legs use the standard session-scoped travel protocol, including
        # its acknowledgement, native receipt and settle checks. Never retry.
        result = self.client.exchange(op, state, args)
        receipt = result["travel"]
        self.require(result["seq"] > self.seq and receipt["id"] == result["id"]
                     and receipt["status"] == "confirmed" and receipt["action"] == op
                     and receipt["actor"] == self.context[1]
                     and near(receipt["origin"], state["frame"]["position"], .4, .4)
                     and near(receipt["target"], target, .4, .4) and near(receipt["observed"], target)
                     and (receipt["previous"] is None if returning else
                          near(receipt["previous"], self.origin, .4, .4)),
                     "Travel receipt mismatch. Check player and return point before moving")
        self.seq = result["seq"]
        return result

    def wait_for(self, result, destination, phase):
        start = time.monotonic()
        # On cold approach the native owner can take a lease cycle to
        # finish creating a model. Observe only, never resend the move.
        cold = phase == "approach" and self.initial[self.name]["serial"] == 0
        while time.monotonic() - start < (90 if cold else 12):
            time.sleep(.12)
            state = self.read()
            data = state["diagnostics"]["placements"]
            self.require(state["diagnostics"].get("travel") == result["travel"]
                         and near(state["frame"]["position"], destination)
                         and data["active"] is True and data["clearing"] is False
                         and data["config"] == self.config and data["anchor"] == self.plan["anchor"],
                         "Travel, player position or placement plan changed. Check state before moving")
            rows = self.rows(data)
            for key, old in self.initial.items():
                current = rows[key]
                self.require(current["stage"] not in ("uncertain", "refused")
                             and all(current[k] == old[k] for k in ("model_key", "loot", "consumed", "access", "owner", "locked"))
                             and same_point(old, current),
                             "Placement identity or state changed during travel")
            row = rows[self.name]
            if not self.idle(state) or self.seq == result["seq"]:
                continue
            self.require(self.action in capabilities(state), "Placement checkout or other activity in progress")
            self.require(self.inventory == self.e.equipment(state) and state.get("balances") == self.balances,
                         "Observed inventory or balances changed. Check state before moving")
            if phase == "away":
                self.require(row["serial"] == self.initial[self.name]["serial"], "Outgoing serial changed")
                # The native travel driver has a one-second cooldown.
                if released(row) and time.monotonic() - start >= 1.1:
                    return state, row
            elif (live(row) and near(row["position"], row["point"], .2, .7)
                  and near(state["frame"]["position"], row["position"], row["radius"], 2)):
                self.require(phase == "approach" or row["serial"] > self.initial[self.name]["serial"],
                             "Expected a fresh placement receipt after returning")
                return state, row
        raise self.error(f"Unverified placement during {phase}. Check player, receipts and return point before moving")
