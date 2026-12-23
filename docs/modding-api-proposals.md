# Proposed extensions to the Six VODKA Modding API

**Draft for discussion.** Use the [current API](modding-api.md) to check which services are implemented. The proposals below build on those services so multiple mods can share host features while each mod controls its own gameplay decisions.

## 1. Shared services

The [host v1 guide](mod-host.md) covers the implemented entry point, logging, paths, settings, ready and shutdown events and [game-thread ticks](mod-host.md#game-updates). The table below lists possible additions. Keep existing tables compatible by appending optional fields and checking sizes. Change the major version for incompatible ownership, meaning or calling conventions.

| Proposed service | Contract and caller behavior | Acceptance check |
| --- | --- | --- |
| [Verified active save slots](development/game-events.md#when-a-save-slot-is-trustworthy) | Keep `SLOT` reserved until the title confirms the active save. The [experimental events](modding-api.md#experimental-save-events) already distinguish inferred loads and committed destinations. | A confirmed transition reaches subscribers before their next tick. Stale loads cannot reactivate the previous slot. |
| [`game_state` extensions](mod-host.md#polling-game-state) | Polling v1 exposes sequence, elapsed time and freshness. Extend with optional game clock, player position and current vehicle. Refresh once per tick. Return unavailable while loading or on unsupported builds. | Two readers see the same frame. Changing save slots invalidates stale state. Missing values never masquerade as zero coordinates. |
| `input` and `overlay` | Register namespaced actions with suggested bindings and accessible labels. Let the launcher resolve conflicts and persist overrides. Submit bounded draw commands for the current frame, including simple map markers and polygons. | Rebinding updates prompts. A closed overlay drops stale commands. Two plugins can share a key only after explicit resolution. |
| `assets` | Offer common label hashing, stock checks and resource validation. Return structured rejection reasons and the conflicting provider ID where known. Preserve v1 precedence and immutable reads. | A conflicting later batch is rejected without changing the earlier output. A mismatched game build leaves stock data untouched. |

Keep the initial tick and state interfaces read-only. Define a separate proposal for any write operations, including allowed threads, affected saves and rollback behavior. Wallet balances, interior ownership and story policy should stay in Six Core or another optional service. Evaluate a Six Core adapter so current plugins can migrate incrementally without registering duplicate game callbacks.

## 2. A reusable launcher package contract

The current [manifest](mod-manifest.md) supports reviewed recipes. A general catalog would need these rules before opening managed installation to other publishers.

1. **Identity and trust.** Bind a stable publisher and plugin ID, semantic version, host ABI range, game builds, target platform, dependencies, conflicts and exact file hashes to a signed index. Show the publisher and required permissions. Require explicit trust for a new publisher. A valid signature alone cannot grant execution.
2. **Planning.** Resolve a single compatible version per ID. Detect cycles, unavailable versions and conflicting file ownership before downloads. Show required dependencies, optional features, new bytes and which existing plugins rely on shared files. A filter may hide rows but must never change approval.
3. **Preparation.** Prefer a registry of versioned operations, such as validating a local input, generating a catalog or converting approved assets. Specify inputs, output inventory, format and data version. Keep external downloads, local game access and native tool execution separately reviewable. Reject arbitrary shell commands and undeclared output paths.
4. **Updates and removal.** Revalidate cached bytes against the new signed hashes. Reuse generated data only with compatible inputs, format, build and verified output. Record per-plugin ownership and shared references. Refuse removal of an in-use dependency. Preserve modified files and settings. Roll back an interrupted transaction before publishing a new receipt.
5. **Offline test.** Install two synthetic plugins sharing a dependency. Update one ZIP, cancel and retry, disable one plugin, remove the other and then reinstall it offline. Verify unchanged data, correct ownership, one shared copy and no unapproved execution on Windows and Linux.

## Suggested implementation order

[Six Vehicles](https://github.com/lugS0/six-mods/blob/889639981754bbf70be3c0d73b1da452b7423b77/plugins/six-vehicles/src/host.rs) now uses host logging, settings and lifecycle events alongside its Six Core integration. Next, validate the [update-thread service](development/game-events.md) in the game with independent observers before migrating any Six Core callbacks. Introduce reusable input and overlay services when two consumers agree on the same behavior. Prototype third-party packaging separately with test keys and no public distribution.

Keep compatibility tests for existing providers throughout. Native code still has the user's operating-system privileges. A service catalog and permission prompts can explain supported behavior, but cannot sandbox a DLL.
