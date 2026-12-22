/* Six VODKA native provider API, v1. See ../modding-api.md.
 * Include from a Windows x64 DLL or ASI. Define only the exports you use.
 * Counts are bytes. All input spans and host callbacks are borrowed. */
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
typedef bool (WINAPI *vodka_emit_range_v1)(
    void *context, uint64_t offset, const uint8_t *data, size_t length);
#ifdef VODKA_ENABLE_TEXTURE_RANGES
__declspec(dllexport) bool WINAPI vodka_texture_ranges_v1(
    const uint8_t *name, size_t name_len, HANDLE source,
    void *context, vodka_emit_range_v1 emit);
#endif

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
