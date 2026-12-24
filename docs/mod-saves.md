# Saving mod state with the game

The experimental `mod_saves` v1 service lets a directly loaded plugin keep
gameplay state in memory between game saves. The host stores one snapshot
per participating plugin with each new version of a game slot. Preferences
still belong in the separate [settings service](mod-host.md).

## Opt in for validation

Use a copy of your data and back up your saves before testing. Set both
`VICKI_EXPERIMENTAL_SAVE_EVENTS=1` and `VICKI_MOD_SAVES=1` before starting
the launcher. The launcher reads `VICKI_VALIDATION_DATA_DIR` and
`VICKI_VALIDATION_MODS_DIR` for Play. Use separate existing absolute
directories, with the mods directory outside the installation and game.
The validation mods directory replaces both normal scan locations.
Update older validation shortcuts to use the `VICKI_` prefix for both
folder overrides. Play stops if a legacy folder override is present
without its replacement, so a test cannot silently use your regular profile.
The launcher’s save and mod management pages still target the normal installation.
Close any existing launcher first.

Use **Mods → Block incomplete mod saves** to reject a gameplay save when a
registered participant fails. The default lets the game save and records
a failure for that participant. Other participants can still restore.
**Show mod save warnings** defaults on. The launcher reports issues after
play. Check runtime logs for `VICKI_MOD_SAVE_WARNING` and
`VICKI_MOD_SAVE_BLOCKED`. For a direct runtime launch use
`VICKI_STRICT_MOD_SAVES=1` to enable blocking. A plugin that failed to load
or register cannot veto a save. Overwriting a slot without a participant
drops that participant's previous data. Avoid switching mod sets mid-test.

## Plugin contract

Use [Rust](../crates/vicki-mod-api/src/lib.rs) or the
[C header](examples/vicki_mod_api.h). The following calls use the original
host context. Each namespace derives from the loaded plugin filename.
Renaming the plugin changes its identity. Choose a unique, stable name.

1. At `READY`, query `mod_saves` version 1 with the size of
   `ModSavesV1` (24 bytes on x64). Call `register` once on that callback
   thread with a nonzero schema, a capture callback and a user pointer.
   Check the result. Up to 16 providers can register. Subscribe to
   [load, commit and delete events](modding-api.md#experimental-save-events).
   Pause stateful operations if either service is unavailable.
2. On an unknown load, suspend mutations. For an inferred load, queue
   `read(context, scope, slot, generation, receive, user)` on a worker.
   Use the eight slot bytes exactly as delivered and discard results if the
   world changed. The host pins the private data read alongside those game
   bytes, even if another save overwrites the slot before restore. The
   association remains an inference, so report uncertainty to the player.
3. A successful read calls the receiver once with borrowed bytes. Zero
   length means this plugin has no prior data. Validate and copy the bytes
   before returning true. Treat failed reads, incompatible schemas and
   invalid payloads as unavailable. Never fall back to an older save.
4. During a game save, the host passes the destination slot and a temporary
   byte sink to the capture callback. Serialize a consistent in-memory
   snapshot. Call the sink exactly once with 1 to 1,048,576 bytes and return
   true only if it succeeds. Return false if the state is uncertain.
   Slot labels are eight ASCII bytes without a terminator. Save As may
   target a different slot from the one loaded.
5. A commit notification confirms publication. Do not write another file.
   When the loaded slot is deleted, retain its live world in memory for
   a subsequent save. Discard it when another world loads or on exit.
   Reusing the same slot name cannot restore the removed version.

The host calls each provider on a dedicated thread. All share a 500 ms
budget per update. Keep callbacks short. Never wait for the game thread,
call game natives, touch disk, call back into save storage or retain the
sink or pointers. Protect snapshot state against concurrent gameplay.
A timed-out callback may still finish later. Its result is discarded.
Keep callback code and user data valid until process exit. Native crashes
and exceptions crossing the ABI cannot be isolated by these checks.

## Storage and failure behavior

Only a final nonempty write of `Save Game Data` to `SARC` plus four digits
requests fresh data. Header and display edits carry the existing image.
The game and private `vicki.mods` file share the staged version directory,
flush and publication by rename. The file is outside the game's blob list
and quota. It uses bounded, checksummed records and zero-length failure
markers. It is an internal format. Copy the complete game save directory
when backing up. Deletion removes the whole version through the existing
container deletion path. External files created by older mods remain
outside this API.

Strict capture failure rejects the update before publication. The previous
version stays readable. In permissive mode a failed participant cannot
silently restore its previous payload. An unreadable image disables restore.
Storage failures can still prevent an entire save. Cancelling a menu before
submission produces no snapshot. Cancelling a wait on an already accepted
asynchronous write does not cancel that write.
