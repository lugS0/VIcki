# Native texture providers

A directly loaded native mod can offer fixed-size replacements in any DirectStorage texture pool with a `.ttpf` extension. The game sees the new bytes when reading the pool. The original file stays unchanged. This interface is for existing texture data. It does not resize files, add texture keys, edit meshes or load other archives.

## Using a provider

Install a trusted provider as a native mod and follow its asset instructions. Restart after changing mods or assets. The loader checks only modules it loads itself. ASIs delegated to another plugin host are outside this discovery path. A DLL without the versioned export keeps its usual behavior. Switching off native mods or setting `LARP_NO_MODS=1` disables discovery.

Check the log for `registered texture provider` at startup and `texture ranges active` when the game opens a matching pool. The second message reports the provider, file, range count and byte count. A registration message alone does not mean a pool matched.

Providers run in native mod load order. The `LARP_MODS_DIR` folder precedes the default mods folder. Within a folder the loader sorts the files and applies its existing duplicate and plugin-host rules. Distinct ranges combine. Earlier providers win on overlap. If any range conflicts, the entire later contribution to that file is rejected and logged. Other files remain independent.

## Implementing a provider

See the [standalone Rust example](examples/texture_provider.rs). The following C declaration describes the same Windows x64 ABI. Use C linkage when exporting from C++.

```c
#include <windows.h>
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>

typedef bool (WINAPI *emit_range_v1)(
    void *context, uint64_t offset, const uint8_t *data, size_t length);

#ifdef __cplusplus
extern "C"
#endif
__declspec(dllexport) bool WINAPI vicki_texture_ranges_v1(
    const uint8_t *name, size_t name_len, HANDLE source,
    void *context, emit_range_v1 emit);
```

- VIcki calls the export synchronously during each eligible file open. Use the length-delimited UTF-8 name, which may include a virtual drive and either separator. Ignore unknown pools by returning false. The provider must be ready when its module finishes loading. Different opens can run concurrently.
- The borrowed handle is an independent read-only view of the stock file. Verify the intended file and relevant original bytes before offering replacements. Do not close or retain the borrowed handle, name, context or callback. Other providers always see the original source.
- Call `emit` on the calling thread with the unchanged context and a nonempty readable byte span. Offsets are absolute byte offsets into the encoded file. VIcki copies the data during the call. Use the original encoding and a matching byte length. Negative results mean the provider should stop and return false.
- Return true to commit all accepted ranges for this open. A false return, an invalid range, an overlap within the batch or a budget violation rejects the whole batch. Adjacent ranges are allowed. Each open allows at most 8,192 ranges and 64 MiB of replacement data across providers. Native plugins are trusted code. Never unwind across the ABI.
- VIcki applies immutable ranges to successful reads before decoding, including partial reads and archive recovery. Worker threads never call the provider. The persistent decoded cache is skipped for that modified file handle. The memory cache is isolated by file-open generation. Unmodified files retain normal caching. No shader format or shader cache keys change.

## Running the example

In a Windows MSVC developer shell at the repository root, run the following commands against a disposable fixture.

```powershell
New-Item -ItemType Directory -Force target/texture-fixture | Out-Null
rustc --edition 2024 --crate-type cdylib docs/examples/texture_provider.rs -o target/texture-fixture/example.dll
$env:VICKI_TEST_TEXTURE_DLL = (Resolve-Path target/texture-fixture/example.dll).Path
$env:VICKI_TEST_TEXTURE_POOL = Join-Path $PWD 'target/texture-fixture/example.ttpf'
[IO.File]::WriteAllBytes($env:VICKI_TEST_TEXTURE_POOL, [Text.Encoding]::ASCII.GetBytes('EXAMPLE1pink'))
cargo test --locked -p larp-hle --lib local_texture_provider -- --ignored --nocapture
Get-Content $env:VICKI_TEST_TEXTURE_POOL
```

The test loads the specified trusted DLL into the test process. It checks the emitted range against both the modified and unmodified read paths. Expect one changed range and `EXAMPLE1pink` still on disk. Use `cargo test --locked -p larp-hle --lib dstorage::texture_mods` for the synthetic conflict, size and recovery tests.
