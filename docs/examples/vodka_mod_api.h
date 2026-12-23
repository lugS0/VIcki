/* Six VODKA native plugin API, v1. See ../modding-api.md.
 * Include from a Windows x64 DLL or ASI. Define only the exports you use.
 * Counts are bytes. Provider spans and emit callbacks are borrowed. See ../mod-host.md. */
#ifndef SIX_VODKA_MOD_API_H
#define SIX_VODKA_MOD_API_H

#if !defined(_WIN32) || !(defined(_M_X64) || defined(__x86_64__))
#error Six VODKA v1 providers require Windows x64
#endif

#include <windows.h>
#include <stddef.h>
#include <stdint.h>
#ifndef __cplusplus
#include <stdbool.h>
#endif

#ifdef __cplusplus
#define VODKA_EXPORT extern "C" __declspec(dllexport)
extern "C" {
#else
#define VODKA_EXPORT __declspec(dllexport)
#endif

/* Define VODKA_ENABLE_* before inclusion for the exports you implement.
 * Use bool, never the Windows BOOL type. */
#ifdef VODKA_ENABLE_HOST
#define VODKA_ABI_VERSION 1u
enum {
    VODKA_OK = 0, VODKA_UNAVAILABLE = 1, VODKA_INCOMPATIBLE = 2,
    VODKA_INVALID = 3, VODKA_BUFFER_TOO_SMALL = 4, VODKA_IO_ERROR = 5,
    VODKA_LIMIT = 6
};
enum { VODKA_PATH_PACKAGE = 1, VODKA_PATH_DATA = 2 };
enum { VODKA_READY = 1, VODKA_SHUTDOWN = 2 };
/* Game event kinds and capability bits. VODKA_SLOT stays reserved.
 * The three experimental kinds require VODKA_EXPERIMENTAL_SAVE_EVENTS=1. */
enum {
    VODKA_TICK = 1, VODKA_SLOT = 2,
    VODKA_LOAD_OBSERVED = 4, VODKA_SAVE_COMMITTED = 8, VODKA_SAVE_DELETED = 16
};
/* slot_state values. State 1 is reserved for a verified active slot. */
enum { VODKA_SLOT_UNKNOWN = 0, VODKA_SLOT_INFERRED = 2, VODKA_SLOT_COMMITTED = 3, VODKA_SLOT_DELETED = 4 };
enum { VODKA_LOG_INFO = 1, VODKA_LOG_WARN = 2, VODKA_LOG_ERROR = 3 };

/* Validate size in bytes and ABI major before using a table. The host owns
 * all tables and the plugin-specific context through shutdown. Pass that
 * context to every service call. Query "paths", "settings" or "lifecycle".
 * Query "game_events" or "game_state" from VODKA_READY when supported by the runtime. */
typedef struct {
    uint32_t size, abi_version;
    void *context;
    int32_t (WINAPI *log_utf8)(void *context, uint32_t level,
                               const uint8_t *message, size_t bytes);
    int32_t (WINAPI *query)(void *context, const uint8_t *service,
                            size_t bytes, uint32_t major, uint32_t min_size,
                            const void **table);
} VodkaHostV1;

/* Both get functions report required UTF-8 bytes and never append a NUL.
 * Pass NULL and zero capacity to get VODKA_BUFFER_TOO_SMALL and the size. */
typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *get)(void *context, uint32_t which, uint8_t *out,
                          size_t capacity, size_t *required);
} VodkaPathsV1;

typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *get)(void *context, const uint8_t *key, size_t key_len,
                          uint8_t *out, size_t capacity, size_t *required);
    int32_t (WINAPI *set)(void *context, const uint8_t *key, size_t key_len,
                          const uint8_t *json, size_t json_len);
} VodkaSettingsV1;

/* Keep callbacks and user data thread-safe and valid until process exit.
 * Unsubscribe affects future snapshots only. Shutdown is best effort on a
 * worker thread and can arrive without READY after startup failure. */
