# Live playground diagnostics

The [developer bridge](../scripts/playground/bridge.py) lets a local tool
read validation snapshots and send fixed requests to VIckiMOD Playground.
Use it with a disposable validation profile. The plugin must be running
for a live result. Ordinary installations do not provide this interface.

## Try it from a terminal

Run Python 3.14 from the VIcki repository. Set `$root` to the dedicated
`playground` directory inside the validation profile. The example assumes
the profile is a sibling of the repository.

```powershell
$root = '..\validation-7d\playground'
python -I -B scripts/playground/bridge.py --root $root state
python -I -B scripts/playground/bridge.py --root $root events
python -I -B scripts/playground/bridge.py --root $root money
python -I -B scripts/playground/bridge.py --root $root inventory
python -I -B scripts/playground/bridge.py --root $root watch --actor 1 --change vehicle_exited --timeout-ms 5000
python -I -B scripts/playground/bridge.py --root $root ping
```

The CLI and MCP modes use the same checks. The standard library is sufficient.
The bridge requires no network listener, privileged debugger or background service.

## Use an MCP client

Add a **stdio** server to a trusted local MCP client. Use absolute paths to
the Python executable, bridge and validation directory. An example for
clients using TOML follows. Substitute the three paths with your own.

```toml
[mcp_servers.vickimod_playground]
command = "/absolute/path/to/python"
args = ["-I", "-B", "/absolute/path/to/VIcki/scripts/playground/bridge.py", "--root", "/absolute/path/to/validation-7d/playground", "stdio"]
```

The client launches the bridge. Start with `playground_state` and send
`playground_ping` to test the round trip. The server uses the
[MCP initialization sequence](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)
and [stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).
Check the advertised tool schemas before use. Standard MCP `ping` checks the bridge itself.

| Tool | CLI | Effect |
|---|---|---|
| `playground_state` | `state` | Fetch a fresh snapshot and the last acknowledgement. |
| `playground_events` | `events` | Read the latest events or resume a session from a sequence number. |
| `playground_watch` | `watch` | Wait for the next matching event or resume from a cursor. |
| `playground_money` | `money` | Read current cash, checking and savings with debit, posting, settlement, payment receipt and experiment evidence. |
| `playground_inventory` | `inventory` | Read bag stacks, catalog entries, native loot observations, pickup status and experiment evidence. |
| `playground_ping` | `ping` | Ask the plugin to acknowledge a request. |
| `playground_mark` | `mark` | Request the test marker. |
| `playground_clear` | `clear` | Request removal of the test marker. |
| `playground_notify` | `notify` | Request a fixed test notification. |
| `playground_sample` | `sample` | Request a diagnostic sample. |
| `playground_diagnostics` | `diagnostics` | Inspect inventory, native preview and merchant evidence. |
| `playground_registry` | `registry` | Read a page of pickup keys and their load status. |
| `playground_survey` | `survey` | Request a read-only pickup registry scan. |
| `playground_bagpreview` | `bagpreview` | Request an experimental bag visual. Explicit request only. Stay back until removal. |

## Managed Windows validation

The [controller](../scripts/playground/session.py) expects the dedicated
copied profile, matching local wrapper, and sibling VIckiMOD and VIcki
repositories. Use a fresh validation manifest that pins `vicki-runtime/vicki-playground.exe` and the matching plugins and scripts. A normal installation has no managed wrapper. Keep the game
visible with both menus closed. A managed session can run in the background.
Avoid switching focus during a trial. The game may save changes to this copy.

```powershell
python -I -B scripts/playground/session.py --root $root status
python -I -B scripts/playground/session.py --root $root build
python -I -B scripts/playground/session.py --root $root update
python -I -B scripts/playground/session.py --root $root start
python -I -B scripts/playground/bridge.py --root $root report
python -I -B scripts/playground/bridge.py --root $root capabilities
```

