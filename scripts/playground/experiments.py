"""Bounded, data-only test sequences. Never infer success from a queued command."""
import math
import time

VIEWS = {
    "player": "Character, position, velocity and world conditions.",
    "clock": "Title time, pause flag and host tick freshness.",
    "save": "Last observed load, commit and deletion. Load identity is inferred.",
    "containers": "Equipped containers, named stack quantities and destination evidence.",
    "interactions": "Read submitted prompts, watched actions and native markers without consuming input.",
    "nearby": "Tracked objects and recent spawn requests, with independent presence evidence.",
    "camera": "Camera position and last sampled validation pad ticket.",
    "world": "Physical test props, placed loot, preview and tracked interactions with relative bearings.",
    "props": "Validation crate mesh, texture, transform, DX12 draw and depth evidence.",
    "permit": "Offer, payment proof and permit ownership in the current save.",
    "transactions": "Checking receipt, observed posting and merchant evidence.",
    "capabilities": "Session gates, available observations and supported actions.",
    "checks": "Run read-only assertions over one current snapshot.",
}
PREVIEWS = ("bagpreview", "weedpreview", "billspreview")
PAYMENTS = {f"{kind}{amount}": sign * amount
            for kind, sign in (("credit", 1), ("debit", -1)) for amount in (1, 5, 25)}
UNITS = {"addunit": 1, "removeunit": -1}
LOOK = ("lookleft", "lookright", "lookup", "lookdown")
CRATES = ("spawncrate", "inspectcrate", "clearcrate")
REVIEWS = {"reviewcash": "cash", "reviewbank": "checking"}
PERMITS = {**REVIEWS, "permitcash": "cash", "permitbank": "checking", "permitcancel": None}
CLEANUP = ("previewclear", "clearcrate", "permitcancel")
TARGETS = {"keeppropa": 0, "keeppropb": 1}
KEEP = {"keepprop": "loose", "keepbag": "bag", **dict.fromkeys(TARGETS, "loose")}
SPAWN = {"spawnprop": "loose", "spawnbag": "bag", **KEEP, "showprop": None}
PHYSICAL = (*SPAWN, "inspectprop", "collectprop", "clearprop", "forgetprop", "takebag")
INACTIVE = ("idle", "cleared", "confirmed", "equipped", "failed")
LOOSE_ITEMS = {0xBEFB879F: "Weed", 0x0E75D177: "Marked Bills"}
FILLABLE_BAG = 0x0F8B3AA4
BAG_CONTENTS = {"six.loot_befb879f": 3, "six.loot_0e75d177": 2}
# These tools accept destinations directly and must never run as suite steps.
TRAVEL = {
    "teleport_to_site": "Move near a tracked site in the managed validation world.",
    "teleport_to_waypoint": "Move to the active map waypoint in the managed validation world.",
    "teleport_to_coordinates": "Move to a known safe world position, including height, on the validation copy.",
    "set_waypoint": "Set the managed player's map waypoint to world coordinates and check it.",
    "return_to_previous_position": "Return to the last departure point for this player in the managed world.",
}
AUTOMATION = {
    "spawncrate": "Submit a temporary Six crate to the world renderer and wait for a depth-tested draw.",
    "inspectcrate": "Inspect the active visual crate and verify its draw.",
    "clearcrate": "Withdraw the current visual crate and verify renderer cleanup.",
    "reviewcash": "Route the next F11 to a $1 curb permit review. Only the player can approve.",
    "reviewbank": "Route the next F11 to a $1 garage permit review. Only the player can approve.",
    "permitcash": "Offer a $1 curb permit paid in cash. Requires in-game review and approval.",
    "permitbank": "Offer a $1 garage permit paid from checking. Requires in-game review and approval.",
    "permitcancel": "Withdraw a permit before payment submission.",
    "keeppropa": "Place a persistent loose pickup restricted to a compatible stack in bag A.",
    "keeppropb": "Place a persistent loose pickup restricted to a compatible stack in bag B.",
    **{k: f"Pulse the validation camera {k[4:]} for 220 ms." for k in LOOK},
    "collectsite": "Collect one temporary loose unit into a verified existing stack.",
    "spawnprop": "Spawn a temporary physical loose item without collecting it.",
    "spawnbag": "Spawn a physical test bag with a recorded contents manifest.",
    "keepprop": "Keep a new loose site for the next game save and spawn its pickup.",
    "keepbag": "Keep a new bag site for the next game save and spawn its pickup.",
    "showprop": "Spawn the available saved pickup at its original position.",
    "forgetprop": "Forget the inactive physical placement on the next game save.",
    "takebag": "Offer one bound bag to the game. Standalone only. Never retry a pending offer.",
    "inspectprop": "Inspect the active prop manifest without changing inventory.",
    "collectprop": "Remove a loose prop and request one unit on a verified route.",
    "clearprop": "Withdraw the live prop without forgetting its saved placement.",
    "weedpreview": "Request a temporary Weed pickup preview.",
    "billspreview": "Request a temporary marked bills pickup preview.",
    "previewclear": "Request removal of the test preview.",
    "placeapproach": "Place a temporary inspection case 3.5 m ahead for approach testing.",
    "placecase": "Place a temporary mixed case plan near the player.",
    "placeloose": "Place a temporary loose loot plan near the player.",
    "inspectsite": "Inspect the nearby plan. Awards nothing.",
    "clearsite": "Remove the temporary plan.",
    "approachsite": "Request a bounded move closer to a nearby site.",
    **{k: f"Request one checking trial of {v:+} dollars." for k, v in PAYMENTS.items()},
    **{k: f"Request {v:+} unit of an eligible carried item." for k, v in UNITS.items()},
}
SUITES = {"smoke": ["ping", "sample", "survey", "checks"],
          "crate": ["spawncrate", "inspectcrate", "clearcrate"],
          "permit_review": ["permitcash", "permitcancel", "permitbank", "permitcancel"],
          "approach": ["placeapproach", "approachsite", "inspectsite", "clearsite"],
          "interaction": ["placecase", "inspectsite", "clearsite"],
          "preview": ["bagpreview", "previewclear"],
          "prop_pair": ["spawnprop", "collectprop", "removeunit"],
          "bag_inspect": ["spawnbag", "inspectprop", "clearprop"],
          "collection_pair": ["placeloose", "collectsite", "clearsite", "removeunit"],
          "inventory_pair": ["addunit", "removeunit"],
          "payment_pair": ["credit1", "debit1"]}
