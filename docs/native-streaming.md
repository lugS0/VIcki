# Native asset registration v1

A directly loaded Windows x64 plugin can register multiple new RAGE prop
models. Each model has its own drawable and map types store entry. RAGE
streams the resources, renders entities and handles collision. Existing
[replacement providers](asset-mods.md) keep their own interface.

This experimental API supports the verified 1.0.2.1 adapter and decoded
RSC8 prop pairs. It currently excludes vehicles, standalone texture
dictionaries, maps with multiple archetypes and hot reload. Registration
makes a model available. A gameplay plugin still needs to request the
model, create the entity and manage interactions and entity lifetime.

## Install a provider

Enable native mods and set `VICKI_NATIVE_ASSETS=1` in the runtime process
environment. Without that flag the host skips the new providers. Only use
trusted local plugins and files. The plugin supplies its own pins, so they
detect unexpected file changes but do not authenticate the publisher.

~~~text
mods/
  garage.asi
  garage/
    native/
      garage_case.zdr
      garage_case.ztyp
      garage_toolbox.zdr
      garage_toolbox.ztyp
~~~

The host uses the absolute parent directory of the loaded plugin. Name
each model `<plugin_stem>_<local>`. Use lowercase ASCII identifiers starting
with a letter. Digits and single internal underscores are allowed. The
entire name fits in 63 bytes. Paths must be ASCII and at most 250 bytes.
Avoid hard links, symlinks and junctions. Each file is at most 32 MiB.
The host keeps verified files open for reading until exit.

## Declare a batch

Use [vicki_mod_api::native_assets](../crates/vicki-mod-api/src/native_assets.rs).
The optional export runs once on startup. Emit at most eight assets per
plugin and 32 assets total. Return false to decline the batch. Never retain
the host context, the sink or a pointer to a descriptor across the call.
Never unwind across the boundary.

~~~rust
use core::ffi::c_void;
use vicki_mod_api::native_assets::{AssetV1, Emit};

// Replace the example byte arrays with SHA-256 digests from a trusted build.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vicki_native_assets_v1(ctx: *mut c_void, emit: Emit) -> bool {
    for (name, dr, typ) in [
        ("garage_case", [1; 32], [2; 32]),
        ("garage_toolbox", [3; 32], [4; 32]),
    ] {
        let Some(row) = AssetV1::new("garage", name, dr, typ) else { return false };
        if !unsafe { emit(ctx, &row) } { return false }
    }
    true
}
~~~

For C callers the ABI uses the Windows x64 calling convention and
one-byte booleans. The descriptor is 152 bytes. Zero-fill unused name
bytes. Hash the lowercase ASCII name without its extension or terminator.

~~~c
#include <stdint.h>
#include <stdbool.h>
typedef struct {
    uint32_t size, version;             // 152, 1
    uint64_t model;                     // MurmurHash3 x64 128 low word, seed 0
    uint32_t short_key, name_len;       // Jenkins one-at-a-time, byte count
    uint8_t name[64], drawable[32], archetype[32];
} AssetV1;
typedef bool (*Emit)(void *, const AssetV1 *);
__declspec(dllexport) bool vicki_native_assets_v1(void *, Emit);
typedef uint32_t (*Status)(uint64_t);
~~~

## Observe registration

Resolve `vicki_native_asset_status_v1` from the process executable and
pass the model key. Older builds may omit the symbol. Poll on later
updates with a bounded deadline. Blocking the update thread prevents
registration. If updates stop, consumers need their own timeout.

| Value | State | Meaning |
| --- | --- | --- |
| 0 | Unavailable | Missing declaration, disabled provider or unsupported host |
| 1 | Verified | File and descriptor preflight passed |
| 2 | Requested | The title received a store request |
| 3 | Loaded | All stores for this provider have loaded |
| 4 | Rejected | Validation, registration or timeout failure |

The host checks both hashes, file headers, embedded identity, matching
GUIDs, physics dictionary, bounding box and sphere. The map types file
must expose exactly one base drawable archetype without extensions.
The game still validates native model availability. After loading, request
the model through the game, wait for it to stream, then verify the created
entity reports the same key. Keep status and spawn receipts separate.

Duplicate names or either hash, replacement-provider conflicts and occupied
game slots refuse a batch. Earlier accepted models keep their identity.
Status is per key, so a duplicate provider cannot infer ownership from
another provider's successful status. The host validates the whole batch
before submitting its first member. Game registrations cannot be rolled
back atomically. If a later submit fails, stop using that batch and restart.
Removing an entity does not unload its type store.

## Original Playground compatibility

