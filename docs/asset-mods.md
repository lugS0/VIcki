# Native asset providers

These experimental Windows x64 interfaces complement [texture pool ranges](texture-mods.md). They support replacement assets and additive plain labels on the Series X 1.0.2.1 build and leave original files and archive verification intact.

| Use case | Path | Limits |
| --- | --- | --- |
| A new independent native prop | [Register a drawable and archetype pair](native-streaming.md) | Windows opt-in, one base prop per pair |
| A model, prop or other streamed resource whose size may change | Supply a loose, uncompressed RSC8 file when the title registers the original | Existing streaming identity, resource type and version must match |
| An edit to a decoded metadata or UI block | Supply stock and replacement bytes before the title starts | Same length and exact match on every read |
| A PSIN metadata file whose size may change | Offer a verified loose file to the title's named read-only device | Requires a matching virtual path and an existing `.zmt` file |
| A localized name or description | Supply the label hash, original wording and replacement in UTF-8 | Only existing plain text labels with matching original wording |
| A new plain label | [Register a namespaced key](#additive-labels) | Fallback after the title searches the requested tables |
| A fixed encoded texture pool range | Use the separate texture export | Existing pool layout only |

There is no general file-system redirect or hot reload. This version cannot resize arbitrary data tables, replace audio or coordinate cross-file transactions. Additional formats need their own content validation and game tests. Restart to remove, add or update providers. Avoid a second plugin intercepting the same resource registration routine.

## ABI

Providers are trusted native mods, discovered in the same order as texture providers. The loader must load the DLL or ASI directly. The native mods switch and `LARP_NO_MODS=1` also govern this interface. Export with C linkage on Windows x64.

```c
#include <windows.h>
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

typedef size_t (WINAPI *resolve_v1)(
    uint32_t hash32, uint64_t hash64, uint32_t type_id,
    uint32_t system_flags, uint32_t graphics_flags,
    uint8_t *path, size_t capacity);
typedef bool (WINAPI *offer_stream_v1)(
    void *context, uint32_t hash32, resolve_v1 resolve);
typedef bool (WINAPI *offer_block_v1)(
    void *context, const uint8_t *basename, size_t name_length,
    uint64_t file_size, uint64_t source_offset, uint32_t source_length,
    const uint8_t *original, const uint8_t *replacement, size_t decoded_length);
__declspec(dllexport) bool WINAPI vicki_assets_v1(
    void *context, offer_stream_v1 stream, offer_block_v1 block);
// Optional. Return zero if this stream has no alternate identifier.
__declspec(dllexport) uint64_t WINAPI vicki_asset_key64_v1(uint32_t hash32);
```

Use the supplied callbacks synchronously on the calling thread. Pass the context unchanged. Supply readable spans until the callback returns. Return false on failure. The host copies the block bytes and retains only the resolver function for each stream. Never unwind across this ABI. Each batch is accepted in full or rejected. Earlier providers win on duplicate stream keys or overlapping source intervals. Limits across providers are 4,096 unique nonzero stream keys, 8,192 blocks and 64 MiB of decoded changes, plus their original bytes. Texture providers are independent.

### Streamed resources

Register the lowercase filename stem's JOAAT key. A resolver may be called more than once and should handle concurrent calls. It runs on the mounting thread. Keep the callback short, avoid recursive title calls and use prepared resources. Return zero to keep stock, including for unrelated assets sharing a stem. On success write an absolute, local ASCII path of at most 250 bytes into the buffer. Return its byte count excluding the NUL. The host terminates it. Use the stock filename with its streaming extension beginning in `z` and keep the file unchanged.

After registration the host asks the optional `vicki_asset_key64_v1` export for each offered key's full-width stem hash. Duplicate nonzero aliases reject the entire later batch. The host looks up that alias only when the stock short hash is zero. The resolver receives the offered short hash and the stock long hash. Reject any conflicting nonzero identifier.

The host checks the 16-byte RSC8 header, version nibbles and exact file size. Pad system and graphics separately to 16 bytes through 64 KiB and whole 64 KiB pages above that. The uncompressed header word is `0x1f00 | version`. Preserve the original system high bit. The game's loose collection must report the offered short hash, all nonzero stock identifiers, matching type and version, and the file's declared page sizes. The host holds a read-only handle to each accepted file through process exit. It calls the registration function once. On a preflight mismatch it passes the original handle. A failed game registration is logged and never retried against a potentially live slot.

Look for `registered asset provider`, `stream provider ready`, `mounting loose resource` and then `loose resource registered`. The last message confirms registration only. Test distance transitions, unload and reload, graphics, physics and any relevant gameplay before enabling by default.

When the title starts closing, `stream declines this session` reports the count at INFO for each provider that declined requests. A decline keeps the stock resource. Unrelated resources can share a filename stem, so the count alone does not indicate missing replacements. To see individual requests in a diagnostics build, set `LARP_LOG=info,vicki::mods::assets::stream=debug`.

For a diagnostic session, set `VICKI_STREAM_TRACE` to comma-separated decimal `systemBytes/graphicsBytes` pairs. The host logs samples per resource type and candidates matching a system size so differences in graphics size are visible. This can generate a large log. Leave it unset during ordinary play.

### Decoded blocks

Use a lowercase ASCII archive basename ending in `.rpf`. Offsets and source lengths identify a single file-backed zlib request. Only the exact decoded length and original bytes may match. Each block is independent at read time. Do not split an indivisible change across blocks. BCPack, memory requests and raw reads are excluded. Modifications run after normal decoding, recovery or cache lookup on the destination only. No plugin code runs on storage workers. The two decoded caches retain stock data. No shader keys or translation rules change.

For a local cache collection session, `LARP_DSTORAGE_SMALL_ZLIB=1` also retains successful zlib archive requests below 16 KiB. It respects existing store settings, capacity and free-space checks. This can increase disk activity. Leave it unset for ordinary play. The cache may omit requests when the budget is full or the store is unavailable.

### Named metadata files

This independent optional provider handles only named read-only requests. The title must ask its device resolver for a matching virtual path. A nested archive directory in a listing cannot establish that the title uses this route. Reads by collection handle or storage offset alone stay stock.

```c
typedef bool (WINAPI *offer_loose_v1)(
    void *context, const uint8_t *archive, size_t archive_length,
    const uint8_t *basename, size_t name_length,
    const uint8_t *path, size_t path_length);
__declspec(dllexport) bool WINAPI vicki_loose_v1(
    void *context, offer_loose_v1 emit);
```

Supply a simple archive component such as `items.rpf`, a basename such as `items.zmt`, and the absolute drive-letter path to the loose file of that same name. Pass each as an ASCII span of at most 250 bytes without a terminator. Use letters, digits, underscores and hyphens in the two stems. The same synchronous callback and native loader rules apply. A malformed offer rejects that batch. The host accepts up to 256 offers in total. Duplicate archive and basename combinations stay stock.

The resolver matches the final two components of `mount:/.../items.rpf/items.zmt` or the complete path after the mount in `mount:/items/items.zmt`. Matching ignores ASCII case and accepts either slash. Empty, relative and traversal components do not qualify. A filename alone never qualifies. The host checks the PSIN marker, first section bounds and 64 MiB size limit. It rejects reparse points and keeps a read-only handle open through process exit. Providers are responsible for verifying the source version, reconstructed body and format semantics.

The read-only device reports the replacement's size and attributes and uses the title's local file methods for reads. It cannot redirect archives or write through a replacement. Only use one provider mechanism per asset. Look for `registered loose metadata provider`, `named loose metadata ready` and `loose metadata opened`. Only the last message confirms an actual open. If the exact basename is seen without a read-only archive match, the log reports that basename once and omits the full path.

The device layout was cross-checked against [VISE's file device wrapper](https://github.com/letilav0/VISE/blob/main/plugins/vise-vfs/src/vfs_device_wrapper.hpp) and local executable instructions. See the [MIT notice](asset-mods-notice.txt).

### Additive labels

A trusted DLL or ASI may export this separate C interface to register new
UTF-8 text without changing a game file or replacing an existing entry.

```c
typedef bool (WINAPI *offer_label_v1)(
    void *context, const uint8_t *name, size_t name_len,
    const uint8_t *text, size_t text_len);
typedef size_t (WINAPI *read_label_v1)(
    uint32_t hash, uint8_t *output, size_t capacity);

static read_label_v1 read_label;
__declspec(dllexport) bool WINAPI vicki_labels_v1(
    void *context, offer_label_v1 emit, read_label_v1 read) {
    static const uint8_t name[] = "MOD_VICKIMOD_PLAYGROUND";
    static const uint8_t text[] = "VIckiMOD Playground";
    read_label = read;
    return emit(context, name, sizeof(name)-1, text, sizeof(text)-1);
}
```

Emit synchronously on the calling thread. Keep only the reader callback.
The context and emitter expire when the provider returns. Use a unique
publisher and plugin prefix. Names must match `MOD_[A-Z0-9_]{1,60}`.
The hash is lowercase ASCII JOAAT, e.g. `0x20B8C4EE` for the name above.
Supply 1 to 1,024 bytes of text, excluding terminators and control characters.
The text is shared across languages.

A false return discards the provider batch. Invalid input, a zero key, a
duplicate hash, a conflict with an accepted `vicki_text_v1` mapping or more
than 1,024 entries across providers rejects the entire later batch.
The title searches its requested tables first. A matching stock entry wins
even if the table or language changes during play. A miss in a nonempty
search can use the new plain entry for the rest of that lookup.

After startup, call `read_label(hash, output, capacity)` from a plugin to
copy registered text into its own buffer. The return value is the byte count
without a NUL, or zero if unavailable or too small. The reader sees the
shared mod catalog independently of the current game tables. A plugin can
use that text for a prompt even if the game never requests the key itself.
Only `title requested additive label` confirms a lookup by the title.
`registered additive labels` and `additive labels ready` confirm registration
and installation respectively. This interface supplies text only. The
caller still chooses where to display it.

### Plain text labels

A directly loaded native mod may independently export the following function using C linkage. The text interface follows the same discovery order and native mod settings as the asset interface.

```c
typedef bool (WINAPI *offer_text_v1)(
    void *context, uint32_t label_hash,
    const uint8_t *original, size_t original_length,
    const uint8_t *replacement, size_t replacement_length);
__declspec(dllexport) bool WINAPI vicki_text_v1(
    void *context, offer_text_v1 emit);
```

Supply the unchanged context, a nonzero 32-bit label hash and UTF-8 spans of 1 to 4,096 bytes each, without a terminator or control characters. The replacement may be longer than the original. Call `emit` synchronously on the calling thread and stop on failure. Return true to submit the batch. Never unwind across this interface. VIcki copies both strings during emission and keeps accepted replacements alive through process exit.

Supply one pair for each distinct original translation. The title selects its own language and resolves its table before VIcki checks the complete label hash and original bytes. Identical pairs with identical replacements coalesce. If the same hash and original need different results across locales or tables, omit that ambiguous mapping. A conflict, invalid input, or a limit violation rejects the whole later batch. The limits are 32,768 distinct pairs and 8 MiB total original and replacement UTF-8 bytes.

Look for `registered text provider` and `plain text overrides ready`. Both direct and remapped requests use the final key after the title resolves aliases. The first exact match per translation logs `plain text override matched` with its key. Missing labels, different wording and non-plain entries stay unchanged. Replacements cannot change recorded audio or replace fragments of sentences. Avoid another plugin intercepting the same lookup. Test the intended locales with a known unchanged label as a control.

To verify specific outcomes with the ignored `local_text_provider` test, set `VICKI_TEST_ASSET_DLL` to the trusted provider path and `VICKI_TEST_LABEL_COUNT` to the expected number of distinct entries. Optionally set `VICKI_TEST_TEXT_CASES` to a UTF-8 TSV file containing a hexadecimal key, original wording and expected result per row, without a header. Include an unchanged control.

The plain entry layout and lookup were cross-checked against [VISE text labels](https://github.com/letilav0/VISE/blob/main/core/src/text_labels.cpp), [VISE game UI](https://github.com/letilav0/VISE/blob/main/core/src/game_ui.cpp) and local executable instructions. The same [MIT notice](asset-mods-notice.txt) applies to the references.

## Development checks

The ignored `local_loose_provider` check takes a trusted native provider in `VICKI_TEST_LOOSE_DLL` and its prepared local files in an isolated profile. It verifies exact selection and refusal for writes and missing parents. It does not start the title.

Run `cargo test --locked -p larp --bin vicki mods::` and `cargo test --locked -p larp-hle --lib dstorage::`. The ignored `local_asset_provider` check requires an isolated test executable, a trusted provider path in `VICKI_TEST_ASSET_DLL` and `VICKI_TEST_ASSET_CASES` pointing at a text file with one space-separated row per key. Each row contains the decimal stem hash, stock system size, stock graphics size and filename. The check uses artificial version flags. Discard its generated stream directory.

The collection ABI was cross-checked against [VISE vise-vfs](https://github.com/letilav0/VISE/tree/main/plugins/vise-vfs) and local executable instructions. See the [MIT notice](asset-mods-notice.txt).