STEPS = ("checks", "ping", "sample", "survey", "bagpreview", *(k for k in AUTOMATION if k != "takebag"))
ACKS = {"ping": ("pong",), "sample": ("Sample captured",), "survey": ("Registry scan queued",),
        "spawncrate": ("Crate submitted",), "inspectcrate": ("Crate inspected",),
        "clearcrate": ("Crate removed",), "permitcancel": ("Permit offer cancelled",),
        **{k: ("Open F11 to review permit",) for k in REVIEWS},
        "permitcash": ("Permit offer placed",), "permitbank": ("Permit offer placed",),
        "previewclear": ("Removal requested",), "clearsite": ("Test site cleared",),
        "inspectsite": ("Loot plan inspected", "Inspected. HUD unavailable"),
        "approachsite": ("Approach queued",),
        "collectsite": ("Site collection queued",),
        **{k: ("Physical spawn queued",) for k in ("spawnbag", "spawnprop")},
        **{k: ("Persistent spawn queued",) for k in (*KEEP, "showprop")},
        "forgetprop": ("Persistent site cleared",),
        "takebag": ("Whole bag pickup queued",),
        "inspectprop": ("Physical contents inspected",),
        "collectprop": ("Physical collection queued",),
        "clearprop": ("Physical removal queued",),
        **{k: ("Camera gesture queued",) for k in LOOK},
        **{k: ("Test site placed",) for k in ("placecase", "placeloose", "placeapproach")},
        **{k: ("Native request queued. Stay back",) for k in PREVIEWS},
        **{k: ("Payment trial queued",) for k in PAYMENTS},
        **{k: ("Inventory trial queued",) for k in UNITS}}


def dig(node, *path):
    for key in path:
        if isinstance(node, dict):
            node = node.get(key)
        elif isinstance(node, list) and isinstance(key, int) and key < len(node):
            node = node[key]
        else:
            return None
    return node


def context(state):
    return state["session"], dig(state, "frame", "actor"), dig(state, "save", "revision")


def checks(state):
    frame = state.get("frame") or {}
    tree = state.get("inventory_tree")
    diag = state.get("diagnostics") or {}
    checks = {"world": state.get("ready") and frame.get("actor") in (0, 1),
              "clock": isinstance(frame.get("time"), list) and len(frame["time"]) == 3,
              "inventory_owner": tree and tree.get("actor") == frame.get("actor"),
              "balances": isinstance(state.get("balances"), list) and len(state["balances"]) == 3
                          and all(type(x) is int and x >= 0 for x in state["balances"]),
              "registry": dig(diag, "registry", "status") == "captured",
              "journal_complete": state.get("history_truncated") is False}
    return {key: ("pass" if ok else "fail" if key == "inventory_owner" and tree else "unavailable")
            for key, ok in checks.items()}


def nearby(state):
    frame = state.get("frame") or {}
    player = frame.get("position")
    tracked = []
    for name, pos in (("station", state.get("station")),
                      ("loot_plan", dig(state, "world_loot", "site", "position")),
                      ("physical_site", dig(state, "diagnostics", "physical", "site", "position")),
                      ("pickup", dig(state, "pickup", "station"))):
        if not isinstance(pos, dict) or not isinstance(player, dict):
            continue
        try:
            x, y, z = (pos[k] - player[k] for k in "xyz")
            angle = (math.degrees(math.atan2(-x, y)) - frame["heading"] + 180) % 360 - 180
            tracked.append({"kind": name, "position": pos, "distance_m": round(math.hypot(x,y,z), 2),
                            "left_degrees": round(angle, 1)})
        except (KeyError, TypeError, ValueError):
            continue
    return tracked