The original Windows Playground path can still test a new drawable and its archetype under
the single name `vickimod_7u_crate`. The game owns the streaming slots, model,
entity and rendering. The host registers the pair. A separate Playground
plugin requests the model and manages the test entity. No stock model,
placeholder or overlay stands in for a missing resource.

This is an opt-in experiment for a copied save. Regular builds omit this
legacy path. [Asset providers](asset-mods.md) use the same `vicki_*` exports in both builds.
The probe does not accept arbitrary paths, model names or plugin-supplied
registration commands.

### Legacy setup

Build the Windows MSVC runtime with `playground-camera` and stage it as
`vicki-playground.exe` through the managed Playground workflow. Use the
matched, locally generated files from the trusted asset builder. Keep the
files out of source control and release packages.

~~~text
validation-7d/
  data/
  mods/vickimod/native/
    vickimod_7u_crate.zdr
    vickimod_7u_crate.ztyp
~~~

Pass three environment variables to the managed process before startup.

| Variable | Required value |
| --- | --- |
| `VICKI_PLAYGROUND_NATIVE_CRATE` | `1` |
| `VICKI_PLAYGROUND_CRATE_ZDR_SHA256` | Builder's 64 hexadecimal digits for the complete drawable |
| `VICKI_PLAYGROUND_CRATE_ZTYP_SHA256` | Builder's 64 hexadecimal digits for the complete archetype file |

The launcher must also supply `VICKIMOD_PLAYGROUND_AUTOMATION=1`,
`VICKIMOD_CORE_SAVE_PROFILE=7d` and a 32-hex-digit `VICKIMOD_PLAYGROUND_SESSION`.
`LARP_MODS_DIR` and `VICKI_VALIDATION_MODS_DIR` must agree on the absolute
profile mods directory. `LARP_DATA_DIR` and `VICKI_VALIDATION_DATA_DIR` must
point to the sibling data directory. Use ASCII file paths of at most 250
bytes. The host rejects reparse points from the profile root through the
resource files.

Digest pins detect changes in transit. They cannot establish whether the
builder or a resource's internal structures are trustworthy. Never derive
the expected pins from untrusted incoming files.

### Legacy registration checks

1. The executable image and streaming entry point match the supported
   adapter. Both files pass SHA-256, RSC8 header, segment size and graphics
   segment checks. Neither name hash conflicts with a provider. The files
   stay open with read sharing for the process lifetime.
2. On the title update thread, the host binds both loose files, checks
   their descriptors, verifies the final drawable and archetype module
   tables, and checks each module's active name key.
   The short key is `0x46c25808` and the long key is `0x0adce584514cfef0`.
3. Both lookups must miss before registration begins. Each lookup must
   still miss immediately before registering that file. Even an existing
   unloaded slot counts as a collision. Registration proceeds drawable
   first, then archetype. Each returned global index must match a fresh
   lookup in its own module.
4. Only a verified new MapTypesStore slot receives the game's permanent
   load request. The host requires a fresh insertion receipt and checks
   the loaded state asynchronously on the
   update thread. It never rewrites a stock resource handle.

There is no transactional rollback for a partially registered pair. On
failure the host stops, retains any registered resources until process exit
and does not replay the operation. Close Playground normally before
replacing files or retrying. Omit the opt-in on the next start to disable
the experiment.

## Reading the result

Look for `mods: native crate` in the runtime log. The Windows host also
exports the read-only C function `uint32_t vicki_playground_native_crate_v1(void)`.

| Value | Meaning |
| --- | --- |
| 0 | Inactive, unsupported build or streaming adapter unavailable |
| 1 | Pair pinned, awaiting a ready title update |
| 2 | Both slots verified and MapTypesStore requested |
| 3 | The game reports the MapTypesStore entry loaded |
| 4 | Preflight failed, registration stopped or the update budget expired |

Readiness and load polls run every ten observed updates from update 60
through 2400. They require an active game event subscription. The first
poll beyond that budget stops pending work.

At state 3, verify model availability and request the exact model in the
game. Confirm that a created entity reports the expected model, inspect its
appearance and collision separately, then verify cleanup. A loaded store
alone cannot establish any of those outcomes.

## Offline checks

~~~powershell
cargo test --locked --offline -p larp --bin vicki --features playground-camera mods::assets
~~~

The tests cover digest mismatch, an occupied slot in either module, order
of registration, invalid output and missing readback. They use simulated
slot lookups. Native loading and object behavior require a managed session.

The implementation cross-checks the game's streaming collection and
MapTypesStore behavior with the VISE `vise-vfs` reference by leTiLav0 (MIT).
