# Build Six VODKA from source

The main development branch is `custom-pack`. The instructions below produce the Windows runtime and launcher. You can build and run the checks without game files or a Six Mods checkout.

## Windows prerequisites

- Git and Rust via rustup. The checkout pins its Rust toolchain in [rust-toolchain.toml](../rust-toolchain.toml).
- Visual Studio Build Tools with the C++ x64 workload and Windows SDK.
- An x64 DirectX Shader Compiler (DXC). The public build instructions below use the same compiler as GitHub Actions.
- Node.js 24, pnpm 11 and WebView2 for the launcher.
- Python 3.11 or newer on `PATH` as `python` for the public package checks.
- NSIS for the optional installer. The portable build below skips it.

## Build the public Windows ZIP

The build checks both binaries against [version.toml](../version.toml) and the first numbered changelog entry. See [versioning](versioning.md) for the cross-platform check and the version change command.

The Windows SDK can update DXC without changing its install path. A different compiler can produce different shader bytes and fail the launcher's fingerprint check. The [release installer](../scripts/install-release-dxc.ps1) verifies the Microsoft SDK package checksum and extracts DXC 1.8.2502.11 and its matching DLLs into a new folder.

Open PowerShell in a development directory. For an existing clean checkout, skip the first two commands. Use a fresh checkout when changing compilers so a previous build's shader files cannot be reused.

```powershell
git clone --branch custom-pack https://github.com/lugS0/six-vodka.git
Set-Location six-vodka
$env:DXC = .\scripts\install-release-dxc.ps1 -Destination (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
.\scripts\build-public.ps1
```

The [public build](../scripts/build-public.ps1) uses a clean checkout and the existing [release builder](../scripts/build-release.ps1). It installs the locked frontend dependencies, builds the UI, compiles `vodka.exe` for x86-64-v3 and packages the launcher as `vodka-launcher.exe`. Both binaries must carry the same fresh build ID. The public build remaps compiler paths, skips NSIS and removes stale installer and Linux archives from the checkout's `dist/` folder.

The two public files are **`dist/vodka-win64.zip`** and **`dist/SHA256SUMS.txt`**. The matching folder `dist/vodka-win64/` is for inspection. The ZIP contains the executables, compiled replacement shaders, documentation, licenses and setup scripts. The launcher downloads recommended runtime components on first use. For a local archive with preinstalled components and a PC preset, see [packaging the Six share ZIP](packaging.md). Both packages exclude mods.

To inspect an existing build from the same commit without launching it, run the following command.

```powershell
.\scripts\build-public.ps1 -CheckOnly
```

The check verifies the checksum, file list, executable build IDs, shader fingerprint and staged file hashes. It also looks for the local checkout and user profile paths in the binaries. A successful check confirms the package contents. It does not publish files or verify gameplay.

### Test first launch

1. Extract the verified ZIP to a fresh writable folder outside the checkout. Keep the staging folder untouched.
2. Create an empty `vodka-portable.txt` beside the launcher to isolate this test from saved settings. Open `vodka-launcher.exe` with an internet connection.
3. In **System → Runtimes**, confirm that the Agility SDK, SDL3 and components recommended for the selected GPU and settings reach **Verified**. An optional local import such as Frame Warp can remain absent.
4. Close the launcher and reopen it. Verified files should stay in place. Follow the [installation guide](installation.md#first-launch) for the game and shader checks. This packaging change preserves the existing shader cache format.

## Build the Linux archive

Keep the verified Windows ZIP, its checksum, the full commit and the build ID printed above. Follow [Building the shared launcher](../linux/README.md#building-the-shared-launcher) in a clean Linux checkout of that commit. The [release workflow](releasing.md) performs these steps on separate Windows and Linux runners. It reuses the verified Windows executable and shaders, so Linux packaging requires no second DXC build.

## Build options

Use `scripts/build-release.ps1` directly for these advanced options.

| Option | Behavior |
| --- | --- |
| Omit `-SkipInstaller` | Build `VODKA-Setup.exe` with NSIS. Passing `-SkipInstaller` removes a previous installer from the output directory. |
| `-TargetDir` | Select a dedicated Cargo output directory. The launcher builds under its `launcher/` subdirectory. |
| `-SkipBuild` | Repackage a previously built pair with a matching ID for the current commit. |
| `-RemapSourcePaths` | Replace local compiler paths in both Windows executables. The public build enables this automatically. |
| `-AllowDirty` | Allow uncommitted changes for local testing. Use a clean checkout for builds you share. |
| `-WithLinux` | Include a separately built native Linux launcher. Follow the [Linux guide](../linux/README.md) for the matching build ID, digest and other inputs. Omitting this option removes any previous Linux archive from `dist/`. |

Keep `shader-replace` beside `vodka.exe` when moving a build. If you use a custom Cargo target directory, build with that directory selected to stage the matching shaders. You can also point `LARP_SHADER_REPLACE` to an existing compiled shader folder.

Keep Cargo build outputs separate for each checkout. Sharing a target directory between checkouts can reuse stale binaries. Cargo's registry cache can still be shared. Replacement shaders compile with up to four DXC workers. Use `cargo build -j 1` to compile them serially.

## Run the checks

Run these from the repository root. Choose a scope when testing only one component. Launcher checks install locked dependencies and build the web UI before compiling Tauri tests.

```powershell
.\scripts\check.ps1                   # Runtime and launcher
.\scripts\check.ps1 -Scope Runtime    # Runtime only
.\scripts\check.ps1 -Scope Launcher   # Launcher only
.\scripts\tests\build-release.ps1     # Temporary packaging fixtures
.\scripts\tests\build-public.ps1      # Offline public ZIP checks
```

For focused checks see [testing](development/testing.md), [architecture](development/architecture.md) and [shader cache compatibility](development/shader-cache.md). For the standalone packer tests see [packaging checks](packaging.md#checks).

[Back to Six VODKA](../README.md)