def containers(state):
    data = state.get("pickup") or {}
    slots = []
    for i, slot in enumerate((data.get("positions") or [])[:2]):
        key = dig(data, "equipment", "containers", i)
        counts = dig(data, "equipment", "counts", i)
        order = data.get("item_order")
        items = (dict(zip(order, counts)) if key and isinstance(counts, list)
                 and isinstance(order, list) and len(order) == len(counts) else None)
        slots.append({"slot": "AB"[i], "position": slot, "container": key or None, "items": items})
    return {"slots": slots, "route": data.get("equipment"), "receipts": data.get("receipts"),
            "reason": data.get("reason"), "partial": dig(state, "inventory_tree", "partial")}


def inspect(state, name, idle, automation):
    frame = state.get("frame") or {}
    base = {key: state.get(key) for key in ("session", "seq", "utc_ms", "ready")}
    base["actor"] = frame.get("actor")
    if name in ("permit", "props"):
        return base | {name: dig(state, "diagnostics", name)}
    if name == "clock":
        return base | {"time": frame.get("time"), "paused": frame.get("clock_paused"), "host": state.get("host")}
    if name == "save":
        return base | {"save": state.get("save"), "load_is_inferred": True}
    if name == "player":
        return base | {"frame": frame, "idle": idle, "busy": dig(state, "diagnostics", "busy"),
                       "travel": dig(state, "diagnostics", "travel")}
    if name == "containers":
        return base | containers(state)
    if name == "transactions":
        return base | {k: state.get(k) for k in ("debit", "payment", "posting", "settlement")} | {
            "merchants": dig(state, "diagnostics", "merchants")}
    if name == "interactions":
        return base | {"rendering": dig(state, "diagnostics", "rendering"),
                       "submissions": dig(state, "diagnostics", "interactions"),
                       "input_blocked": dig(state, "diagnostics", "input_blocked"),
                       "in_range": dig(state, "world_loot", "in_range")}
    if name == "camera":
        return base | {"camera": dig(state, "diagnostics", "camera"), "player": frame.get("position")}
    if name == "nearby":
        return base | {"objects": dig(state, "diagnostics", "nearby"), "tracked": nearby(state),
                       "scope": "Observed objects only. A request is not proof of presence."}
    if name == "world":
        return base | {"tracked": nearby(state), "world_loot": state.get("world_loot"),
                       "physical": dig(state, "diagnostics", "physical"),
                       "preview": dig(state, "diagnostics", "visual"), "observation": state.get("loot_observation")}
    if name == "checks":
        return base | {"checks": checks(state)}
    actions = list(AUTOMATION) if automation else []
    if automation and "travel" in (state.get("diagnostics") or {}):
        actions.extend(TRAVEL)
    if dig(state, "diagnostics", "props", "enabled") is not True:
        actions = [s for s in actions if s not in CRATES]
    if dig(state, "diagnostics", "permit", "ready") is not True:
        actions = [s for s in actions if s not in PERMITS]
    if dig(state, "diagnostics", "physical", "targeting") is not True:
        actions = [s for s in actions if s not in TARGETS]
    if dig(state, "world_loot", "collection_enabled") is not True:
        actions = [action for action in actions if action not in ("collectsite", "collectprop")]
    if dig(state, "diagnostics", "physical", "enabled") is not True:
        actions = [action for action in actions if action not in PHYSICAL]
    if dig(state, "diagnostics", "physical", "handoff_enabled") is not True:
        actions = [action for action in actions if action != "takebag"]
    if "site" not in (dig(state, "diagnostics", "physical") or {}):
        actions = [action for action in actions if action not in (*KEEP, "showprop", "forgetprop")]
    if type(dig(state, "diagnostics", "camera", "ticket")) is not int:
        actions = [action for action in actions if action not in LOOK]
    suites = [suite for suite, steps in SUITES.items()
              if automation and all(s not in AUTOMATION or s in actions for s in steps)]
    return base | {"automation": automation, "idle": idle, "suites": suites if automation else ["smoke"],
                   "actions": actions,
                   "available": [k for k in ("host", "inventory_tree", "save", "payment", "bag",
                                              "balances", "pickup", "world_loot") if state.get(k) is not None],
                   "scope": "Tracked Playground entities only. No general world enumeration."}


def prop_record(state, stage):
    """Match the manifest against the Core observation for the very same pickup."""
    data = dig(state, "diagnostics", "physical") or {}
    visual = dig(state, "diagnostics", "visual") or {}
    resolved = visual.get("resolution") or {}
    serial, item = data.get("serial"), data.get("item")
    present = stage == "present"
    if (data.get("enabled") is not True or data.get("stage") != stage
            or type(serial) is not int or serial <= 0 or serial != resolved.get("serial")
            or type(item) is not int or item != resolved.get("item")
            or (stage != "equipped" and (visual.get("active") is not present
                                         or resolved.get("status") != (6 if present else 8)))
            or type(data.get("bound")) is not bool or type(data.get("inspections")) is not int):
        return None
    if data["bound"] and (data.get("kind") != "bag" or data.get("inventory_probe") != 8
                          or data.get("source") != "native_inventory"):
        return None
    if data.get("kind") == "loose" and item in LOOSE_ITEMS:
        expected = {f"six.loot_{item:08x}": 1}
    elif data.get("kind") == "bag" and item == FILLABLE_BAG:
        expected = BAG_CONTENTS
    else:
        return None
    if (data.get("contents") == expected and type(data.get("quantity")) is int
            and data["quantity"] == sum(expected.values())):
        return data


