/* VIcki native plugin API, v1. See ../modding-api.md.
 * Include from a Windows x64 DLL or ASI. Define only the exports you use.
 * Counts are bytes. Provider spans and emit callbacks are borrowed. See ../mod-host.md. */
#ifndef VICKI_MOD_API_H
#define VICKI_MOD_API_H

#if !defined(_WIN32) || !(defined(_M_X64) || defined(__x86_64__))
#error VIcki v1 providers require Windows x64
#endif

#include <windows.h>
#include <stddef.h>
#include <stdint.h>
#ifndef __cplusplus
#include <stdbool.h>
#endif

#ifdef __cplusplus
#define VICKI_EXPORT extern "C" __declspec(dllexport)
extern "C" {
#else
#define VICKI_EXPORT __declspec(dllexport)
#endif

/* Embed a launcher mod-options schema (UTF-8 JSON, schema v1) in the read-only
 * `.vickopt` PE section so the launcher discovers options without loading the DLL. */
#if defined(_MSC_VER)
#define VICKI_MOD_OPTIONS_JSON(json_literal)                                    \
    __pragma(section(".vickopt", read))                                         \
    __declspec(dllexport) __declspec(allocate(".vickopt"))                      \
    const char vicki_mod_options_v1[sizeof(json_literal) - 1] = json_literal;
#elif defined(__GNUC__) || defined(__clang__)
#define VICKI_MOD_OPTIONS_JSON(json_literal)                                    \
    __attribute__((used, section(".vickopt")))                                  \
    __declspec(dllexport)                                                       \
    const char vicki_mod_options_v1[sizeof(json_literal) - 1] = json_literal;
#endif

/* Define VICKI_ENABLE_* before inclusion for the exports you implement.
 * Use bool, never the Windows BOOL type. */
#ifdef VICKI_ENABLE_HOST
#define VICKI_ABI_VERSION 1u
enum {
    VICKI_OK = 0, VICKI_UNAVAILABLE = 1, VICKI_INCOMPATIBLE = 2,
    VICKI_INVALID = 3, VICKI_BUFFER_TOO_SMALL = 4, VICKI_IO_ERROR = 5,
    VICKI_LIMIT = 6
};
enum { VICKI_PATH_PACKAGE = 1, VICKI_PATH_DATA = 2 };
enum { VICKI_READY = 1, VICKI_SHUTDOWN = 2 };
/* Game event kinds and capability bits. VICKI_SLOT stays reserved.
 * The three experimental kinds require VICKI_EXPERIMENTAL_SAVE_EVENTS=1. */
enum {
    VICKI_TICK = 1, VICKI_SLOT = 2,
    VICKI_LOAD_OBSERVED = 4, VICKI_SAVE_COMMITTED = 8, VICKI_SAVE_DELETED = 16
};
/* slot_state values. State 1 is reserved for a verified active slot. */
enum { VICKI_SLOT_UNKNOWN = 0, VICKI_SLOT_INFERRED = 2, VICKI_SLOT_COMMITTED = 3, VICKI_SLOT_DELETED = 4 };
enum { VICKI_LOG_INFO = 1, VICKI_LOG_WARN = 2, VICKI_LOG_ERROR = 3 };

/* Validate size in bytes and ABI major before using a table. The host owns
 * all tables and the plugin-specific context through shutdown. Pass that
 * context to every service call. Query "paths", "settings" or "lifecycle".
 * Query "game_events" or "game_state" from VICKI_READY when supported by the runtime. */
typedef struct {
    uint32_t size, abi_version;
    void *context;
    int32_t (WINAPI *log_utf8)(void *context, uint32_t level,
                               const uint8_t *message, size_t bytes);
    int32_t (WINAPI *query)(void *context, const uint8_t *service,
                            size_t bytes, uint32_t major, uint32_t min_size,
                            const void **table);
} VickiHostV1;

/* Both get functions report required UTF-8 bytes and never append a NUL.
 * Pass NULL and zero capacity to get VICKI_BUFFER_TOO_SMALL and the size. */
typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *get)(void *context, uint32_t which, uint8_t *out,
                          size_t capacity, size_t *required);
} VickiPathsV1;

typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *get)(void *context, const uint8_t *key, size_t key_len,
                          uint8_t *out, size_t capacity, size_t *required);
    int32_t (WINAPI *set)(void *context, const uint8_t *key, size_t key_len,
                          const uint8_t *json, size_t json_len);
} VickiSettingsV1;

/* Keep callbacks and user data thread-safe and valid until process exit.
 * Unsubscribe affects future snapshots only. Shutdown is best effort on a
 * worker thread and can arrive without READY after startup failure. */
typedef void (WINAPI *VickiEventCallback)(void *user, uint32_t event);
typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *subscribe)(void *context, uint32_t events,
                                VickiEventCallback callback, void *user,
                                uint64_t *token);
    int32_t (WINAPI *unsubscribe)(void *context, uint64_t token);
} VickiLifecycleV1;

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
} VickiGameEventV1;

/* Poll the last completed outer update. Capacity is in bytes.
 * A fresh update alone does not establish that a player is loaded. */
enum { VICKI_STATE_FRESH = 1, VICKI_STATE_INTERVAL = 2 };
typedef struct {
    uint32_t size, flags;
    uint64_t sequence, age_ms, interval_us;
} VickiGameStateSnapshotV1;
typedef struct {
    uint32_t size, abi_version;
    int32_t (WINAPI *read)(void *context, VickiGameStateSnapshotV1 *out, uint32_t capacity);
} VickiGameStateV1;

/* Keep update callbacks brief. The event is borrowed only for the call.
 * Callback and user data must be thread-safe and valid until process exit.
 * Use only advertised capability bits. Subscription changes apply on the
 * next update. Tokens belong to one service and plugin. Subscribe during
 * READY when possible. Once updates run, a callback can precede the return
 * from subscribe. Publish user state first and synchronize token access. */
typedef void (WINAPI *VickiGameEventCallback)(void *user, const VickiGameEventV1 *event);
typedef struct {
    uint32_t size, abi_version, capabilities, reserved;
    int32_t (WINAPI *subscribe)(void *context, uint32_t mask,
                                VickiGameEventCallback callback, void *user,
                                uint64_t *token);
    int32_t (WINAPI *unsubscribe)(void *context, uint64_t token);
} VickiGameEventsV1;

#ifdef __cplusplus
#define VICKI_CHECK_ABI(expr) static_assert(expr, #expr)
#else
#define VICKI_CHECK_ABI(expr) _Static_assert(expr, #expr)
#endif
VICKI_CHECK_ABI(VICKI_TICK == 1 && VICKI_SLOT == 2);
VICKI_CHECK_ABI(VICKI_LOAD_OBSERVED == 4 && VICKI_SAVE_COMMITTED == 8);
VICKI_CHECK_ABI(VICKI_SAVE_DELETED == 16 && VICKI_SLOT_DELETED == 4);
VICKI_CHECK_ABI(VICKI_SLOT_UNKNOWN == 0 && VICKI_SLOT_INFERRED == 2 && VICKI_SLOT_COMMITTED == 3);
VICKI_CHECK_ABI(sizeof(VickiGameStateV1) == 16);
VICKI_CHECK_ABI(offsetof(VickiGameStateV1, read) == 8);
VICKI_CHECK_ABI(sizeof(VickiGameStateSnapshotV1) == 32);
VICKI_CHECK_ABI(offsetof(VickiGameStateSnapshotV1, flags) == 4);
VICKI_CHECK_ABI(offsetof(VickiGameStateSnapshotV1, sequence) == 8);
VICKI_CHECK_ABI(offsetof(VickiGameStateSnapshotV1, age_ms) == 16);
VICKI_CHECK_ABI(offsetof(VickiGameStateSnapshotV1, interval_us) == 24);
VICKI_CHECK_ABI(sizeof(VickiGameEventsV1) == 32);
VICKI_CHECK_ABI(offsetof(VickiGameEventsV1, size) == 0);
VICKI_CHECK_ABI(offsetof(VickiGameEventsV1, abi_version) == 4);
VICKI_CHECK_ABI(offsetof(VickiGameEventsV1, capabilities) == 8);
VICKI_CHECK_ABI(offsetof(VickiGameEventsV1, reserved) == 12);
VICKI_CHECK_ABI(offsetof(VickiGameEventsV1, subscribe) == 16);
VICKI_CHECK_ABI(offsetof(VickiGameEventsV1, unsubscribe) == 24);
VICKI_CHECK_ABI(sizeof(VickiGameEventV1) == 48);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, size) == 0);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, kind) == 4);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, sequence) == 8);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, generation) == 16);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, scope) == 24);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, slot_state) == 32);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, reserved) == 36);
VICKI_CHECK_ABI(offsetof(VickiGameEventV1, slot) == 40);
#undef VICKI_CHECK_ABI