typedef void (WINAPI *VodkaEventCallback)(void *user, uint32_t event);
typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *subscribe)(void *context, uint32_t events,
                                VodkaEventCallback callback, void *user,
                                uint64_t *token);
    int32_t (WINAPI *unsubscribe)(void *context, uint64_t token);
} VodkaLifecycleV1;

/* Read the size prefix before accessing event fields. Sequence starts at 1
 * and is shared by all listeners for the same completed game update.
 * Experimental save events leave ticks unchanged. A load observation can
 * be unknown (scope and slot zero) or inferred. Never persist by inference.
 * A commit names the destination of a new successful game-data write.
 * SAVE_DELETED reports SLOT_DELETED for removal or SLOT_UNKNOWN for a history gap.
 * Generation is the load revision starting at 1. Scope is process-local.
 * A known slot contains eight ASCII bytes without a trailing NUL. */
typedef struct {
    uint32_t size, kind;
    uint64_t sequence, generation, scope;
    uint32_t slot_state, reserved;
    uint8_t slot[8];
} VodkaGameEventV1;

/* Poll the last completed outer update. Capacity is in bytes.
 * A fresh update alone does not establish that a player is loaded. */
enum { VODKA_STATE_FRESH = 1, VODKA_STATE_INTERVAL = 2 };
typedef struct {
    uint32_t size, flags;
    uint64_t sequence, age_ms, interval_us;
} VodkaGameStateSnapshotV1;
typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *read)(void *context, VodkaGameStateSnapshotV1 *out, uint32_t capacity);
} VodkaGameStateV1;

/* Keep update callbacks brief. The event is borrowed only for the call.
 * Callback and user data must be thread-safe and valid until process exit.
 * Use only advertised capability bits. Subscription changes apply on the
 * next update. Tokens belong to one service and plugin. Subscribe during
 * READY when possible. Once updates run, a callback can precede the return
 * from subscribe. Publish user state first and synchronize token access. */
typedef void (WINAPI *VodkaGameEventCallback)(void *user, const VodkaGameEventV1 *event);
typedef struct {
    uint32_t size, abi_version, capabilities, reserved;
    int32_t (WINAPI *subscribe)(void *context, uint32_t mask,
                                VodkaGameEventCallback callback, void *user,
                                uint64_t *token);
    int32_t (WINAPI *unsubscribe)(void *context, uint64_t token);
} VodkaGameEventsV1;

#ifdef __cplusplus
#define VODKA_CHECK_ABI(expr) static_assert(expr, #expr)
#else
#define VODKA_CHECK_ABI(expr) _Static_assert(expr, #expr)
#endif
VODKA_CHECK_ABI(VODKA_TICK == 1 && VODKA_SLOT == 2);
VODKA_CHECK_ABI(VODKA_LOAD_OBSERVED == 4 && VODKA_SAVE_COMMITTED == 8);
VODKA_CHECK_ABI(VODKA_SAVE_DELETED == 16 && VODKA_SLOT_DELETED == 4);
VODKA_CHECK_ABI(VODKA_SLOT_UNKNOWN == 0 && VODKA_SLOT_INFERRED == 2 && VODKA_SLOT_COMMITTED == 3);
VODKA_CHECK_ABI(sizeof(VodkaGameStateV1) == 16);
VODKA_CHECK_ABI(offsetof(VodkaGameStateV1, read) == 8);
VODKA_CHECK_ABI(sizeof(VodkaGameStateSnapshotV1) == 32);
VODKA_CHECK_ABI(offsetof(VodkaGameStateSnapshotV1, flags) == 4);
VODKA_CHECK_ABI(offsetof(VodkaGameStateSnapshotV1, sequence) == 8);
VODKA_CHECK_ABI(offsetof(VodkaGameStateSnapshotV1, age_ms) == 16);
VODKA_CHECK_ABI(offsetof(VodkaGameStateSnapshotV1, interval_us) == 24);
VODKA_CHECK_ABI(sizeof(VodkaGameEventsV1) == 32);
VODKA_CHECK_ABI(offsetof(VodkaGameEventsV1, size) == 0);
VODKA_CHECK_ABI(offsetof(VodkaGameEventsV1, abi_version) == 4);
VODKA_CHECK_ABI(offsetof(VodkaGameEventsV1, capabilities) == 8);
VODKA_CHECK_ABI(offsetof(VodkaGameEventsV1, reserved) == 12);
VODKA_CHECK_ABI(offsetof(VodkaGameEventsV1, subscribe) == 16);
VODKA_CHECK_ABI(offsetof(VodkaGameEventsV1, unsubscribe) == 24);
VODKA_CHECK_ABI(sizeof(VodkaGameEventV1) == 48);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, size) == 0);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, kind) == 4);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, sequence) == 8);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, generation) == 16);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, scope) == 24);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, slot_state) == 32);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, reserved) == 36);
VODKA_CHECK_ABI(offsetof(VodkaGameEventV1, slot) == 40);
#undef VODKA_CHECK_ABI