def eligible_prop_slots(state, item):
    """A carried stack is a prerequisite. Core must still verify the native route."""
    pickup = state.get("pickup") or {}
    gear = pickup.get("equipment") or {}
    if (pickup.get("receipts") != [None, None] or gear.get("spent") != 0
            or dig(gear, "trial", "actor") != context(state)[1]
            or dig(gear, "trial", "status") not in (2, 5, 6, 8)):
        return []
    return [i for i, row in enumerate(containers(state)["slots"])
            if row["container"] and (dig(row, "items", LOOSE_ITEMS[item]) or 0) > 0]


def site_identity(site):
    """The cooldown clock can advance without changing a placement."""
    if not isinstance(site, dict):
        return None
    pos, contents, kind = site.get("position"), site.get("contents"), site.get("kind")
    if not isinstance(pos, dict) or not all(type(pos.get(k)) in (int, float) and math.isfinite(pos[k])
                                            for k in "xyz"):
        return None
    if kind == "bag" and contents == BAG_CONTENTS or (
            kind == "loose" and any(contents == {f"six.loot_{item:08x}": 1} for item in LOOSE_ITEMS)):
        return kind, pos, contents, site.get("destination")


def matches_site(data, state):
    site = data.get("site")
    return (data.get("persistent") is True and dig(site, "state") == state
            and site_identity(site) == (data.get("kind"), data.get("position"), data.get("contents"), data.get("destination")))


def equipment(state):
    """Keep slot order, container IDs and every tracked quantity, including zeroes."""
    pickup = state.get("pickup") or {}
    gear = pickup.get("equipment") or {}
    status = dig(gear, "trial", "status")
    names = pickup.get("item_order") or []
    positions = pickup.get("positions") or []
    ids, counts = gear.get("containers") or [], gear.get("counts") or []
    if (status not in (1, 2, 5, 6, 8) or dig(gear, "trial", "actor") != context(state)[1]
            or len(ids) != 2 or len(counts) != 2 or len(positions) != 2 or positions[0] == positions[1]
            or not all(type(i) is int and i > 0 for i in positions)
            or not all(type(i) is int and i >= 0 for i in ids)
            or status == 1 and any(ids)
            or len(set(names)) != len(names) or not set(LOOSE_ITEMS.values()).issubset(names)):
        return None
    slots = []
    for position, key, row in zip(positions, ids, counts):
        if (not isinstance(row, list) or len(row) != len(names)
                or any(type(n) is not int or n < 0 for n in row) or not key and any(row)):
            return None
        slots.append((position, key, dict(zip(names, row))))
    return slots


def handoff_ready(state):
    data = prop_record(state, "present")
    slots = equipment(state)
    return (data and data.get("handoff_enabled") is True and data.get("handoff") == 0
            and data["bound"] and not data.get("settling")
            and (data.get("persistent") is False or matches_site(data, "available"))
            and dig(state, "pickup", "equipment", "trial", "status") == 1
            and dig(state, "pickup", "equipment", "reason") == 1
            and slots and all(key == 0 for _, key, _ in slots))


def guard_prop(step, state, unavailable):
    data = dig(state, "diagnostics", "physical") or {}
    site = data.get("site")
    if step == "previewclear":
        if data.get("handoff") in (1, 2, 5, 6) or data.get("stage") in ("handoff", "locked"):
            raise unavailable("Bag transfer unresolved. Do not clear the pickup")
        return
    if data.get("enabled") is not True:
        raise unavailable("Physical tests disabled or unavailable")
    if data.get("handoff") in (1, 2, 5, 6) or dig(site, "state") == "locked":
        raise unavailable("Physical pickup unresolved. Inspect world and containers without retrying")
    if step in TARGETS and (data.get("targeting") is not True or not equipment(state)
                            or not any(TARGETS[step] in eligible_prop_slots(state, item) for item in LOOSE_ITEMS)):
        raise unavailable("Need an eligible stack in the requested slot and an unused addition")
    if step in SPAWN or step == "forgetprop":
        if (dig(state, "diagnostics", "visual", "active") is not False
                or data.get("stage") not in INACTIVE):
            raise unavailable("Previous pickup still active or unresolved")
        if step in KEEP and ("site" not in data or site is not None):
            raise unavailable("Persistent placement already exists or is unavailable")
        if step in ("showprop", "forgetprop"):
            allowed = ("available",) if step == "showprop" else ("available", "cooldown")
            if not site_identity(site) or site.get("state") not in allowed:
                raise unavailable("No eligible persistent site")
    elif not prop_record(state, "present"):
        raise unavailable("Missing or changed physical pickup")
    if step == "takebag" and not handoff_ready(state):
        raise unavailable("Need an enabled, verified native bag and both equipment slots empty")