__declspec(dllexport) bool WINAPI vicki_plugin_init_v1(const VickiHostV1 *host);
#endif

typedef bool (WINAPI *vicki_emit_range_v1)(
    void *context, uint64_t offset, const uint8_t *data, size_t length);
#ifdef VICKI_ENABLE_TEXTURE_RANGES
__declspec(dllexport) bool WINAPI vicki_texture_ranges_v1(
    const uint8_t *name, size_t name_len, HANDLE source,
    void *context, vicki_emit_range_v1 emit);
#endif

/* Experimental "mod_saves" v1. Register at READY. Slot labels are 8 bytes,
 * with no terminator. See ../mod-saves.md for deadlines and lifetime. */
typedef bool (WINAPI *VickiSaveEmit)(void *, const uint8_t *, size_t);
typedef bool (WINAPI *VickiSaveCapture)(void *, const uint8_t *, VickiSaveEmit, void *);
typedef struct VickiModSavesV1 {
    uint32_t size, abi_version;
    int32_t (WINAPI *register_provider)(void *, uint32_t, VickiSaveCapture, void *);
    int32_t (WINAPI *read)(void *, uint64_t, const uint8_t *, uint64_t, VickiSaveEmit, void *);
} VickiModSavesV1;

/* The host retains a successful stream resolver for the process lifetime.
 * Return zero for stock. Otherwise return path bytes excluding the NUL. */
typedef size_t (WINAPI *vicki_resolve_v1)(
    uint32_t hash32, uint64_t hash64, uint32_t type_id,
    uint32_t system_flags, uint32_t graphics_flags,
    uint8_t *path, size_t capacity);
typedef bool (WINAPI *vicki_offer_stream_v1)(
    void *context, uint32_t hash32, vicki_resolve_v1 resolve);
typedef bool (WINAPI *vicki_offer_block_v1)(
    void *context, const uint8_t *basename, size_t name_length,
    uint64_t file_size, uint64_t source_offset, uint32_t source_length,
    const uint8_t *original, const uint8_t *replacement, size_t decoded_length);
#ifdef VICKI_ENABLE_ASSETS
__declspec(dllexport) bool WINAPI vicki_assets_v1(
    void *context, vicki_offer_stream_v1 stream, vicki_offer_block_v1 block);
#ifdef VICKI_ENABLE_ASSET_KEY64
__declspec(dllexport) uint64_t WINAPI vicki_asset_key64_v1(uint32_t hash32);
#endif
#endif

typedef bool (WINAPI *vicki_offer_loose_v1)(
    void *context, const uint8_t *archive, size_t archive_length,
    const uint8_t *basename, size_t name_length,
    const uint8_t *path, size_t path_length);
#ifdef VICKI_ENABLE_LOOSE
__declspec(dllexport) bool WINAPI vicki_loose_v1(void *context, vicki_offer_loose_v1 emit);
#endif

typedef bool (WINAPI *vicki_offer_text_v1)(
    void *context, uint32_t label_hash,
    const uint8_t *original, size_t original_length,
    const uint8_t *replacement, size_t replacement_length);
#ifdef VICKI_ENABLE_TEXT
__declspec(dllexport) bool WINAPI vicki_text_v1(void *context, vicki_offer_text_v1 emit);
#endif

#ifdef __cplusplus
}
#endif
#endif
