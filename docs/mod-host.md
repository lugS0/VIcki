# VIcki host services v1

A native plugin can ask the runtime for logging, paths, settings, lifecycle events and [game updates](#game-updates). This experimental Windows x64 interface is independent of VIckiMOD Core and works alongside the [asset providers](modding-api.md). Only plugins that VIcki loads directly receive a host table. A Linux launcher still runs Windows plugins through the Windows runtime.

## Try the examples

Open an x64 Developer PowerShell for Visual Studio at the repository root with Python 3 and the [runtime build tools](building.md) available. Run the following command.

```powershell
python -I -B scripts/test_mod_host.py
```

The [test script](../scripts/test_mod_host.py) builds the [C example](examples/host_plugin.c) as C17 and C++17 and the [Rust example](examples/host_plugin.rs) as a DLL. It loads them through the runtime loader in a test process with a temporary data directory. No game files or live installation are needed.

Each sample reads an optional `enabled` boolean, defaults to true and logs `sample initialized`, `sample ready` and `sample shutdown` once each. The tests also verify that only the enabled copy of a combined plugin contributes its text provider and that a provider with no host export still passes three label checks.

The script also builds [tick_plugin.c](examples/tick_plugin.c) as C and C++ and [tick_plugin.rs](examples/tick_plugin.rs) as Rust. It sends three synthetic updates through the runtime wrapper. Each plugin logs `tick sample 1` and `tick sample 2`, then unsubscribes. A separate process checks that each plugin reports `tick sample unavailable` when the service is absent.

## Opt in

For C or C++, define `VICKI_ENABLE_HOST` before including [vicki_mod_api.h](examples/vicki_mod_api.h). Use the exact export with C linkage, Windows calling convention and C `bool`.

```c
VICKI_EXPORT bool WINAPI vicki_plugin_init_v1(const VickiHostV1 *host);
```

For Rust, build a `cdylib` with the [vicki-mod-api crate](../crates/vicki-mod-api) as a local path dependency. Use `extern "system"` and `#[unsafe(no_mangle)]`. The SDK has no runtime dependencies. Its `Host::from_raw`, `paths()`, `settings()`, `lifecycle()`, `game_events()` and `game_state()` helpers validate the table prefixes.

1. Windows loads the DLL or ASI. Keep `DllMain` minimal. VIcki calls the optional export after `LoadLibraryW` returns and before discovering providers.
2. Check the host prefix, request needed services, initialize state and subscribe. Log the reason before declining when possible. Return true to continue. False discards subscriptions and skips all providers from that module. The DLL stays resident and any side effects from loading or initialization remain.
3. Without this export VIcki performs normal provider discovery. If your provider depends on initialization, check its initialized flag before offering content.

Native plugins run with the player's permissions. Keep exceptions and panics inside your module. Invalid pointers can crash the process. Use a unique, stable filename and restart after changing plugins. There is no hot unload.

## Call the host

The host owns the immutable tables and the opaque per-plugin context for the process lifetime. Keep them together and pass the original context to every service. You can call services from any thread. Pass valid, aligned and non-overlapping buffers that remain live throughout each call. The host borrows input spans only for the call. Provider emission callbacks have [separate lifetime rules](modding-api.md#runtime-contract).

- Every table starts with two unsigned 32-bit fields, byte size and ABI major. Require major 1 and enough bytes for every field you use. Later versions may append fields. Ignore extra bytes.
- Call `query` with an exact, case-sensitive ASCII name, its byte length, major 1, the minimum table size and a writable pointer for the result. A failed query clears the pointer. Check the returned prefix too. Fall back if an optional service is unavailable.
- For either `get`, pass a null buffer, zero capacity and a writable `size_t` to obtain the required length. Expect `BUFFER_TOO_SMALL` for a nonempty value. Allocate that many bytes and retry. A setting can change between calls. Short buffers receive no partial result. All spans are UTF-8 with byte lengths and no implicit trailing zero.

| Code | Rust name (add `VICKI_` in C) | Meaning |
| --- | --- | --- |
| 0 | `OK` | Success |
| 1 | `UNAVAILABLE` | Unknown service, missing setting, expired event or unknown subscription |
| 2 | `INCOMPATIBLE` | Wrong ABI major, short table or unsupported settings schema |
| 3 | `INVALID` | Invalid argument, encoding or value |
| 4 | `BUFFER_TOO_SMALL` | Use the returned required byte count |
| 5 | `IO_ERROR` | Unavailable storage, damaged file, path or internal failure |
| 6 | `LIMIT` | Length, logging rate, storage or subscription limit reached |

### Logging

Use `host->log_utf8` or Rust's `host.log`. Levels are info (1), warning (2) and error (3). Messages must contain 1–4,096 UTF-8 bytes without control characters. The runtime tags each message with the plugin identity and accepts 32 per plugin per one-second window. Log filters still apply. Omit personal paths, secrets and save data. The host does not redact supplied text.

### Paths and settings

Query `paths` for `PATH_PACKAGE` (1), the directory containing the loaded module, or `PATH_DATA` (2), the writable plugin directory. Treat the package directory as read-only. Asking for the data path creates it if needed, even on a length query.

For `Example.dll`, the `settings` service uses `<runtime data>/mod-plugins/plugin-example.dll/settings.json`. The runtime supplies the data root through its normal configuration, including `LARP_DATA_DIR`. The identity uses the ASCII-lowercased filename including extension. Unusual or long names use a hash. Renaming a plugin can change its settings location. Native code can still access other directories with the player’s permissions.

```json
{
  "schema": 1,
  "values": { "enabled": true, "label": "Garage", "opacity": 0.75 }
}
```

Call `get` with a case-sensitive key of 1–64 ASCII letters, digits, underscores or hyphens. Reading a missing key returns `UNAVAILABLE` and creates nothing. Use your default for that case. Report a damaged file separately.

Call `set` with the key and one JSON scalar (including quotes for a string) or a flat array of JSON scalars (for multi-select options). Nested arrays and objects are rejected. The limit is 4,096 bytes per value and 64 KiB for the document. The host serializes edits within the process, preserves other settings and unknown top-level fields and replaces the file atomically. Duplicate keys, unsupported schemas, malformed documents and linked targets block writes. Avoid external edits while running and keep disk access off time-critical paths.

### Lifecycle

Query `lifecycle` and subscribe with a nonzero event mask, callback, user pointer and writable 64-bit token. Combine flags with bitwise OR. Each callback receives a single event. Up to 32 subscriptions can be registered per plugin.

| Event | Timing |
| --- | --- |
| `READY` (1) | Once on the startup thread after provider preparation, before the title main thread starts. Game state may still be unavailable. |
| `SHUTDOWN` (2) | Best effort on a worker thread during orderly exit, in reverse plugin order. Startup failure can trigger it without ready. |

Each plugin's listeners are copied before dispatch. You may unsubscribe from a callback using the original context and token. This affects future snapshots only. An already queued callback can still run. Keep callback code and user data thread-safe and valid until process exit. An event already delivered cannot be requested again.

Keep callbacks brief. Save changes as they happen. Exit waits up to 250 ms for all shutdown listeners combined and can end sooner under the title's suspend deadline. A stalled listener may prevent later callbacks. A crash or forced exit may skip shutdown entirely. Avoid game calls in either event.

### Game updates

Use the optional `game_events` service to observe completed game updates. For example, a mod can sample its own counters once per update without installing a hook. The callback runs synchronously on the title's update thread after the original update and its Reflex markers finish. It does not depend on a Reflex-capable GPU. Loading screens can produce no ticks. A tick alone tells you nothing about pause state, elapsed simulation time, a loaded player or permission to call game natives.

1. In `vicki_plugin_init_v1`, subscribe to `READY` through `lifecycle`. Keep the original host table for the callback.
2. **At ready**, query `game_events` major 1, or call Rust's `Host::game_events()`. A query during initialization is too early. Older hosts, unsupported game builds and failed update hook placement return `UNAVAILABLE`. Keep unrelated providers working in that case.
3. Check the service prefix and `capabilities`. Subscribe with `VICKI_TICK` in C or `TICK` in Rust. Pass the host context, callback, user state and a writable 64-bit token. Store the token only on `OK`. Pass it back to the same plugin and service to unsubscribe.
4. In the callback, check the event size and kind. Copy only the values you need before returning. Never retain the event pointer. Use the [C/C++](examples/tick_plugin.c) or [Rust](examples/tick_plugin.rs) sample as a starting point.

Each update has one `sequence` shared by all listeners. It starts at 1 on the first observed outer update following subscription or a successful `game_state` query. A later subscriber joins the existing sequence. Nested calls produce no additional events. Unexpected changes of update thread stop delivery for the session. The `SLOT` bit is reserved until the game can [confirm the active save](development/game-events.md#when-a-save-slot-is-trustworthy). Slot-related fields on ticks stay zero and requests for `SLOT`, even combined with `TICK`, return `UNAVAILABLE`. Unknown bits and empty masks return `INVALID`. See [experimental save events](modding-api.md#experimental-save-events) for separate opt-in load observations, write destinations and container deletions.

The host accepts 32 game subscriptions per plugin and 64 total. It returns `LIMIT` when full. It invokes listeners in plugin load order, then subscription order. Edits during a callback affect the next update. Unsubscribing never revokes a callback already in the snapshot. Keep code and user data thread-safe and valid until exit. All ready callbacks finish before the first tick. If subscribing later from another thread, a callback may run before `subscribe` returns. Initialize user state first, then publish the token separately with synchronization after success.

Avoid file access, blocking waits and per-frame logging. A slow callback delays the game. The host warns once per plugin for a callback taking at least 2 ms. It cannot interrupt native code. Closing stops new callbacks. The shutdown worker can skip a plugin still executing a tick after 50 ms or when the shared exit budget expires.

VIckiMOD Core continues to supply its own clock snapshots, save handling and gameplay services. See the [scheduling design](development/game-events.md) for the migration plan.

## Polling game state

At ready, query `game_state` major 1 or use Rust's `Host::game_state()`.
This opts the session into the same update sequence as `game_events`
without consuming a subscription. The host publishes once per completed
outer update before callbacks. A reader on any thread can poll the table
with the original plugin context. The C header defines `VickiGameStateV1`
and `VickiGameStateSnapshotV1`.

Pass an aligned output and its capacity in bytes. Check the result before
reading fields. A short output returns `BUFFER_TOO_SMALL`. The host returns
`UNAVAILABLE` before the first observed update, during a publication race
or after closing. Poll again later instead of spinning.

| Field | Meaning |
| --- | --- |
| `sequence` | Matches the tick callback for the completed update. Readers can see the same sequence multiple times. |
| `age_ms` | Monotonic elapsed time since publication. Only trust a recent sample when `STATE_FRESH` (bit 0) is set. The flag clears at two seconds. |
| `interval_us` | Real time between successive observed updates. `STATE_INTERVAL` (bit 1) is clear on the first sample, after a gap of at least two seconds or when stale. |

A recent tick cannot establish player readiness, pause state, simulation
time or slot identity. Obtain actor and vehicle data separately from a
gameplay provider such as VIckiMOD Core and respect its own validity flags.