def handoff_proof(before, after, evidence):
    old = dig(before, "diagnostics", "physical")
    now = evidence["physical"]
    if not handoff_ready(before) or any(now.get(k) != old.get(k) for k in
            ("serial", "item", "kind", "contents", "quantity", "persistent")):
        return "uncertain", evidence
    if now.get("handoff") in (2, 6):
        return "pending", evidence
    if now.get("handoff") != 3 or not prop_record(after, "equipped") or not now["bound"]:
        return None
    if old["persistent"] and (not matches_site(now, "cooldown")
                              or site_identity(old["site"]) != site_identity(now["site"])):
        return "uncertain", evidence
    previous, current = equipment(before), equipment(after)
    if not previous or not current:
        return None
    changes = [(a, b) for a, b in zip(previous, current) if a != b]
    if len(changes) != 1:
        return None
    (slot, key, prior), (new_slot, new_key, items) = changes[0]
    if (slot != new_slot or key or not new_key or prior.keys() != items.keys()
            or {k: v for k, v in items.items() if v} != {"Weed": 3, "Marked Bills": 2}):
        return None
    return "pass", evidence | {"before": previous, "after": current, "equipped_slot": slot}


def prop_proof(step, before, after):
    old = dig(before, "diagnostics", "physical") or {}
    now = dig(after, "diagnostics", "physical") or {}
    evidence = {"physical": now, "visual": dig(after, "diagnostics", "visual")}
    if step == "forgetprop":
        if (site_identity(old.get("site")) and dig(old, "site", "state") in ("available", "cooldown")
                and now.get("enabled") is True and "site" in now and now["site"] is None
                and now.get("stage") in INACTIVE and dig(evidence, "visual", "active") is False):
            return "pass", evidence
        return None
    if now.get("stage") in ("failed", "locked"):
        return ("uncertain" if now["stage"] == "locked" else "fail"), evidence
    if step == "takebag":
        return handoff_proof(before, after, evidence)
    expected = {"clearprop": "cleared", "collectprop": "confirmed"}.get(step, "present")
    current = prop_record(after, expected)
    if not current:
        return None
    if step in SPAWN:
        if current["kind"] == "bag" and current.get("settling"):
            return None
        if step in TARGETS:
            index = TARGETS[step]
            if (current.get("destination") != dig(before, "pickup", "positions", index)
                    or current["item"] not in LOOSE_ITEMS or index not in eligible_prop_slots(before, current["item"])):
                return "fail", evidence
        previous = dig(before, "diagnostics", "visual", "resolution", "serial") or 0
        if current["serial"] <= max(previous, old.get("serial", 0)):
            return None
        if step in KEEP or step == "showprop":
            if not matches_site(current, "available"):
                return None
            if step == "showprop":
                if site_identity(old.get("site")) != site_identity(current["site"]):
                    return "uncertain", evidence
            elif "site" not in old or old["site"] is not None:
                return "uncertain", evidence
        elif current.get("persistent"):
            return "uncertain", evidence
        return ("pass" if step == "showprop" or current["kind"] == SPAWN[step] else "fail"), evidence
    if not prop_record(before, "present") or current["serial"] != old["serial"] or current["item"] != old["item"]:
        return "uncertain", evidence
    if old.get("persistent") and (not matches_site(current, "cooldown" if step == "collectprop" else "available")
                                  or site_identity(old.get("site")) != site_identity(current["site"])):
        return "uncertain", evidence
    if step == "inspectprop" and current["inspections"] <= old["inspections"]:
        return None
    if step == "collectprop":
        result = proof("addunit", before, after)
        if not result:
            return None
        status, receipt = result
        evidence["receipt"] = receipt
        if status != "pass":
            return status, evidence
        positions = dig(before, "pickup", "positions")
        if (old["kind"] != "loose" or dig(receipt, "trial", "item") != old["item"]
                or positions != dig(after, "pickup", "positions")
                or receipt.get("containers") != dig(before, "pickup", "equipment", "containers")
                or old.get("destination") is not None and not (
                    old["destination"] == receipt["routed"] == receipt.get("requested"))
                or positions.index(receipt["routed"]) not in eligible_prop_slots(before, old["item"])):
            return "fail", evidence
    return "pass", evidence


def identity(step, state):
    if step in CRATES:
        return dig(state, "diagnostics", "props", "serial")
    permit = dig(state, "diagnostics", "permit") or {}
    return tuple(permit.get(k) for k in ("actor", "method", "position", "stage", "holders"))