__declspec(dllexport) bool WINAPI vodka_plugin_init_v1(const VodkaHostV1 *host);
#endif

typedef bool (WINAPI *vodka_emit_range_v1)(
    void *context, uint64_t offset, const uint8_t *data, size_t length);
#ifdef VODKA_ENABLE_TEXTURE_RANGES
__declspec(dllexport) bool WINAPI vodka_texture_ranges_v1(
    const uint8_t *name, size_t name_len, HANDLE source,
    void *context, vodka_emit_range_v1 emit);
#endif

/* Experimental "mod_saves" v1. Register at READY. Slot labels are 8 bytes,
 * with no terminator. See ../mod-saves.md for deadlines and lifetime. */
typedef bool (WINAPI *VodkaSaveEmit)(void *, const uint8_t *, size_t);
typedef bool (WINAPI *VodkaSaveCapture)(void *, const uint8_t *, VodkaSaveEmit, void *);
typedef struct VodkaModSavesV1 {
    uint32_t size, abi_version;
    int32_t (WINAPI *register_provider)(void *, uint32_t, VodkaSaveCapture, void *);
    int32_t (WINAPI *read)(void *, uint64_t, const uint8_t *, uint64_t, VodkaSaveEmit, void *);
} VodkaModSavesV1;

/* The host retains a successful stream resolver for the process lifetime.
 * Return zero for stock. Otherwise return path bytes excluding the NUL. */
typedef size_t (WINAPI *vodka_resolve_v1)(
    uint32_t hash32, uint64_t hash64, uint32_t type_id,
    uint32_t system_flags, uint32_t graphics_flags,
    uint8_t *path, size_t capacity);
typedef bool (WINAPI *vodka_offer_stream_v1)(
    void *context, uint32_t hash32, vodka_resolve_v1 resolve);
typedef bool (WINAPI *vodka_offer_block_v1)(
    void *context, const uint8_t *basename, size_t name_length,
    uint64_t file_size, uint64_t source_offset, uint32_t source_length,
    const uint8_t *original, const uint8_t *replacement, size_t decoded_length);
#ifdef VODKA_ENABLE_ASSETS
__declspec(dllexport) bool WINAPI vodka_assets_v1(
    void *context, vodka_offer_stream_v1 stream, vodka_offer_block_v1 block);
#ifdef VODKA_ENABLE_ASSET_KEY64
__declspec(dllexport) uint64_t WINAPI vodka_asset_key64_v1(uint32_t hash32);
#endif
#endif

typedef bool (WINAPI *vodka_offer_loose_v1)(
    void *context, const uint8_t *archive, size_t archive_length,
    const uint8_t *basename, size_t name_length,
    const uint8_t *path, size_t path_length);
#ifdef VODKA_ENABLE_LOOSE
__declspec(dllexport) bool WINAPI vodka_loose_v1(void *context, vodka_offer_loose_v1 emit);
#endif

typedef bool (WINAPI *vodka_offer_text_v1)(
    void *context, uint32_t label_hash,
    const uint8_t *original, size_t original_length,
    const uint8_t *replacement, size_t replacement_length);
#ifdef VODKA_ENABLE_TEXT
__declspec(dllexport) bool WINAPI vodka_text_v1(void *context, vodka_offer_text_v1 emit);
#endif

#ifdef __cplusplus
}
#endif
#endif
