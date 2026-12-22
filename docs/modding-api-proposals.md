# Proposed extensions to the Six VODKA Modding API

**Draft for discussion.** None of the new symbols, events or package fields below ship today. Use the [current API](modding-api.md) for production plugins. These proposals let one host implementation serve multiple mods while keeping gameplay decisions in each mod.

## 1. A versioned host interface

Start with diagnostics and configuration. Two independent plugins should be able to locate their own data, report a failure and read a setting without importing Six Core or relying on load order.

Proposed entry point, exported by an interested module, with a conceptual C layout for discussion.

```c
typedef struct {
    uint32_t size;
    uint32_t abi_version;
    void *context;
    int32_t (WINAPI *log_utf8)(void *context, uint32_t level,
                               const uint8_t *message, size_t bytes);
    int32_t (WINAPI *query)(void *context, const uint8_t *service,
                            size_t bytes, uint32_t major, uint32_t min_size,
                            const void **table);
} VodkaHostV1;

bool WINAPI vodka_plugin_init_v1(const VodkaHostV1 *host);
```

- Call once after direct module loading and before collecting provider offers, outside the OS loader lock. An absent export preserves today's provider path. A plugin that opts in and declines initialization should contribute no providers or event subscriptions. Report the reason once. Never unload native code behind live callbacks.
- Use C linkage, fixed-width status codes and a host-owned context per plugin. Tables begin with byte size and ABI major. Append optional fields only. Require a new major for a changed calling convention, field meaning or ownership rule. Validate size before reading a field.
- `query` resolves a case-sensitive ASCII service name and exact major. Return `0` on success, `1` for unavailable, `2` for incompatible size or version and `3` for invalid arguments. Clear a valid output pointer on failure. Keep successful tables immutable through shutdown. Do not pass language-owned strings, exceptions or allocators across the boundary.
- Allow logging and service queries from any thread. Copy UTF-8 messages immediately, cap them at 4 KiB and rate-limit per plugin. Prefix entries with the host-assigned identity. Exclude user paths, credentials and save contents from diagnostics by default.
- Ship a C header, Rust bindings and a mock host from the same contract. The mock should test a missing service, an older shorter table, a newer longer table, two plugins with distinct contexts, initialization failure and an unchanged v1 provider.

## 2. Shared services

The service names and behavior below are proposals. Advertise only services implemented for the current platform and game build.

| Proposed service | Contract and caller behavior | Acceptance check |
| --- | --- | --- |
| `paths` and `settings` | Resolve a plugin's read-only package root and writable data root. Accept relative keys under its namespace. Return the required UTF-8 byte count before copying to a caller buffer. Validate a versioned settings schema, retain unknown fields and atomically replace only a validated edit. | Reject traversal, linked targets and a second plugin's namespace. A failed migration leaves the old file intact. |
| `lifecycle` | Subscribe by event and receive a revocable token. Deliver ready, tick, save-slot change and shutdown on one documented game thread. Queue subscription changes until the next dispatch. Never invoke plugins while holding registry locks. | Two plugins receive the same event sequence. A self-unsubscribe takes effect next dispatch. No tick occurs after shutdown. |
| `game_state` | Provide immutable frame snapshots with sequence, validity flags, game clock, player position and current vehicle. Refresh once per tick. Return unavailable while loading or on unsupported builds. | Two readers see the same frame. Changing save slots invalidates stale state. Missing values never masquerade as zero coordinates. |
| `input` and `overlay` | Register namespaced actions with suggested bindings and accessible labels. Let the launcher resolve conflicts and persist overrides. Submit bounded draw commands for the current frame, including simple map markers and polygons. | Rebinding updates prompts. A closed overlay drops stale commands. Two plugins can share a key only after explicit resolution. |
| `assets` | Offer common label hashing, stock checks and resource validation. Return structured rejection reasons and the conflicting provider ID where known. Preserve v1 precedence and immutable reads. | A conflicting later batch is rejected without changing the earlier output. A mismatched game build leaves stock data untouched. |

Start with read-only game state. Define a separate proposal for any write operations, including allowed threads, affected saves and rollback behavior. Wallet balances, interior ownership and story policy should stay in Six Core or another optional service. Evaluate a Six Core adapter so current plugins can migrate incrementally without registering duplicate game callbacks.

## 3. A reusable launcher package contract

The current [manifest](mod-manifest.md) supports reviewed recipes. A general catalog would need these rules before opening managed installation to other publishers.

1. **Identity and trust.** Bind a stable publisher and plugin ID, semantic version, host ABI range, game builds, target platform, dependencies, conflicts and exact file hashes to a signed index. Show the publisher and required permissions. Require explicit trust for a new publisher. A valid signature alone cannot grant execution.
2. **Planning.** Resolve a single compatible version per ID. Detect cycles, unavailable versions and conflicting file ownership before downloads. Show required dependencies, optional features, new bytes and which existing plugins rely on shared files. A filter may hide rows but must never change approval.
3. **Preparation.** Prefer a registry of versioned operations, such as validating a local input, generating a catalog or converting approved assets. Specify inputs, output inventory, format and data version. Keep external downloads, local game access and native tool execution separately reviewable. Reject arbitrary shell commands and undeclared output paths.
4. **Updates and removal.** Revalidate cached bytes against the new signed hashes. Reuse generated data only with compatible inputs, format, build and verified output. Record per-plugin ownership and shared references. Refuse removal of an in-use dependency. Preserve modified files and settings. Roll back an interrupted transaction before publishing a new receipt.
5. **Offline test.** Install two synthetic plugins sharing a dependency. Update one ZIP, cancel and retry, disable one plugin, remove the other and then reinstall it offline. Verify unchanged data, correct ownership, one shared copy and no unapproved execution on Windows and Linux.

## Suggested implementation order

First prove the host table with a small logging and settings example. Next migrate one real plugin using read-only lifecycle events and compare it against the existing Six Core path. Introduce reusable input and overlay services when two consumers agree on the same behavior. Prototype third-party packaging separately with test keys and no public distribution.

Keep compatibility tests for existing providers throughout. Native code still has the user's operating-system privileges. A service catalog and permission prompts can explain supported behavior, but cannot sandbox a DLL.