def guard_feature(step, state, unavailable):
    if step in CRATES:
        c = dig(state, "diagnostics", "props") or {}
        allowed = {"spawncrate": ("idle", "removed"), "clearcrate": ("drawn", "submitted", "failed"),
                   "inspectcrate": ("drawn",)}
        if (c.get("enabled") is not True or c.get("stage") not in allowed[step]
                or c.get("asset") != "six_playground.crate" or type(c.get("serial")) is not int):
            raise unavailable("World renderer or crate is not ready for this action")
        return
    p = dig(state, "diagnostics", "permit") or {}
    actor = context(state)[1]
    if p.get("ready") is not True or p.get("price") != 1 or actor not in (0, 1):
        raise unavailable("Waiting for permit checkout and a synchronized save")
    if step == "permitcancel":
        if p.get("actor") != actor or p.get("stage") not in ("offered", "review", "waiting"):
            raise unavailable("No unsubmitted offer for this character")
    elif (p.get("stage") not in ("idle", "cancelled", "rejected", "delivered")
          or dig(p, "holders", actor, PERMITS[step]) != "available"):
        raise unavailable("Permit already owned, locked or busy")


def feature_proof(step, before, after):
    if step in CRATES:
        c = dig(after, "diagnostics", "props") or {}
        old = dig(before, "diagnostics", "props") or {}
        serial = c.get("serial")
        if c.get("stage") == "failed":
            return "fail", c
        if (type(serial) is not int or serial <= 0 or c.get("enabled") is not True
                or c.get("asset") != "six_playground.crate"):
            return None
        if step != "spawncrate" and serial != old.get("serial"):
            return "uncertain", c
        if step == "clearcrate":
            if c.get("stage") == "removed" and c.get("renderer_status") == 0 and c.get("position") is None:
                return "pass", c
        elif (c.get("stage") == "drawn" and c.get("renderer_status") == 2 and c.get("depth") is True
              and c.get("depth_mode") in (1, 2) and c.get("draws", 0) > 0 and c.get("position")
              and (serial > old["serial"] if step == "spawncrate"
                   else c["inspections"] > old["inspections"] and c["position"] == old["position"])):
            return "pass", c
        return None
    p = dig(after, "diagnostics", "permit") or {}
    old = dig(before, "diagnostics", "permit") or {}
    if p.get("stage") in ("locked", "pending", "delivered") and p != old:
        return "uncertain", p
    cancel = step == "permitcancel"
    method = old.get("method") if cancel else PERMITS[step]
    expected = "cancelled" if cancel else "review" if step in REVIEWS else "offered"
    if (p.get("ready") is True and p.get("stage") == expected
            and p.get("actor") == context(before)[1] and p.get("method") == method
            and p.get("price") == 1 and p.get("receipt") is None and p.get("position")
            and p.get("holders") == old.get("holders") and before.get("balances") is not None
            and after.get("balances") == before.get("balances")):
        return "pass", p
    return None


