# Game-thread events and save slots

**Implementation status.** The [host API](../mod-host.md#game-updates) provides ticks and [opt-in save observations](#experimental-save-event-delivery). The [dispatcher](../../apps/larp/src/mods/host/game_events.rs) runs independent listeners. The [weather installer](#shared-hook-ownership) coordinates the three shared clock sites with Six Core. [Slot dispatch](#testing-slot-transitions) runs with a synthetic source in tests. No supported build advertises active slots. Six Core still dispatches its own plugin ticks.

Use VODKA's existing in-game update callback for a read-only tick service. Keep active-slot notifications behind a separate capability. We can identify the update thread in the source today. We still need evidence that the game accepted a particular save.

## Where to run plugin work

| Execution point | What the code does | Decision |
| --- | --- | --- |
| [Direct module load](../../apps/larp/src/main.rs) | The loader calls plugin init before mapping the title. | Subscribe to lifecycle ready here. Hook availability is still unknown. |
| [Startup](../../apps/larp/src/run.rs) | Installs hooks, then delivers ready before `spawn_main`. | Publish confirmed capabilities immediately before ready. Even a successful ready event can be followed by startup failure. |
| [`ingame_ticking`](../../apps/larp/src/hooks.rs) | Calls the original state update between Reflex markers. The [build table](../../crates/larp-game/src/hooks.rs) identifies the update thread and excludes the loading screen. | Deliver one tick after the outermost original returns and `tick_end()` completes. Preserve the original result and marker order. Measure plugin time separately. |
| Render token, input, overlay or timer | Each has its own thread or cadence. | Never substitute any of these for a missing game update. |
| [Six Core bridge](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/crates/six-core/src/game_thread.rs) | After `CheatsUpdate`, Core reads the clock, dispatches ABI v7 ticks for valid samples and separately schedules deferred work. | Preserve sampling, queued commands, spawning and UI work. A post-update observation does not grant a script context. |
| [Script interpreter](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/crates/six-core/src/script_context.rs) | Runs bounded work for a matching script owner. Navigation and map publishing rely on that ownership. | Keep this in Core. Do not add an interpreter hook or expose native calls through tick. |

The installer in `hooks::reflex` attempts the tick and render hooks independently. Record success for **the tick site itself** outside the diagnostics feature gate. The [driver backend](../../crates/larp-gpu/src/reflex.rs) can be inactive even when the wrapper runs. A missing build entry or failed placement leaves the service unavailable. Never install a second detour or require a particular GPU.

## Game events v1

Query `game_events`, major 1, **from the ready callback**. Return `UNAVAILABLE` before ready, on unsupported builds, or after closing begins. The [existing lifecycle dispatcher](../../apps/larp/src/mods/host/lifecycle.rs) consumes one-shot event bits and has no payload argument. Leave its ABI and behavior unchanged.

Use the [host v1](../mod-host.md#call-the-host) calling convention, size and version checks, status codes, context and lifetime rules. Both functions return an `i32` status. The [C header](../examples/vodka_mod_api.h) and [Rust SDK](../../crates/vodka-mod-api/src/lib.rs) assert the x64 layout.

| Table member | Semantics |
| --- | --- |
| `size, abi_version, capabilities, reserved` | Four unsigned 32-bit fields with reserved set to zero. The default capability is `TICK = 1`. Reserve `SLOT = 2` for verified identity. The [experimental switch](#experimental-save-event-delivery) adds `LOAD_OBSERVED = 4`, `SAVE_COMMITTED = 8` and `SAVE_DELETED = 16`. |
| `subscribe(context, mask, callback, user, token_out)` | On `OK` write a nonzero `u64` token scoped to this plugin and service. Clear a valid output on failure. Reject null callbacks or token outputs with `INVALID`. Reject empty or unknown bits with `INVALID` and unavailable bits with `UNAVAILABLE`. Never silently downgrade a combined request. |
| `unsubscribe(context, token)` | Remove a live subscription and return `OK`, or return `UNAVAILABLE`. Already captured callbacks may still run. Keep user data and code valid across threads through exit. |

The callback signature is `void WINAPI callback(void *user, const VodkaGameEventV1 *event)`. Borrow the immutable event for the call only. Use fixed-width fields in this order.

| Field | Meaning |
| --- | --- |
| `u32 size, kind` | Payload size in bytes and one event bit. |
| `u64 sequence` | Starts at 1 on the first observed update after subscription. Each subsequent outer update advances once. Every listener sees the same number for that update. |
| `u64 generation, scope` | Slot revision and opaque process-local profile/configuration identity. Zero means unavailable. Never use scope as a persistent filename. |
| `u32 slot_state, reserved` and `u8 slot[8]` | Unknown (0), reserved for confirmed identity (1), inferred load (2) or committed destination (3). Clear reserved and unused bytes. An identified slot contains exactly `SARC` and four ASCII digits, without a terminator. No paths, account IDs or save data. |

On Windows x64, assert a 32-byte service table and a 48-byte payload in both SDKs. Check field offsets and calling conventions too. A tick reports a completed update. It makes no promises about elapsed simulation time, pause, player readiness or script ownership. Keep the event independent of Six's [`GameClockSnapshot`](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/crates/six-sdk/src/abi.rs). A later state service can expose validated samples. Never synthesize missing clock values from wall time.

### Ordering and shutdown

1. Start dispatch only after all ready listeners return. Bind to the first outer update thread. Preserve every original call, suppress nested dispatch and stop event delivery on an unexpected thread change. Report it once. Never replay missed ticks in a burst.
2. Snapshot the ordered listener list and current slot revision once per update. Use plugin load order and then subscription order. Deliver every due slot notification before any tick for that sequence. Changes during either pass take effect on the next update.
3. Publish immutable listener lists on edits. Allow 32 subscriptions per plugin and 64 total, returning `LIMIT` on overflow. Keep the idle path to a fast availability check. Avoid per-tick allocation, blocking waits, file access, and calls into plugins while holding host, save or driver locks. Plugins should hand expensive work to their own bounded workers and discard stale results by generation.
4. Add a nonblocking close signal at the start of [suspend](../../crates/larp-hle/src/modules/lifecycle.rs), [CRT exit](../../crates/larp-hle/src/modules/kernel.rs) and direct return. The existing shutdown observer runs after suspend routines or save draining. The suspend deadline can bypass it entirely. Close admission before that work. Use one atomic admission protocol for the closing flag and in-flight count. Either a callback claims a permit before close or it is skipped, even in a captured batch.
5. Keep shutdown notification separate. Track the admitted plugin, let its callback finish before notifying it, and skip its notification if it stalls. Never join the update thread from an exit callback. Keep one [250 ms total shutdown allowance](../../apps/larp/src/mods/host.rs) including any wait for callbacks. Preserve the independent suspend deadline.
6. An in-process callback can stall the game. Record overruns with rate-limited, plugin-scoped diagnostics. Timeouts cannot safely unwind native code. Do not unload a module or run a replacement tick on another thread.

## When a save slot is trustworthy

[VODKA storage](../../crates/larp-hle/src/modules/xgamesave.rs) scopes containers by user and service configuration. A size probe, successful read, async retry, enumeration, migration or committed write can involve a different slot from the one being played. [Launcher inventory](../../launcher/src-tauri/src/save_import.rs) distinguishes profile, title and slot. It cannot tell which world the game entered.

[Six's current scan](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/crates/six-sdk/src/state.rs) picks the newest matching directory by modification time. [Core](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/crates/six-core/src/host.rs) polls about every 2.5 seconds and scans after clock load. Registration immediately replays its current value, initially `SARC0000`. That name is also a possible real slot. Never use it to mean unknown.

**Keep SLOT unavailable until a supported build can correlate a title-confirmed load with one exact logical container and scope.** Require a reliable transition-start signal too, so consumers can invalidate old work. Storage operations alone never trigger a selection. Validate the following rules before advertising the bit.

| Observation | State for the next eligible update |
| --- | --- |
| First subscription | Replay the current slot snapshot once to that subscriber, including unknown. |
| Transition starts or scope becomes ambiguous | Advance the generation, clear identity and suspend slot-dependent work. |
| Confirmed load, including reloading the same slot | Publish a fresh confirmed generation. Duplicate reports of the same completion are idempotent. |
| Failed, cancelled or superseded load | Ignore stale completions. Remain unknown until the title confirms the active world. |
| Multiple transitions while updates are stopped | Publish the latest snapshot with its advanced generation. Consumers must detect a new generation even if the final name matches the old one. |

Keep the load attempt ID separate from the public revision. Capture both scope and attempt at the source. A late completion for A must never undo B. Update the snapshot under synchronization and release it before invoking any listener. Save-dependent plugins must suspend while identity is unknown. Workers may stage results only. Publish them at a later eligible update with a confirmed matching scope and generation. A cached event gives no authority to publish while updates are suspended.

### Testing slot transitions

The [slot reader and test source](../../apps/larp/src/mods/host/game_events/slots.rs) separate the consumer contract from the missing title signals. The only producer is compiled under `cfg(test)`. It starts unknown at generation 1. Beginning a load publishes a new unknown generation and returns a unique attempt. Only acceptance of that exact attempt, profile scope and eight-byte name can publish a confirmed generation. Cancellation consumes the attempt. Losing the profile invalidates any pending completion.

The [scheduler](../../apps/larp/src/mods/host/game_events.rs) takes one slot snapshot per observed update when a source is present. A new subscription receives the current generation once. Each change reaches all slot listeners before any tick for that update. Tick listeners see the same revision. The runtime passes no source, so tick fields remain zero and both `SLOT` and `TICK | SLOT` return `UNAVAILABLE`. Enabling the trace below leaves this behavior unchanged.

### Collect save observations

The optional [storage trace](../../crates/larp-hle/src/modules/xgamesave/slot_trace.rs) helps distinguish browsing, reading, writing and restoring the clock. It cannot confirm the active world. It is off by default. For a Windows run, use a disposable installation with a **separate data directory** and copies of test saves. Close other launchers first. From a fresh PowerShell session beside the test launcher, run the following commands.

```powershell
$env:VODKA_TRACE_SAVE_SLOTS = '1'
$env:LARP_LOG_FILE = Join-Path $env:TEMP ("vodka-save-" + [guid]::NewGuid() + ".log")
Start-Process -FilePath .\vodka-launcher.exe -Wait
Select-String -LiteralPath $env:LARP_LOG_FILE -SimpleMatch 'save-slot trace' |
    ForEach-Object { $_.Line }
```

Play one session and exit both the game and launcher. The runtime replaces the log on each start. Close the PowerShell session to discard the overrides. Share only reviewed trace lines. Other log entries can contain private information.

| Observation | Evidence |
| --- | --- |
| `sync_read`, `async_read` | The runtime delivered a nonempty blob layout for an exact `SARC` plus four ASCII digits. The async label stays with the original result through retries and handle reuse. A size query, short buffer or failed count write produces no read event. |
| `commit` | A container update committed. An autosave can target a different slot from the last manual load. |
| `delete` | An existing SARC container was removed. A failed request, missing container or individual blob removal produces no deletion notification. |
| `stale_read` | A read crossed a successful SARC deletion. Its bytes still reach the game. It clears pending load evidence and cannot identify a load. |
| `clock_installed`, `clock_unavailable` | Six Core reported success or failure installing its clock hooks. The startup line `Core clock observer registered=true` alone only confirms callback registration. |
| `before_load`, `after_load`, `after_save` | The existing clock hook owner (`core` or `vodka`) observed the operation. A matching `entry` joins the load entry and return on the same thread. The hook itself supplies no slot ID. |

With tracing enabled, VODKA asks an already loaded Six Core for its optional private `six_core_clock_trace_v1` callback before mapping the game. Core can therefore report clock activity with the weather fix off. With VODKA's weather hooks active, VODKA reports directly. Tracing never installs extra hooks. Storage tracing still works if neither owner reports clock events.

### Interpreting the tracker

The [tracker](../../crates/larp-hle/src/modules/xgamesave/slot_trace/detector.rs) runs when tracing or experimental save events are enabled. It compares an inferred load with the last successful game-data write. Tracing alone never exposes either value to plugins. Neither option changes sidecar files.

1. Three consecutive async deliveries for one scope and slot within one second set `triple=true`. Only two header-only deliveries followed by one header-plus-data delivery set `candidate=true`. Empty, duplicate or unexpected blobs set `other=true` and disqualify the pattern.
2. A `before_load` within one second consumes the candidate once and records its `candidate_seq`. Every load entry clears `loaded` and advances `generation`, even if there was no match.
3. The matching `after_load` must return on the same thread through the same hook owner within one second. A match sets `loaded` and advances the generation again, even on a reload of the same slot. Another traced read, a save callback or a commit interrupts a pending match. An old return cannot complete a newer attempt.
4. A successful `commit` with `writes_data=true` records `destination` and `commit_seq`. The final update to the game-data blob must write nonempty bytes. A metadata edit, deletion or clock save alone leaves the previous destination intact. Saving into a different slot leaves `loaded` unchanged.

For example, load A and save to B. Expect `loaded=A` and `destination=B` on the data commit. A second clock save callback must keep the same `commit_seq`. Check cancelled saves, autosaves, failed writes and reloads in a disposable profile. Missing optional fields mean unknown. A clock return does not establish that the game accepted the world, and the timing windows are experimental.

The trace stops at 4,096 observations per process. Sort by `sequence` across threads. Commit observations receive their sequence under the storage lock and log after releasing it. The tracker assigns each provider root a process-local numeric `scope`. Switching scope clears both identities and invalidates outstanding matches. Trace rows omit paths, account identifiers, blob names and contents.

Compare browsing without loading, cancelling, loading an older manual save after an autosave, reloading the same slot and switching A → B → A. Repeat with an identically named slot under a different test profile. Record the player action and the world that actually appeared separately. A read close to a clock callback remains circumstantial. Before enabling the capability, identify a title signal for the start of a specific attempt and a matching acceptance signal that survives those controls.

## Experimental save event delivery

Set `VODKA_EXPERIMENTAL_SAVE_EVENTS=1` before launching the runtime. The default is off. This switch is independent of `VODKA_TRACE_SAVE_SLOTS=1`. The 4,096-row log limit never stops event processing. With both switches off, the runtime skips observation and keeps the original tick-only capability mask. The existing update hook must be available. The flag adds no new game hooks.

Subscribe at `READY` using [the SDK](../modding-api.md#experimental-save-events). The [C and C++ sample](../examples/save_events.c) reports observations without opening save files. A clock owner is necessary to infer a load. Without compatible Six Core or the VODKA weather hooks, load identity stays unknown and successful writes still report their destinations. An advertised capability only indicates support for notifications.

| Moment | Delivery rule |
| --- | --- |
| Subscription | Each load token starts with its own snapshot, initially unknown. A late subscriber gets the load at its subscription boundary, even when the latest event was a commit. Commit and deletion tokens skip all prior mutations. |
| Load entry or provider change | Advance the generation and report unknown. Clear cached identity and invalidate pending work. |
| Matched clock return | Advance the generation again and report the inferred scope and slot. A failed, expired or interrupted match stays unknown. A clock callback cannot establish whether the title accepted the world. |
| Successful nonempty game-data write | Deliver the destination once per observed commit, including repeated writes to the same slot. Preserve the load generation. On a scope change the invalidation precedes the commit. |
| Successful container deletion | Announce the removed slot once after the versioned container is renamed away or a legacy-only save is quarantined. Deleting the inferred load or changing provider first advances the generation and announces unknown. Clear a matching cached destination and any in-flight read inference. |
| Eligible update | Capture one listener list and one retained batch. Process observations in source order, with plugin and subscription order inside each entry, before delivering ticks. Every callback in that update shares its update sequence. Changes from callbacks wait until a later update. |

The [history](../../crates/larp-hle/src/modules/xgamesave/slot_trace/events.rs) retains 32 changes in memory. The [dispatcher](../../apps/larp/src/mods/host/game_events/saves.rs) never blocks on a busy producer. Ticks continue and pending notifications wait for the next eligible update. Loading screens can delay callbacks. An overrun logs a warning and skips the incomplete history for affected tokens. A load subscription needs its initial snapshot to remain in history through first delivery. After an overrun, deletion listeners receive `SAVE_DELETED` with `SLOT_UNKNOWN`, scope zero and eight zero bytes. This gap signal precedes any load replay and must never trigger cleanup. Load listeners resynchronize to the current snapshot. Commit-only listeners receive future writes without a gap callback. Closing the service can discard undelivered events.

This interface is for observation. Do not persist sidecars from inferred loads, treat commits as a durable journal, use an update sequence as a write ID, or use a process-local scope as a cross-session profile key. Never run file I/O or game natives in a callback. The verified `SLOT` bit stays unavailable.

To check the gate, run the [native sample tests](testing.md) with a Windows x64 developer shell. The harness builds C and C++ listeners and exercises both switch values. For a disposable game test enable tracing as well, load A, save to B, reload A and inspect the trace next to the listener messages. Expect a commit for B while A remains the inferred load. Repeat with a cancelled save and an autosave when possible. A save callback without a data commit must produce no destination event. Delete a disposable inactive slot and then the loaded slot. Confirm that only the latter clears the load, and a repeated delete produces no second event.

## Six Core migration gates

### Shared hook ownership

On build 1.0.2.1 the [VODKA hook table](../../crates/larp-game/src/hooks.rs) and [original Six Core definitions](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/crates/six-core/src/title_v1021.rs) target the same bytes for `update_overtime`, `weather_clock_save` and `weather_clock_load`. Previously the [Core watcher](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/crates/six-core/src/host.rs) could miss the mapped image once the save entry changed, or either installer could reject the other's hooks.

The [weather fix](../../apps/larp/src/weather.rs) remains opt-in. The [private clock protocol](../../apps/larp/src/weather/clock.rs) decides ownership once per process. It applies to the normal startup path with one resident `six_core.dll` loaded before the title. Restart after updating either binary. Loading or replacing Core during play is unsupported.

| Startup condition | Owner of the three shared sites |
| --- | --- |
| Weather fix off, unsupported build or loader without coordination | Core uses its existing validation and only adds the overtime hook if the primary bridge fails. Older loaders with their own weather fix can still conflict. |
| Weather fix on without Core | VODKA installs its usual weather hooks after validation. |
| Weather fix on with an older Core that wants hooks, or a refused reservation | VODKA skips the optional fix and logs the reason. |
| Compatible Core accepts the installation | VODKA owns all three sites. Core handles the notifications once its watcher attaches. `SIX_CORE_NO_HOOKS=1` leaves Core notifications disabled. |

Before [mapping the title](../../apps/larp/src/run.rs), VODKA calls the Core export `six_core_clock_v1(op: u32, base: usize) -> u32` using the system calling convention. A return of 1 means accepted. Only commit supplies a nonzero base.

1. Reserve (1) excludes Core's installer while VODKA validates all eleven weather sites. The watcher retries outside the host lock.
2. Commit (2) follows successful placement. Core checks the mapped module name, image size and base. Its ordinary discovery path still requires the original save bytes.
3. Cancel (3) releases an unused reservation on startup failure or after a clean rollback. If restoration fails, startup stops with Core still excluded. No installer chains through a changed entry.
4. After save (4) flushes the Core sidecar. Before load (5) pauses scripts. After load (6) refreshes Core's existing slot discovery. These callbacks preserve the original results and run outside the weather watchdog lock.
5. After overtime (7) supplies the fallback clock sample only when Core lacks `CheatsUpdate`. Both paths preserve the original `u8` argument and result. ABI v7 consumers keep a single tick source.

These notifications are private. They cannot establish which save the title accepted. The separate [rain control](../../apps/larp/src/rain.rs) continues to use the actual weather installation result.

### One dispatcher per consumer

- Keep 7C.2 additive. Existing Core users stay on ABI v7. Test new events with an independent observer. Six Vehicles continues using host v1 diagnostics.
- For 7C.3, decide tick and slot ownership separately, once per session. Coordinate the Core watcher started from DLL attach with VODKA's later ready notification. Resolve ownership before forwarding events. A legacy loader never calls ready, so its existing startup must continue without waiting. If Core already owns a stream, keep that ownership for the session. No timeout-based takeover.
- Compare the two tick sources in observation-only mode first. Core's update currently precedes its deferred work. A VODKA post-update event may see different samples. Require parity for clock validity, pause, sampling age, input and UI order before routing v7 ticks. Retain the native bridge and script ownership checks. Never deliver both sources to the same consumer.
- Fix Core's eight-entry dispatch snapshot before extending it. Registration currently accepts additional distinct plugins. Test nine listeners so accepted registrations cannot silently disappear. Current tick consumers are Activities, Co-op, Interiors, Properties and Robberies.
- Keep the legacy slot path until sidecar handoff is safe. [Interiors](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/plugins/six-interiors/src/lib.rs) can flush dirty state during a switch. [Properties](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/plugins/six-properties/src/lib.rs) loads and publishes claims before registration. Both assume slot zero at startup. Prevent premature writes and isolate profiles before adopting scoped identities. Stage old-state flush and new-state load away from the update thread. Publish prepared claims only on a matching confirmed update. Resume dependent ticks only after the matching generation is ready. On failure preserve the prior files and keep dependent work paused.

## Acceptance checks

| Test | Required observation |
| --- | --- |
| Synthetic update with two plugins | Both receive the same sequence. Self-removal, peer removal, late subscription, nested calls and capacity limits follow the contract. No callbacks under locks. |
| No subscribers, failed placement, startup error, disabled mods | Original return, startup and marker behavior remain unchanged. No fabricated events. |
| Concurrent close, reentrant exit and stalled listener | No new delivery after closing. No deadlock or extended watchdog deadline. |
| Disposable save profiles | Older manual save after newer autosave, cancelled load, same-slot reload, A → B → A and identical names under different profiles never select a slot from timestamps. |
| In-game validation | Compare update order and timing with zero and two listeners, Reflex on and off where supported, weather on and off, menus, pause, loading and exit. Verify Windows and Linux through Proton separately. |

Run the existing baseline checks in their respective checkouts. The [scheduler tests](../../apps/larp/src/mods/host/game_events/tests.rs) use isolated processes. The [storage fixtures](../../crates/larp-hle/src/modules/xgamesave/slot_trace.rs) exercise tracing on and off. The in-game comparisons remain future work.

```powershell
# Six VODKA
python -I -B scripts/test_mod_host.py
cargo test --locked -p vodka-mod-api
cargo test --locked -p larp-game --lib hooks::tests
cargo test --locked -p larp --bin vodka -- mods::host:: weather::
cargo test --locked -p larp-hle --lib -- modules::xgamesave:: modules::xasync:: modules::lifecycle::

# Six Mods
cargo test --locked -p six-core -p six-sdk --lib
```