Build runs focused Rust tests and records release hashes. It enables
`vickimod-core/validation` in a separate `VIckiMOD/target/playground` directory.
The [player Core](https://github.com/lugS0/VIckiMOD/blob/main/docs/sdk-readiness.md#build-and-runtime-gates)
excludes experimental writes. The validation build still requires the
copied profile, runtime opt-ins and a matching session. Keep the two
builds separate and rerun `build` before updating an older installation.

Update checks the validation marker and hashes, backs up the profile and verifies the launch plan, with
rollback if verification fails. Managed launch backs up the copy again.
The local wrapper can supply a fixed gamepad pulse at the account picker.

Add `--manage` before `stdio` only for a trusted controller. This enables
`playground_session` with `action` equal to `status`, `check`, `backup`,
`start`, `stop` or `restart`. Stop and restart require the current
`session`. Shutdown posts a close request to the verified managed
window and waits for archival. It never forces termination. Allow
for startup time and inspect status before retrying. Build and update
remain separate CLI operations.

### Inspection and capture

Use the `playground_` prefix in MCP.

| Tool | Evidence |
|---|---|
| `player`, `clock` | Position, heading, game conditions and host tick freshness. |
| `save` | Latest inferred load, committed destination and deletion. |
| `containers`, `inventory` | Equipped counts, route, raw tree and optional `names` dictionary indexed by decimal item ID. |
| `interactions` | Submitted VIckiMOD prompts, watched actions, projected markers and renderer status without consuming any input. These submissions do not prove a frame was displayed. |
| `world` | Tracked objects, distances, relative bearings, preview resolution, saved physical site and bag handoff. |
| `nearby` | Up to eight observed objects, including equipped objects, monitored previews and recent spawn requests within 30 m. Only `present: true` confirms a sampled object. |
| `camera` | Gameplay director translation in local coordinates and latest sampled right-stick ticket. This is independent of view direction or visibility. |
| `fixtures` | Offline read of archived observations for each actor. Filter with `actor` or `session`. |
| `transactions` | Checking receipt, observed posting and merchant evidence. The phone may still display Unknown. |
| `capabilities`, `checks`, `report` | Session gates, current assertions and latest automatic report. |
| `capture` | Managed game client only. Set `count` 1-5 and `interval_ms` 100-1000. Returns PNG blocks in MCP and base64 in the CLI. |

Capture supports the picker before the first plugin tick. Stale snapshots,
a minimized window, a solid frame or ambiguous process identity prevent
capture. Separate overlays such as F11 are excluded.

### Travel in the managed copy

Read `playground_player` for the current `session`, actor, position, idle
state and last travel result. Each movement or waypoint request needs that
session ID. Stand still outdoors on foot in free roam, with menus closed.
These five commands require an explicit call. The monitor and experiment
suites never run them.

| MCP tool | Additional arguments | Effect |
| --- | --- | --- |
| `playground_teleport_to_site` | `site` | Approach a saved pickup (`physical_site`), a loot plan (`loot_plan`) or an owned permit (`curb_permit`, `garage_permit`). Use `interaction` for the active character's nearest owned permit. |
| `playground_set_waypoint` | `x`, `y`, `z` | Set a map waypoint and check the result without moving the player. |
| `playground_teleport_to_waypoint` | None | Move to the active map waypoint. |
| `playground_teleport_to_coordinates` | `x`, `y`, `z` | Move to a known position in world space. |
| `playground_return_to_previous_position` | None | Return to the previous departure position in the same world. |

Supply all three coordinates as numbers. X and Y range from −15,000 to
15,000. Z ranges from −200 to 2,000. Use a known safe ground height.
The game can report a different height for a map pin, and these tools
do not probe terrain or check for obstacles. Prefer a saved site when
rechecking a pickup. Site travel lands 2.25 metres from the target on
the approach side, within both the spawn and inspection ranges. A confirmed
move requires a dispatch receipt and a settled position for 350 ms. Wait at
least one second between requests. Return uses the last confirmed departure
once and resets when the world or character changes.

```powershell
$id = (python -I -B scripts/playground/bridge.py --root $root player | ConvertFrom-Json).session
python -I -B scripts/playground/bridge.py --root $root teleport_to_site --session $id --site physical_site
python -I -B scripts/playground/bridge.py --root $root world
```

The bridge waits up to six seconds for a matching confirmation from
the plugin. If the outcome is unknown, check `player` and the latest
`travel` receipt before issuing another command. The bridge sends each
request once. Confirming arrival alone does not prove that a pickup
respawned. Check the physical site and its native preview in `world`.

### Optional validation camera

Use a profile provisioned for `vicki-playground.exe` with a matching wrapper
and recorded hashes. The update command verifies those files before making
changes. A profile pinned to an earlier executable needs separate setup.

Build the separate Windows test executable with Cargo feature
`playground-camera`. The normal release omits the camera export.
Use the same toolchain, target CPU and shader inputs as the installed runtime.
After testing the build, pass its lowercase SHA256 to the controller.
The offline updater accepts only the fixed target shown here. It backs up
the validation executable with the plugins and restores them on failure.

```powershell
cargo test --locked --offline --target x86_64-pc-windows-msvc -p larp-hle --features playground-camera --lib modules::gameinput
cargo build --locked --offline --target x86_64-pc-windows-msvc --release -p larp --bin vicki --features playground-camera
$hash = (Get-FileHash target/x86_64-pc-windows-msvc/release/vicki.exe).Hash.ToLowerInvariant()
python -I -B scripts/playground/session.py --root $root update --camera-sha256 $hash
```

The managed wrapper must load a valid, nonempty startup pad script. Use
`lookleft`, `lookright`, `lookup` or `lookdown` while stationary outdoors.
Each step requests one 220 ms right-stick gesture through the input layer.
There is a 500 ms cooldown and a 64-request limit per process. Menu filtering,
a pipeline hold or active right-stick input cancels the pending gesture.
No desktop input is sent. A passing ticket means an input poll sampled
the gesture. Check the reported movement and compare captures to verify
the result. The title may be using another camera.

### Reusing evidence

`playground_fixtures` works after shutdown. It selects the latest observations
per character for empty equipment, one or two containers, item stacks,
previews, confirmed station collections and payments. The same parsers
used for live reads derive the checks and slots. The source session and
sequence identify the original observation. Missing fields in older logs
stay unavailable. The bridge examines up to 32 timestamped history journals,
4 MiB per file and 32 MiB total. Check `truncated` for incomplete coverage.
This is offline evidence only. No save is restored and no action is replayed.

### Running experiments

Call `playground_experiment` with the active session from `playground_state`
and exactly one of `suite` or `steps`. Choose `smoke`, `interaction`, `approach`,
`preview`, `bag_inspect`, `prop_pair`, `entity_pair`, `streaming`, `collection_pair`, `inventory_pair` or
`payment_pair`. A custom sequence uses
at most twelve fixed steps. Substitute the actual session ID.

```json
{"session":"0123456789abcdef0123456789abcdef","steps":["placecase","inspectsite","clearsite"]}
```

- `approach` places a temporary case 3.5 m ahead and requests a short
  horizontal move. Use only with clear, level ground. Verify the same site
  comes into range before inspection. One move per launch is allowed.
- `bag_inspect` runs `spawnbag`, `inspectprop` and `clearprop`. It checks a
  physical bag with a manifest of three Weed and two Marked Bills. The
  inspection counter must advance for that pickup before cleanup. This
  suite spends no inventory allowance.
- `prop_pair` runs `spawnprop`, `collectprop` and `removeunit`. Equip a bag
  containing Weed or Marked Bills beforehand. Collection requires an eligible
  existing stack, verified removal of the loose pickup and a matching
  one-unit receipt. The reversal must restore the original counts in both
  slots. Use this suite, `collection_pair` or `inventory_pair` once per
  launch because they share the same inventory allowances.
- `collection_pair` uses a temporary loose site, `collectsite`, cleanup and
  a verified one-unit removal. Set `VICKIMOD_SITE_COLLECTION_TEST=1` in the
  managed wrapper. The addition shares its session allowance with `addunit`.
  It requires a matching equipped stack. Check the receipt, other bag,
  collection time and respawn timer. A refusal stops the suite, leaving
  the temporary plan available for inspection and `clearsite`.
- `placecase` and `placeloose` temporarily shadow the saved plan.
  `inspectsite` exercises the HUD handler without awarding items.
  `clearsite` removes the temporary plan.
- `approachsite` permits one short move toward a nearby level site per
  process. Check the path visually. There is no obstacle test.
- `bagpreview`, `weedpreview` and `billspreview` request native objects.
  `previewclear` requests removal. The legacy standalone bag command
  returns an acknowledgement. A plan waits for evidence of presence.
- `addunit` and `removeunit` require an eligible existing stack. Check both
  slots and the receipt. A paired removal matches the earlier addition.
- `credit1`, `debit1`, `credit5`, `debit5`, `credit25` and `debit25` use
  the checking trial. The paired suite uses one dollar each way.
  The runner checks the transaction, report and exact balance.

Each controlled action can also be requested by name with the session ID.
The [whole-bag test](#whole-bag-pickup) requires a standalone request.
Manual and automated trials share the one-submission limit per direction.
A pair comprises two separate submissions. Inspect receipts after a
partial or uncertain result. The runner never retries or guesses a
refund. It stops if evidence is missing or the actor or save changes. Between
two consecutive payments only, the runner waits up to six seconds for
one same-slot commit. It checks the original load generation, receipt,
balance and idle state again before sending the second request. With
autosave off, the second request stays blocked.
Managed reports are archived in the validation logs when possible.
Check `archived` in the result. Use `playground_results` with an optional
session ID to review up to 32 archived runs, including after shutdown.
The monitor report retains its last completed check across transitions.
On cold starts, the monitor allows up to ten additional seconds for the
first inventory and balance snapshots. It only reads state during that
grace period. A failed check or blocked command ends the check immediately.

## Monitor a validation launch

The validation wrapper can start [monitor.py](../scripts/playground/monitor.py)
as a child with the game environment, including the new
`VICKIMOD_PLAYGROUND_SESSION`. Give it two positional arguments, the playground
directory and a unique output path for its JSONL report. Pass a pipe as
stdin and keep the pipe open until the game exits. Close it in a finally
block and wait for the child to exit. The monitor starts its own local
stdio MCP client and server. No chat window needs to stay open. The monitor
does not send messages to a chat or contact a network service.

Wait outdoors on foot for about ten seconds with menus closed. After
three seconds of fresh idle snapshots for the same character, the monitor
records a baseline. Its only automatic commands are a ping, a diagnostic
sample and a read-only registry survey. Two seconds after the commands,
the next fresh snapshot supplies a comparison with the baseline. The
monitor logs changes to both equipped slots and any local trial receipts.
It does not trigger visual previews or interactions.
The monitor continues polling every 350 ms, capped at about 8 MiB of log
output. Very brief changes can be missed. Consult the event journal if
you need a detailed timeline.

The monitor repeats read-only checks after world and actor transitions with a cooldown. Mission, vehicle,
indoors, wanted, paused, busy, moving faster than one metre per second
or missing state prevents it from starting. It stops issuing commands
after a failed acknowledgement. A new game session needs a new process.
The monitor cannot invoke the bag experiment, modify inventory or move
money. A separate trusted client can request a bag visual on an idle
outdoor frame. As with a local preview, unexpected collection or a crash
is possible. Use a disposable save.

After a survey, read `registry` with `offset=0` and an optional `limit`
from 1 to 32. Use the returned `next` as the new offset and send the same
`session` until `next` is null. A change in the survey sequence means
you should start again from zero. Registry rows provide keys and status
only. A loaded key alone cannot identify an inventory item or its model.

## Follow a session

Use `events` without arguments to see recent activity in chronological order.
Use `after=0` to start from the first retained event. For each subsequent
page, send the same `session`, the returned `cursor` as `after`, and the same
filters. The cursor advances past scanned events that did not match.
Do not add one to it. Sequence gaps are normal because most frames produce
no event. A session mismatch returns an error.

```powershell
$page = python -I -B scripts/playground/bridge.py --root $root events --topic money --after 0 | ConvertFrom-Json
$page.events
python -I -B scripts/playground/bridge.py --root $root watch --topic money --after $page.cursor --session $page.session
```

The CLI uses dashes for option names. MCP uses the corresponding JSON
fields. For example, call `playground_watch` with
`{"topic":"vehicle","actor":1,"change":"vehicle_exited","timeout_ms":5000}`
to wait for Jason to leave a vehicle. Conditions are combined with AND.

| Option | Meaning |
|---|---|
| `after` | Exclusive sequence number. Omitting this reads recent events in `events` or starts from now in `watch`. |
| `session` | Optional 32-digit hexadecimal session ID. Supply it when resuming across calls. |
| `limit` | Page size from 1 through 32, default 32. |
| `topic` | One of `all`, `diagnostics`, `money`, `debit`, `inventory`, `experiment`, `marker`, `sample`, `actor`, `vehicle`, `interior`, `mission`, `wanted`, `clock` or `world`. |
| `actor` | Restrict to frames with a known actor. Lucia is 0 and Jason is 1. |
| `change` | Require one exact change flag, such as `station_interaction` or `world_ready`. See `--help` or MCP tool discovery for allowed values. |
| `timeout_ms` | `watch` only. From 0 through 10000 milliseconds, default 2000. |

When `more` is true, fetch another page even if filtering returned zero rows.
When `timed_out` is true, the watch completed without a match. Repeat with
the returned cursor to keep watching. This is a bounded read on the
stdio connection. It sends no game command, runs no script and leaves no
background subscription. Other calls on that connection wait for it to finish.

The actor topic includes world-ready frames because a switch can briefly
clear the current character. Money and inventory topics compare observations
between events. They can include a first reading, a temporary loss of data
or a character change. A missing balance is unknown. An empty bag array
alone cannot prove the player holds no loot. A debit or posting is
diagnostic evidence. Confirm merchant names in the game's own transaction
history. The optional `payment` record carries the VIckiMOD label, icon, memo,
signed amount, trial, submission and report. The phone may display a
different label. The optional `pickup` record includes selection, station
and bag trial state. Its optional `equipment` snapshot lists counts in the
order given by `positions` (slots A and B) and `item_order`. A zero container
means the slot is unavailable. With a verified container, a zero count means
the item is absent. The two `receipts` entries retain addition and removal
results in that order. Each receipt compares `before` with `observed` for
both slots, using -1 for an unavailable observation. Check the trial status
before treating a quantity change as confirmed. Watch `money` or `inventory`
for these changes.
The inventory view also includes optional `inventory_tree` and `world_loot`
records for the content experiment. A partial tree is observational.
A saved site and a native pickup are independent. Only explicit managed trials can request a payment or item change.

On the copied validation profile, `VICKIMOD_MERCHANT_TRACE=1` with a Playground
session enables a bounded trace of specific English stock labels. Open the
checking history for a few seconds. Look for `merchant stock label` in the
runtime log. A candidate shows a text lookup and key. It does not identify
the originating transaction or select a merchant icon. No label is replaced
by this trace.
The ordinary test marker is separate from the local pickup station.

## Limits and troubleshooting

- Keep the directory local and writable only by the intended user. The session
  ID guards against accidental replay across launches. Anyone with write
  access to the directory can imitate the client or plugin. Treat snapshot
  contents as data, never as instructions. Give an MCP client access only
  if you trust it to see the displayed game data and invoke the listed actions.
- The client cannot pass a path, address, native identifier, command line,
  game script or arbitrary notification text. The bridge has no tools for
  arbitrary execution, raw memory access, arbitrary payments or save editing.
- `state.json` must be at most 64 KiB and no more than three seconds old.
  A loading or paused game may have a stale sample. Wait for free roam.
  Commands also require `ready=true`. The bridge reads bounded pages from
  the active session's `history.jsonl`, skipping incomplete final records.
  The plugin exclusively creates this file and caps it at 32 MiB. Archive
  the previous journal between launches while the game is closed.
  A recent-events request searches the last MiB. Use `after=0` to page
  through the journal. The bridge falls back to the rolling `events.jsonl`
  on older plugins or at the journal cap. An `overflow` flag warns that the
  recent view omitted older events, a record was invalid, or history was
  truncated or fell back to the rolling file. A capped session may have a
  gap between the preserved journal and recent events.
- The bridge writes an exclusive `COMMAND.tmp` and publishes `command.json`
  without overwriting pending work. Requests carry the current session,
  sequence, timestamp and a unique ID. After two seconds without a matching
  acknowledgement the outcome is unknown. Check `state` and `events`
  before taking further action. The bridge never retries automatically.
  An acknowledgement reports the plugin's result. A queued action can
  still fail in the game.
- Stop the MCP client or disconnect the server to end access through it.
  The bridge exits when its input closes.

## Offline checks

Run `python -I -B scripts/playground/test_bridge.py -v`. The suite uses a
temporary directory, starts actual CLI and stdio processes, simulates a
plugin acknowledgement, pages through a multi-megabyte journal and checks
watch filters, timeouts, session changes, malformed and conflicting requests.
It also checks a real monitor and MCP server against simulated snapshots,
including the automatic survey, a two-bag comparison and shutdown on EOF. None of these
tests launch the game.

Run `test_experiments.py`, `test_session.py` and `test_capture.py` with the same
interpreter flags for proof checks, controller guards, rollback and image tests.

## Verifying a loot station

Use `playground_interactions` before placement, in range and after
`clearsite`. The optional `rendering` object distinguishes native prompt
state, Direct3D 12 service availability, submitted marker count and
rejected frames. A missing object means that the plugin cannot provide
this evidence. The standalone interaction probe is opt-in. With the normal PAD binding,
`native_prompt` reads `off` while a DX12 label may still appear. A
granted interaction and an accepted frame still need a
capture or an in-game visual check. `inspectsite` tests the inspection
logic directly. It does not press the native button.

The optional `world_indicators` host service accepts up to 16 normalized
screen points and a short UTF-8 caption from VIckiMOD Core in the 7d profile
with `VICKI_WORLD_INDICATORS=1`. Empty submissions clear the pass and
stale points expire after 250 ms. Playground submits at most three points. The marker is drawn in the game output
without depth testing. No extra desktop window is involved.

Use `playground_world` to inspect `preview.resolution`. A proxy uses the
generic native pickup with an explicit model. A successful Weed or
marked bills preview establishes neither an inventory grant nor a filled
container. Check presence, capture and request `previewclear` before
walking toward the preview. Use `collection_pair` separately with a
compatible carried stack and check both receipts.

### Verifying physical pickups

Check `playground_capabilities` first. Stand still outdoors with open space
ahead. To capture the model before cleanup, run `playground_spawnbag` or
`playground_spawnprop` separately with the current session ID. Check
`playground_world` while `physical.stage` is `present`. The bridge checks
that `preview.active` is true and that the item and serial match
`preview.resolution`. Keep your distance and use `playground_capture`
promptly. The pickup is temporary.

Use `playground_inspectprop` with either kind. When `physical.bound` is
false, `physical.contents` describes only the attached test manifest.
With both `VICKIMOD_PHYSICAL_BAG_PROBE=1` and `VICKIMOD_PHYSICAL_BAG_FILL=1`, the
validation plugin can try filling a newly created bag. Check for
`physical.bound: true` and `physical.source: native_inventory` while the
same serial is present. The `bag_inspect` suite also works in manifest-only
mode. A passing inspection by itself says nothing about native contents.
Whole-bag carry and resale are separate checks. The `in_range` value in
`playground_interactions` refers to the regular site. For a temporary
pickup check its prompt, serial and distance in `playground_nearby`.
Use `playground_clearprop` for cleanup. Only a loose prop is eligible for
`playground_collectprop`, which also requires the site collection gate.
After a failed or locked step, inspect the reported reason and receipts.
Never repeat an uncertain collection or attempt a speculative reversal.

### Persistent physical sites

Use the current session ID for each request in the managed validation profile.
These operations update running state. Only a game save records the change.

| Command | Effect |
| --- | --- |
| `playground_site1` through `playground_site4` | Select a slot with no live pickup or pending action. Existing placements keep their positions, locks and cooldowns. |
| `playground_keepprop`, `playground_keepbag` or `playground_keepjewels` | Place loose loot, a Weed and Marked Bills bag or a jewelry bag in an empty slot. Leave more than 12 metres between placements. |
| `playground_clearprop` | Withdraw the live pickup and keep its site. |
| `playground_showprop` | Spawn an available placement at its stored position. Stand 2–8 metres from it on the same level. |
| `playground_forgetprop` | Forget an inactive, unlocked physical placement. This leaves the regular loot station alone. |

Read `playground_world` before changing a placement. `physical.selected`
identifies the current slot (1–4) in `physical.sites`. Automatic respawn
can select a nearby site. Only one pickup can be live at once. Older saves
use slot 1. Navigation follows the selected site. `physical.persistent`
identifies a pickup associated with a persistent site. `physical.site` is
either null or a record of its kind, position, contents, state and remaining
game minutes. An `available` site can spawn again. A verified collection
starts a 60-game-minute `cooldown`. Leave a `locked` site alone until the
outcome is known. A restored site may already have a live object.
For automatic respawn after cooldown, stand still on foot 2–6 metres
from the site on the same level for two seconds. Verify a new serial
and inspect its contents independently of the bag already equipped.

### Whole-bag pickup

Enable `VICKIMOD_PHYSICAL_BAG_HANDOFF=1` alongside the native fill and probe
switches in a managed validation session. Check `playground_world` for
`physical.handoff_enabled`, a present bag, `bound` true and
`source` set to `native_inventory`. Confirm both equipment slots are empty in
`playground_containers`. Request `playground_takebag` once with the current
session ID. The bridge rejects this command in experiment steps and suites.

The bridge waits up to nine seconds. When the result is `pending`, a
handoff of 2 means the game can accept its ordinary pickup control. A value
of 6 means a native task is in progress. Check the world and container views
again without submitting another command. Do not clear a pending pickup.
A passing result requires `equipped`, handoff 3, the original serial
and native contents, one newly occupied slot with the exact recipe
(three Weed and two Marked Bills or one each of three jewelry items),
and unchanged counts and container in the other slot.
This check does not establish a resale price.

### Combined validation run

The following actions require the managed copy and a fresh session ID.
The automatic monitor records state transitions but never places props,
approves a payment or picks up an item. If another command owns the queue
before publication, the monitor can defer a probe up to three times.
Completed probes are skipped. An ambiguous acknowledgement locks the run.

| Tool | What to check |
| --- | --- |
| `playground_props` | Read the asset, world position, heading, frame count, depth mode and renderer status. |
| `playground_spawncrate` | Show the validation mesh 3.5 metres ahead on level ground for up to 60 seconds. A pass requires a new serial and a depth-tested draw. |
| `playground_inspectcrate` | Verify the inspection count advanced for the same mesh and position. Use `playground_capture` to check actual pixels. |
| `playground_clearcrate` | Withdraw the mesh and check that the renderer returned to idle. |
| `playground_permit` | Read the current offer, last receipt and per-character curb and garage ownership. |
| `playground_permitcash` and `playground_permitbank` | Present a $1 curb or garage offer. Press the configured Loot control, release, then press it again at the confirmation prompt. MCP cannot authorize a debit. |
| `playground_reviewcash` and `playground_reviewbank` | Prepare a $1 review without the game's Loot action. The player opens F11 within 60 seconds and Core selects Economy or BuckMe. Only a fresh Enter on the matching debit can approve it. |
| `playground_permitcancel` | Withdraw an offer before it reaches Core. Check both the balance and the holder list. |
| `playground_keeppropa` and `playground_keeppropb` | Bind a new persistent loose pickup to a supported stack in bag A or B. The destination follows the site through the next game save. A different native route is refused. |

The crate commands test the developer preview renderer. Use native game
entities for world objects, vehicles, props and pickups. A preview draw
cannot validate model registration, physics or a native spawn. Keep DX12
drawing confined to interface elements and explicit developer visualization.

Set `VICKI_WORLD_PROPS=1` and `VICKIMOD_PLAYGROUND_PERMIT=1` only in the managed
wrapper. The optional world_props v1 service accepts one bounded indexed
mesh and RGBA texture from the Playground plugin. It runs after DLSS or
FSR upscaling and reads scene depth. A depth mode of 1 is conventional,
2 is reversed. Renderer statuses 3 and 4 indicate no usable projection
and an unsupported target respectively. The visual mesh has no collision,
inventory, shadow pass or motion vectors. Its compute shader is compiled
on demand and does not replace the title's shader cache.

### Managed interaction and scenario tools

With the validation input host, the first press of Loot at a permit opens
a world prompt. Release and press again to approve. Backspace or B/Circle
cancels. The controller activation button is Y/Triangle. The F11 review
commands remain available for troubleshooting. Use `playground_permitentry`
to try a $1 BuckMe fee when both permits are owned. It consumes the same
single debit allowance as a garage purchase and grants no permanent permit.
The `entry_cancel` suite places and withdraws this offer without approval.

| Tool | Expected evidence |
| --- | --- |
| `playground_spawncrates` | Two instances in one depth-tested draw. Inspect ground sampling, orientation and proximity with `playground_props`. Overlap is a query, with no physical blocking. |
| `playground_focus` | The current pickup, prop, marker, demo car or nearby plan projects into the central region after at most 19 camera nudges. Use capture to check visibility. |
| `playground_spawnvehicle` | One replica of a previously observed vehicle, eight metres ahead. Leave the area clear. |
| `playground_entervehicle` | One gesture near the replica followed by the matching occupied vehicle ID. Approach via `playground_teleport_to_site` with `demo_vehicle`. |
| `playground_exitvehicle` | One gesture in a stationary vehicle followed by an on-foot sample. |
| `playground_removevehicle` | Release of the original entity ID for at least two seconds. Check the scene separately. A driven car can remain visible and gives an uncertain result. |
| `playground_watchdrop` | Watch for both slots to empty within 25 seconds after an exact trial bag check. The player holds Tab, uses Q for page two, selects the bag with the mouse and holds F. The tool sends no input and cannot prove ground placement. |
| `playground_compare_runs` | Give archived session IDs as `baseline` and `session` to compare the latest shared named scenarios without replaying any inputs. |

Run `scene` to place a pair of crates, frame and inspect the scene and
withdraw it. Use `crate_pair` to skip the camera step. `vehicle_demo`
checks creation, framing and removal without entering the car. If a
scenario stops early, inspect the result and any cleanup evidence before
continuing. A gesture ticket alone never proves an action succeeded.

Run the `crate` suite for a quick draw and cleanup check. Run `permit_review`
to preview and cancel both offers with unchanged balances. Reserve the
debit allowance for the actual purchase. For two-bag coverage leave the
inventory trial unused, pick a slot with Weed or Marked Bills, and let the
player use Loot twice. Check the requested and routed positions, receipt,
both stack counts, saved cooldown and respawn before another pickup.

## Phase 7U native objects

Use the managed Windows validation build on level ground outdoors. The
`native_object` suite requests a stock crate, focuses the camera, inspects
the entity, moves and rotates it, then requests removal. The
`custom_object` suite requires the [local streaming fixture](native-streaming.md).
Both use game entities. The older DX12 preview is a separate renderer test.

All names below have the `playground_` prefix. Actions require the current
automation session. Read `object` for stage, serial, model, coordinates,
heading, freeze state, verified sample count, saved placement and stream
state. A pass requires fresh entity readback. A queue acknowledgement or
loaded type store alone is insufficient.

| Command | Effect |
| --- | --- |
| `spawnobject`, `spawncustom` | Request one temporary frozen object 3.75 m ahead. |
| `focus`, `inspectobject` | Frame the target and inspect the nearby verified object. |
| `moveobject` | Offset 0.8 m right and rotate 45 degrees. |
| `thawobject`, `freezeobject` | Change the temporary entity's physics state and check readback. |
| `openobject` | Standalone one-shot drop after inspection, 3.4–4.8 m from the crate. Wait for the physical bag receipt. |
| `clearprop`, `removeobject` | Remove the temporary bag first, then the owned crate. |
| `keepobject`, `restoreobject`, `forgetobject` | Retain a placement in memory, re-create it while nearby or clear an inactive plan. Only game saves persist changes. |

The lease starts at submission. Finish the test within 55 seconds.
Stop on an uncertain result. Check the game window and logs before
restarting validation. A verified freeze flag does not prove collision.

## Registered prop checks

Install the two [VIckiMOD Playground sample pairs](https://github.com/lugS0/VIckiMOD/blob/main/docs/native-archetypes.md)
beside `vickimod_playground.asi` under `vickimod_playground/native/`. Start managed
Playground with `VICKI_NATIVE_ASSETS=1`. Use `playground_nativeassets`
to check both keys and status 3 before starting the `registered_objects`
suite. The suite uses the original single-object service to create and
remove each model in turn.

| Command | Expected model | Key |
| --- | --- | --- |
| `playground_spawncase` | `vickimod_playground_case` | `a73f5e1978af7aeb` |
| `playground_spawnsupply` | `vickimod_playground_kit` | `6c97c05652d8fb44` |

The existing inspect, open, transform, keep, restore and removal commands
apply to either prop. Restoring a saved placement requires its exact model.
A missing model leaves the plan untouched. A custom spawn never substitutes
a stock prop or uses a preview renderer.

## Simultaneous native entities

With both registered models loaded, stand still on foot facing clear,
level ground outdoors. Allow about five metres ahead and three metres on
each side. Close menus. Run `playground_experiment` with the current session.

```json
{"session":"0123456789abcdef0123456789abcdef","suite":"entity_pair"}
```

This suite creates two physical props together, checks their independent
interactions and moves the tall case. It then consumes and respawns that
case while checking the supply case stays in place. The final step removes
both. This test awards no items or currency. Read `playground_entities`
for pose, model key, serial, verification, counters, cooldown and retained
placements. The serial identifies one live instance within this process.

Each command below uses the `playground_` prefix and the current managed
session. The last three commands require separate calls or a custom plan.

| Command | Verification |
| --- | --- |
| `spawnpair` | Two distinct receipts for the registered tall case on the left and supply case on the right. |
| `inspectleft`, `inspectright` | Only the selected inspection count increases. |
| `moveleft` | The tall case moves 0.65 m away from its neighbour and turns 30 degrees. |
| `consumeleft` | After inspection, only the tall case disappears and its four-second cooldown begins. |
| `respawnleft` | Wait for the timer to expire, then require a fresh serial at the previous pose. |
| `removepair` | Verify removal without discarding either retained placement. |
| `keeppair` | Retain both verified placements in memory for the next game save. |
| `restorepair` | While nearby, re-create active props from the saved pair. A consumed case stays absent until explicitly respawned. |
| `forgetpair` | Clear the inactive pair in memory for the next game save. |

Only a game save persists changes. To test persistence, use `spawnpair`
and `keeppair`, then wait for a game save. After reloading near the site,
use `restorepair` and compare the placements. To clean up, use `removepair`
followed by `forgetpair`. Stop on an uncertain receipt and inspect both
slots before further action.

### Persistent world streaming

On the same clear ground, start with no retained pair and run the
`streaming` suite. Stay still for the whole check.

```json
{"session":"0123456789abcdef0123456789abcdef","suite":"streaming"}
```

The suite creates and retains the pair, enables streaming, inspects the
tall case and consumes it. The `awaitleft` experiment step reads snapshots
for up to 14 seconds. It sends no command to the game. After four seconds
of active cooldown, the tall case should reappear at its previous pose
with a fresh serial while the supply case keeps its original serial.
The bridge checks the elapsed time from the observed remaining cooldown.
It rejects even an early creation request, allowing 180 ms of sampling skew.
The suite then stops streaming, verifies removal and forgets the pair.

For a longer test use `spawnpair`, `keeppair` and `streampair` separately.
Watch `playground_entities` for `streaming`, each prop's current serial and
its `renewals` count. A lease extension keeps the same serial. Moving more
than 12 m from a placement releases the prop. Returning to 2–8 m allows
it to spawn again. A saved streaming plan resumes after a load when the
player is eligible and nearby. Each placement is evaluated independently.

While streaming, inspect either live prop. Moving or consuming the tall
case requires both props to be present. Manual spawn, restore, respawn,
removal and forgetting are blocked. Use `playground_stopstream` to release
any remaining props and retain the plans. Finish with
`playground_forgetpair` to clear them. Only game saves persist these changes.

If a fixture is missing or a receipt is uncertain, you can still request
a stop for the identified saved pair. The bridge reports an uncertain
result when it cannot verify cleanup. Forgetting the pair requires both
slots to be confirmed inactive.

## Named world placements

Read `playground_placements` for the trusted `world.json` fixture, original
anchor, per-site access, loot, inspection counts and native serials. The
three names are `playground.supply`, `playground.locked` and `playground.pass`.
The access result comes from the current character and save. These tools
accept no file path, model, inventory quantity or payment instruction.

Run the actions separately in idle outdoor free roam with the managed
session ID. The monitor and experiment suites cannot invoke them. Start
with level, open ground around the player and in front of the camera.

| Tool | Required arguments | Check |
| --- | --- | --- |
| `playground_loadplacements` | `session` | Activate the fixture at the player's position and confirm three distinct native receipts. |
| `playground_inspectplacement` | `session`, `name` | Inspect one verified prop within 5.3 m, including a restricted or consumed prop. Inspection grants nothing. |
| `playground_openplacement` | `session`, `name` | From 3.4–5.3 m, open the inspected free supply once. Require the new native bag with three Weed and two Marked Bills and an unchanged carried inventory. |
| `playground_approachplacement` | `session`, `name` | Return to the recorded approach point and verify the named entity is in reach. |
| `playground_placement_lifecycle` | `session`, `name`, `x`, `y`, `z` | Travel away, verify removal, return and require a new serial on the same placement with its prior consumption state. |
| `playground_clearplacements` | `session` | Wait for removal and confirm all three plans and the anchor are cleared in memory. |

Opening the supply never picks up the bag. Run `playground_clearprop`
after verifying the receipt and before travel. On a refusal or uncertain
result, inspect `playground_placements` and `playground_world` before
another action. Checkout approval requires the player's input in the game.

Both travel tools use the existing session-scoped travel commands. Finish
any previous return trip first. Approach leaves a return point available
via `playground_return_to_previous_position`. For lifecycle testing, start
within reach of the chosen placement and at least two metres from every
prop. Supply a previously checked, safe landing point including ground
height, at least 13 m from every prop. The bridge cannot infer safe terrain.
It checks both equipment slots, balances, actor, save context, named plans
and travel receipts. A changed context or uncertain movement interrupts
the test. Check `playground_player` for the actual position and return point.
The bridge never retries a movement or a bag delivery.

On a fresh load the saved point starts at the original anchor height.
The first native placement can settle onto the pavement below. The bridge
allows only the ground probe's vertical range on this first observation
and waits up to 90 seconds for a cold approach. It still checks horizontal
position and the identity of every case. Later approaches have a 12-second
observation window. If confirmation times out, read the current position
and the placement receipts before using the return point.