def proof(step, before, after):
    """Return status plus compact evidence. None means keep waiting."""
    if after["seq"] <= before["seq"]:
        return None
    if step in CRATES or step in PERMITS:
        return feature_proof(step, before, after)
    if step in PHYSICAL:
        return prop_proof(step, before, after)
    if step in LOOK:
        previous = dig(before, "diagnostics", "camera") or {}
        now = dig(after, "diagnostics", "camera") or {}
        ticket, old = now.get("ticket"), previous.get("ticket")
        if type(ticket) is not int or type(old) is not int or ticket <= old:
            return None
        evidence = {"sampled_ticket": ticket, "before": previous.get("position"),
                    "after": now.get("position"), "movement_m": None}
        if evidence["before"] and evidence["after"]:
            evidence["movement_m"] = round(math.dist(
                [evidence["before"][k] for k in "xyz"], [evidence["after"][k] for k in "xyz"]), 3)
        # Pad sampling and title camera motion are separate facts.
        return "pass", evidence
    if step == "collectsite":
        site = after.get("world_loot") or {}
        prior = before.get("world_loot") or {}
        result = site.get("collection_result")
        if result in ("refused", "locked"):
            return ("blocked" if result == "refused" else "uncertain"), site
        if (result != "confirmed" or prior.get("collection_result") == result
                or prior.get("temporary") is not True or site.get("temporary") is not True
                or not dig(prior, "site", "position")
                or dig(prior, "site", "position") != dig(site, "site", "position")
                or dig(prior, "site", "collected_at") is not None
                or type(dig(site, "site", "collected_at")) is not int):
            return None
        receipt = proof("addunit", before, after)
        if receipt:
            return receipt[0], {"site": site["site"], "receipt": receipt[1],
                                "respawn_in_minutes": site.get("respawn_in_minutes")}
        return None
    if step in ("ping", "sample"):
        return "pass", {"seq": after["seq"]}
    if step == "survey":
        record = dig(after, "diagnostics", "registry") or {}
        if record.get("seq", 0) > before["seq"] and record.get("status") != "pending":
            return ("pass" if record.get("status") == "captured" else "fail"), record
    if step in (*PREVIEWS, "previewclear"):
        visual = dig(after, "diagnostics", "visual") or {}
        status = visual.get("status")
        if (step == "previewclear" and status == "Pickup removed" and visual.get("active") is False
                and dig(before, "diagnostics", "visual", "active") is True):
            return "pass", visual
        if step in PREVIEWS and status == "Pickup object present - stay back" and visual.get("active") is True:
            return "pass", visual
        # Consecutive preview types can fail with identical text. The game
        # puts the request in WAITING before acknowledging a fresh command.
        acknowledged = (dig(after, "ack", "id") != dig(before, "ack", "id")
                        and dig(after, "ack", "result") in ACKS[step])
        if status and visual.get("active") is False and (acknowledged or visual != dig(before, "diagnostics", "visual")):
            return "fail", visual
    site = after.get("world_loot") or {}
    if (step == "placeapproach" and site.get("temporary") is True and site.get("site")
            and site.get("marker") is True and site.get("in_range") is False
            and 3.3 <= (site.get("distance_m") or 0) <= 3.7):
        return "pass", site["site"]
    if (step in ("placecase", "placeloose") and site.get("temporary") and site.get("site")
            and site.get("in_range") is True):
        return "pass", site["site"]
    if step == "clearsite" and site.get("temporary") is False:
        return "pass", {"temporary": False}
    if step == "inspectsite" and site.get("inspections", 0) > (dig(before, "world_loot", "inspections") or 0):
        return "pass", {"inspection": site.get("last_inspection")}
    if step == "approachsite" and site.get("in_range") and not dig(before, "world_loot", "in_range"):
        prior = dig(before, "world_loot", "site", "position")
        if (prior and prior == dig(site, "site", "position") and site.get("approach_used") is True
                and dig(before, "frame", "position") != dig(after, "frame", "position")):
            return "pass", {"tracked": nearby(after)}
    if step in PAYMENTS:
        r = after.get("payment") or {}
        t = r.get("trial") or {}
        if not r.get("token") or r["token"] == dig(before, "payment", "token"):
            return None
        if t.get("status") in (1, 5, 6):
            return ("uncertain" if t["status"] == 5 else "blocked"), r
        old = dig(before, "balances", 1)
        if t.get("status") == 4 and type(old) is int and r.get("submitted") is True:
            ok = (t.get("transaction") and r.get("report") and t.get("before") == old
                  and r.get("actor") == t.get("actor") == context(before)[1]
                  and t.get("delta") == r.get("delta") == PAYMENTS[step]
                  and dig(after, "balances", 1) == old + PAYMENTS[step] == t.get("expected"))
            if ok:
                return "pass", r
    if step in UNITS:
        latest = dig(after, "pickup", "trial") or {}
        if (latest.get("sequence") != dig(before, "pickup", "trial", "sequence")
                and latest.get("status") in (6, 7, 8)):
            return ("uncertain" if latest["status"] == 7 else "blocked"), latest
        slot = int(UNITS[step] < 0)
        receipt = dig(after, "pickup", "receipts", slot)
        t = dig(receipt, "trial") or {}
        if not receipt or dig(before, "pickup", "receipts", slot) is not None:
            return None
        if t.get("status") == 7:
            return "uncertain", receipt
        positions = dig(after, "pickup", "positions") or []
        route = receipt.get("routed")
        if t.get("status") == 5 and route in positions and len(positions) == 2:
            i = positions.index(route)
            a, b = receipt["before"], receipt["observed"]
            ok = (t.get("transaction") and t.get("report") and t.get("actor") == context(before)[1]
                  and receipt.get("delta") == UNITS[step] and a[i] >= 0 and b[i] == a[i] + UNITS[step]
                  and a[1-i] == b[1-i] and t["before"] + UNITS[step] == t["after"])
            added = dig(before, "pickup", "receipts", 0)
            if slot == 1 and added:
                # A paired removal must restore the same item in the same bag.
                ok = (ok and dig(added, "trial", "status") == 5
                      and added.get("delta") == 1 and added.get("routed") == route
                      and added.get("containers") == receipt.get("containers")
                      and dig(added, "trial", "actor") == t.get("actor")
                      and dig(added, "trial", "item") == t.get("item")
                      and added.get("before") == b and added.get("observed") == a)
            return ("pass" if ok else "fail"), receipt
    return None


def same_payment_save(original, state, receipt):
    """Accept one commit to the same slot after a completed payment only."""
    old = original.get("save") or {}
    new = state.get("save") or {}
    load = old.get("load") or {}
    commit = new.get("commit") or {}
    return (context(original)[:2] == context(state)[:2] and state.get("ready") is True
            and state["seq"] > original["seq"] and type(old.get("revision")) is int
            and new.get("revision") == old["revision"] + 1
            and new.get("load") == load and new.get("delete") == old.get("delete")
            and load.get("slot") and commit.get("slot") == load["slot"]
            and commit.get("generation") == load.get("generation")
            and commit.get("sequence", 0) > max(load.get("sequence", 0),
                                                  dig(old, "commit", "sequence") or 0)
            and receipt.get("submitted") is True and dig(receipt, "trial", "status") == 4
            and state.get("payment") == receipt
            and dig(state, "balances", 1) == dig(receipt, "trial", "expected"))


