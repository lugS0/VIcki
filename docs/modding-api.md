# VIcki Modding API

Use this guide to build a native plugin that uses host services, replaces assets or registers new prop models. VIcki discovers **versioned exports on your DLL or ASI**. A standalone provider needs neither VIckiMOD Core nor a launcher installation recipe.

**Status** — Experimental v1 interfaces on the Windows x64 runtime, targeting game build `1.0.2.1`. A native Linux launcher still installs Windows game plugins. The `v1` suffix describes an individual binary contract (ABI) independently of the launcher, the game and the mod release version. Restart after adding, changing or removing a plugin.

Rebuild plugins for VIcki using the exact `vicki_*` exports below. C and C++ plugins should use the [VIcki header](examples/vicki_mod_api.h) and its `VICKI_ENABLE_*` switches. Rust plugins can use the [vicki-mod-api crate](../crates/vicki-mod-api). The loader does not look up earlier export names.

## Choose an interface

| I want to… | Interface | Example or reference |
| --- | --- | --- |
| Log messages, store settings or receive startup and shutdown events | [`vicki_plugin_init_v1`](mod-host.md) | [C and C++](examples/host_plugin.c) and [Rust](examples/host_plugin.rs) |
| Expose configurable options in the launcher's Mod options tab | [`.vickopt` or `.options.json` schema v1](mod-options.md) | `vicki_mod_api::mod_options_json!` / `VICKI_MOD_OPTIONS_JSON` |
| Change an existing label | `vicki_text_v1` | [C example](examples/text_provider.c) and [translation rules](asset-mods.md#plain-text-labels) |
| Register a new plain label | `vicki_labels_v1` | [Additive labels](asset-mods.md#additive-labels) |
| Replace bytes in a texture pool | `vicki_texture_ranges_v1` | [Rust example](examples/texture_provider.rs) and [pool rules](texture-mods.md) |
| Supply a replacement model or prop | `vicki_assets_v1`, optional `vicki_asset_key64_v1` | [RSC8 and stream identities](asset-mods.md#streamed-resources) |
| Register new physical prop models | `vicki_native_assets_v1`, `vicki_native_asset_status_v1` | [Native prop registration and C declarations](native-streaming.md) |
| Edit an existing decoded archive request | `vicki_assets_v1` | [Decoded blocks](asset-mods.md#decoded-blocks) |
| Supply named metadata | `vicki_loose_v1` | [PSIN and path rules](asset-mods.md#named-metadata-files) |
| Poll the latest completed update and its freshness | [`game_state` at ready](mod-host.md#polling-game-state) | [C header](examples/vicki_mod_api.h) and [Rust SDK](../crates/vicki-mod-api/src/lib.rs) |
| Observe completed game updates | [`game_events` at ready](mod-host.md#game-updates) | [C and C++](examples/tick_plugin.c) and [Rust](examples/tick_plugin.rs) |
| Save plugin state with the game | [Experimental mod_saves v1](mod-saves.md) | [Host service](mod-host.md) and [C header](examples/vicki_mod_api.h) |
| Track loads, writes and container deletions | [Experimental save events](#experimental-save-events) | [Ordering and validation](development/game-events.md) |
| Use the VIckiMOD Core clock snapshot, player state, wallets or interior ownership | [VIckiMOD SDK and VIckiMOD Core](https://github.com/lugS0/VIckiMOD/blob/main/crates/vickimod-sdk/src/abi.rs) | Separate optional dependency with its own ABI |
| Declare downloads or prepare data for installation | [Launcher package format](mod-manifest.md) | Reviewed VIckiMOD recipes only for managed installation |

Registration requires `VICKI_NATIVE_ASSETS=1`. RAGE streams the model
and handles rendering and collision for its instances. The gameplay plugin
manages creation, interactions and cleanup. The [Workshop example](https://github.com/lugS0/VIckiMOD/tree/main/examples/vickimod-workshop)
combines a VIcki provider with VIckiMOD Core's experimental entity service.

For gameplay features, start with the [VIckiMOD SDK guide](https://github.com/lugS0/VIckiMOD/blob/main/docs/sdk-getting-started.md)
and [support matrix](https://github.com/lugS0/VIckiMOD/blob/main/docs/sdk-readiness.md).
Live entity and payment tests require a separate validation build and
copied profile. See [Playground and the MCP bridge](playground-mcp.md).

## Build a first provider

This synthetic example replaces `Workshop` with `Example garage` for one exact label. It exercises the real loader without starting the game. The made-up label key has no intended in-game effect.

1. Open an **x64 Developer PowerShell for Visual Studio** at the repository root. Install the [Windows build prerequisites](building.md) for the runtime test.
2. Inspect [the header](examples/vicki_mod_api.h) and [the sample](examples/text_provider.c). Define only the provider switches you need before including the header. This example uses `VICKI_ENABLE_TEXT`.
3. Build the sample outside your live mods folder and run the matching test.

```powershell
New-Item -ItemType Directory -Force target/mod-api-check | Out-Null
cl /nologo /W4 /WX /std:c17 /LD /TC docs/examples/text_provider.c /Fo:target/mod-api-check/text.obj /Fe:target/mod-api-check/text.dll
if ($LASTEXITCODE) { throw 'Provider compilation failed' }
$env:VICKI_TEST_ASSET_DLL = (Resolve-Path target/mod-api-check/text.dll).Path
$env:VICKI_TEST_LABEL_COUNT = '1'
$env:VICKI_TEST_TEXT_CASES = (Resolve-Path docs/examples/text_provider.tsv).Path
cargo test --locked -p larp --bin vicki local_text_provider -- --ignored --nocapture
```

The test loads the named DLL with your user permissions. Use only a trusted build. Expect one callback and **three verified results**. The [test cases](examples/text_provider.tsv) cover a match, different original text and a different hash. For C++ replace `/std:c17 /LD /TC` with `/std:c++17 /LD /TP` in the compiler options. `dumpbin /exports target/mod-api-check/text.dll` should list exactly `vicki_text_v1` for this example.

For a real plugin, supply a verified key and original wording for each intended translation. Test in a disposable runtime with a backup of your saves. Put the DLL directly under `mods/` beside `vicki.exe`, enable **Native mods** and restart. Confirm that a targeted label changes and a nearby control stays unchanged. Then disable the plugin and restart to verify the original behavior. [Loading diagnostics](modding.md#diagnose-loading) explain where to look when nothing changes.

## Experimental save events

Set `VICKI_EXPERIMENTAL_SAVE_EVENTS=1` before starting the runtime to test these read-only notifications. They default to off. The separate `VICKI_TRACE_SAVE_SLOTS` logging switch works independently. Check the [game event service](mod-host.md#game-updates) at `READY` and request only supported bits. Leave unrelated plugin features running if the service or a required bit is missing.

The [C and C++ sample](examples/save_events.c) subscribes to all three event kinds and logs loads, writes and deletions separately. Load inference needs a clock source from VIckiMOD Core or VIcki’s weather hooks. Without one, expect unknown load identity even when writes are observable.

Check `event->size` before reading the borrowed payload. Dispatch on `kind` first, then inspect `slot_state`. The table uses the Rust names. Add the `VICKI_` prefix in C and C++.

| Kind | State | Meaning |
| --- | --- | --- |
| `LOAD_OBSERVED` | `SLOT_UNKNOWN` | Clear any cached load identity. Scope and all eight slot bytes are zero. |
| `LOAD_OBSERVED` | `SLOT_INFERRED` | A read pattern matched a clock load. The game can still reject that load. |
| `SAVE_COMMITTED` | `SLOT_COMMITTED` | A successful update wrote nonempty game data to this destination. Loading A and saving to B produces a commit for B. |
| `SAVE_DELETED` (16) | `SLOT_DELETED` (4) | The provider removed an existing save container. The slot and scope identify the removed container. |
| `SAVE_DELETED` (16) | `SLOT_UNKNOWN` (0) | History overflowed. Stop relying on earlier slot associations. No deletion can be inferred from this signal. |

Load subscriptions receive an initial snapshot and changes. Commit and deletion subscriptions receive new mutations only. Process notifications in order before the tick. One update can deliver unknown and inferred states with the same `sequence`. The load `generation` starts at one and changes even on a same-slot reload. Commits carry the load revision at the write. Several writes can share a revision.

An identified slot is eight ASCII bytes such as `SARC0000` without a terminator. Compare it together with `scope`, a provider label valid only within this process. Never use the label as a persistent profile ID or select a mod save file from an inference. The verified `SLOT` capability stays unavailable and ticks retain zero slot fields. Keep callbacks brief and avoid disk access. Delivery is best effort. Deleting the inferred source sends an unknown load first. Deleting another slot leaves the inferred source unchanged within the same scope. A busy producer can defer observations past a tick. The last 32 changes are retained and an overrun can drop commits without a callback. See the [ordering, recovery and validation rules](development/game-events.md#experimental-save-event-delivery).

## Runtime contract

1. **Discovery.** The [loader](../apps/larp/src/mods.rs) considers `LARP_MODS_DIR` first, then the default `mods` directory. It sorts files within each folder. A validation launch with `VICKI_VALIDATION_MODS_DIR` scans only the specified folder. The first occurrence of a filename wins, ignoring ASCII case, even when that file fails to load. A successfully loaded ViceHook can take over adjacent ASIs. Only modules directly loaded by VIcki participate in export discovery. Use a unique filename and keep unrelated DLL dependencies out of the scan folders.
2. **Registration.** VIcki looks up exact export names. Optional [host initialization](mod-host.md) runs first. A missing init export leaves provider discovery unchanged. Returning false skips the module’s providers. The [runtime](../apps/larp/src/run.rs) prepares asset, metadata and text catalogs before the game starts. Texture providers are queried on each eligible pool open. Modules remain loaded until process exit. Use [game updates](mod-host.md#game-updates) to receive ticks. Unload and hot reload remain outside this contract.
3. **Emission.** Call the supplied function synchronously on the calling thread with the original context. Supply readable bytes until it returns. Stop on a false result and return false. Return true only for a complete contribution. The host validates the batch. A successful emission alone never guarantees a match in the game.
4. **Lifetime.** The initialization table and its context remain valid for the process. Provider calls have shorter lifetimes. Never retain provider input pointers, emit callbacks, contexts, source handles or output buffers. The host copies offered bytes. A stream resolver is the exception in the other direction — the host keeps your function pointer. Keep its backing state valid and thread safe for the process lifetime. Keep accepted loose files unchanged. Avoid blocking operations or recursive game calls on the loading path.
5. **Compatibility.** Verify the stock identity and expected original content. Decline unknown data and tolerate other providers. Keep exceptions and Rust panics inside your module. Native code runs in the game process with full user permissions. There is no sandbox or recovery guarantee after an invalid pointer or a crash.

The [C/C++ header](examples/vicki_mod_api.h) gives the full declarations. Use C linkage, `WINAPI`, C `bool`, byte counts in `size_t` and fixed-width integers. In Rust use `extern "system"`, `usize` for sizes and exact unmangled names as in the [texture sample](examples/texture_provider.rs). Use the supplied lengths for spans. Do not assume a trailing zero.

| Header switch | Accepted data and limits | How to confirm use |
| --- | --- | --- |
| `VICKI_ENABLE_HOST` | [Host v1](mod-host.md) and optional service tables | Look for `sample ready` with the example plugin. |
| `VICKI_ENABLE_TEXT` | Nonzero key and two plain UTF-8 spans, each 1–4,096 bytes. Up to 32,768 distinct pairs and 8 MiB total. A conflicting replacement rejects the later batch. | `plain text override matched` |
| `VICKI_ENABLE_TEXTURE_RANGES` | Absolute, non-overlapping, fixed-length spans in an existing `.ttpf`. Up to 8,192 ranges and 64 MiB per open across providers. Never close the borrowed stock handle. | `texture ranges active` |
| `VICKI_ENABLE_ASSETS` | Up to 4,096 stream keys and 8,192 decoded blocks. Changes to decoded blocks must match the original bytes and length, with a 64 MiB replacement budget. Earlier conflicting offers win. | `loose resource registered` for a stream. Test a decoded edit and unchanged control separately. |
| `VICKI_ENABLE_ASSET_KEY64` with `VICKI_ENABLE_ASSETS` | Return the alternate 64-bit stem hash, or zero. A stream resolver returns zero for stock or writes a matching local ASCII path of up to 250 bytes within capacity and returns its length without a terminator. | Check stock and alternate identities against the [stream contract](asset-mods.md#streamed-resources). |
| `VICKI_ENABLE_LOOSE` | Up to 256 named archive and `.zmt` offers, 250 ASCII bytes per span, PSIN file up to 64 MiB. Ambiguous duplicate names stay stock. | `loose metadata opened` |

## Where to extend a mod

[VIckiMOD Vehicles](https://github.com/lugS0/VIckiMOD/blob/main/plugins/vickimod-vehicles/src/assets/provider.rs) implements multiple exports. Its [texture provider](https://github.com/lugS0/VIckiMOD/blob/main/plugins/vickimod-vehicles/src/textures.rs) consumes prepared data. Conversion tools and the launcher's approval flow run separately from the runtime callbacks.

For gameplay plugins built on VIckiMOD Core, match `VICKIMOD_CORE_ABI_VERSION` in the SDK for the installed Core. Check the table version before using `VickiModCoreApiV1`. The `PluginVTableV1` callbacks for ticks, save-slot changes and shutdown belong to that SDK. A VIcki-only provider cannot assume they exist. Keep game-specific rules in the plugin or its shared library.

For distribution, manual native loading works independently of the signed VIckiMOD catalog. The launcher limits managed installs to reviewed components, publishers and actions. Adding a manifest does not register an arbitrary installer. See [the API proposals](modding-api-proposals.md) for proposed game services and future packaging support.

### Implementation and regression tests

- [Texture ranges](../crates/larp-hle/src/modules/dstorage/texture_mods.rs) and [decoded blocks](../crates/larp-hle/src/modules/dstorage/asset_mods.rs)
- [Streams and block collection](../apps/larp/src/mods/assets.rs), [named metadata](../apps/larp/src/mods/loose.rs) and [plain labels](../apps/larp/src/mods/text.rs)

```powershell
cargo test --locked -p larp --bin vicki mods::
cargo test --locked -p larp-hle --lib dstorage::texture_mods
cargo test --locked -p larp-hle --lib dstorage::asset_mods
```

These checks exercise provider contracts. Verify actual rendering, streaming transitions and gameplay separately on the supported game build.