def run(steps, first, read, send, idle, unavailable):
    """Pin a single world. Stop at the first refusal, ambiguity or change of context."""
    report = {"session": first["session"], "from": first["seq"], "steps": [], "status": "pass"}
    seen = first["seq"]
    start = time.monotonic()
    prop_serial = None
    collected = None

    def observe():
        # A Windows reader can race atomic replacement. Retry only reads.
        for _ in range(3):
            try:
                return read()
            except (PermissionError, FileNotFoundError):
                time.sleep(0.03)
        return read()

    def current():
        nonlocal seen
        state = observe()
        if context(state) != context(first) or not state["ready"] or state["seq"] < seen:
            raise unavailable("World, actor or save changed")
        seen = state["seq"]
        return state

    for index, step in enumerate(steps):
        row = {"step": step, "status": "blocked"}
        report["steps"].append(row)
        try:
            if index and steps[index - 1] in PAYMENTS and step in PAYMENTS:
                # The game saves shortly after the credit receipt. Do not
                # arm the next payment while that save can invalidate it.
                receipt = report["steps"][-2]["evidence"]
                deadline = time.monotonic() + 6
                while True:
                    state = observe()
                    if (context(state)[:2] != context(first)[:2] or state["seq"] < seen
                            or not state["ready"] or state.get("payment") != receipt
                            or dig(state, "balances", 1) not in (None, receipt["trial"]["expected"])):
                        raise unavailable("World or payment changed before next step")
                    seen = state["seq"]
                    if context(state) != context(first) and dig(state, "balances", 1) is not None:
                        if not same_payment_save(first, state, receipt):
                            raise unavailable("Unexpected save transition between payments")
                        if idle(state):
                            first = state
                            row["after_commit"] = state["save"]["commit"]
                            break
                    if time.monotonic() >= deadline:
                        raise unavailable("Waiting for same-slot save after payment. Next request not sent")
                    time.sleep(0.15)
            before = current()
            if step in CRATES or step in PERMITS:
                guard_feature(step, before, unavailable)
            if step == "previewclear":
                guard_prop(step, before, unavailable)
            if step in PHYSICAL:
                guard_prop(step, before, unavailable)
                physical = dig(before, "diagnostics", "physical")
                if step not in SPAWN and step != "forgetprop" and prop_serial and prop_serial != physical["serial"]:
                    raise unavailable("Physical pickup changed")
                if step == "collectprop" or (step in ("spawnprop", "keepprop", *TARGETS) and "collectprop" in steps[index:]):
                    if dig(before, "world_loot", "collection_enabled") is not True:
                        raise unavailable("Physical collection disabled")
                    if sum(s in ("addunit", "collectsite", "collectprop") for s in steps) > 1:
                        raise unavailable("Only one inventory addition allowed")
                    if step == "collectprop" and physical.get("kind") != "loose":
                        raise unavailable("Only a loose item can be collected")
                    items = LOOSE_ITEMS if step in SPAWN else (physical["item"],)
                    if not any(eligible_prop_slots(before, item) for item in items):
                        raise unavailable("Need an existing eligible stack and unused inventory trials")
            if step == "removeunit" and collected and dig(before, "pickup", "receipts", 0) != collected:
                raise unavailable("Physical collection receipt changed before reversal")
            if step in PAYMENTS and type(dig(before, "balances", 1)) is not int:
                raise unavailable("No current checking observation")
            if time.monotonic() - start > 30:
                raise unavailable("Experiment time limit reached")
            if step == "checks":
                outcome = checks(before)
                row.update(status="fail" if "fail" in outcome.values() else
                           "incomplete" if "unavailable" in outcome.values() else "pass", evidence=outcome)
            else:
                if not idle(before) and step not in CLEANUP:
                    raise unavailable("Wait for idle outdoor free roam")
                if step in PREVIEWS and dig(before, "diagnostics", "visual", "active"):
                    raise unavailable("Existing preview still active")
                row["status"] = "uncertain"
                ack = send(step, before)
                row.update(id=ack["id"], result=ack["result"])
                if ack["result"] not in ACKS[step]:
                    row["status"] = "blocked"
                else:
                    if step in LOOK:
                        time.sleep(0.54)
                    deadline = time.monotonic() + (9 if step in (*PREVIEWS, *PHYSICAL) else 5)
                    pending = None
                    while time.monotonic() < deadline:
                        outcome = proof(step, before, current())
                        if outcome and outcome[0] == "pending":
                            pending = outcome[1]
                        elif outcome:
                            row.update(status=outcome[0], evidence=outcome[1])
                            if step in PHYSICAL and outcome[0] == "pass":
                                prop_serial = outcome[1]["physical"].get("serial")
                                if step == "collectprop":
                                    collected = outcome[1]["receipt"]
                            break
                        else:
                            pending = None
                        time.sleep(0.12)
                    else:
                        if pending:
                            row.update(status="pending", evidence=pending,
                                       reason="Waiting for in-game pickup. Do not retry or clear the bag")
        except unavailable as exc:
            row["reason"] = str(exc)
        except (ValueError, TypeError, IndexError, KeyError, AttributeError, OSError) as exc:
            row["reason"] = f"Incomplete observation ({type(exc).__name__})"
        row["seq"] = seen
        if row["status"] != "pass":
            report["status"] = row["status"]
            break
    report["remaining"] = steps[len(report["steps"]):]
    return report
