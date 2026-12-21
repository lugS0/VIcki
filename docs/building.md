# Build Six VODKA from source

The main development branch is `custom-pack`. The instructions below produce the Windows runtime and launcher. You can build and run the checks without game files or a Six Mods checkout.

## Windows prerequisites

- Git and Rust via rustup. The checkout pins its Rust toolchain in [rust-toolchain.toml](../rust-toolchain.toml).
- Visual Studio Build Tools with the C++ x64 workload and Windows SDK.
- An x64 DirectX Shader Compiler on `PATH`. Set `DXC` to the executable path to choose a specific compiler.
- Node.js 24, pnpm 11 and WebView2 for the launcher.
- NSIS for the optional installer. The portable build below skips it.

## Build the portable base

The build checks both binaries against [version.toml](../version.toml) and the first numbered changelog entry. See [versioning](versioning.md) for the cross-platform check and the version change command.

Open PowerShell in a development directory. If you already have a clean checkout, run just the last command from its root.

```powershell
git clone --branch custom-pack https://github.com/lugS0/six-vodka.git
Set-Location six-vodka
.\scripts\build-release.ps1 -SkipInstaller
```

The [build script](../scripts/build-release.ps1) installs the locked frontend dependencies, builds the UI, compiles `vodka.exe` with `-C target-cpu=x86-64-v3` and builds the launcher. It checks that both binaries carry the same build ID. The launcher executable is packaged as `vodka-launcher.exe`.

Look for `dist/vodka-win64/`, `dist/vodka-win64.zip` and `dist/SHA256SUMS.txt` inside the checkout. Extract the ZIP outside the source tree and follow the [first launch instructions](installation.md#first-launch). For additional runtime components, the PC preset and portable command-line helpers, see [packaging the Six share ZIP](packaging.md).

## Build options

| Option | Behavior |
| --- | --- |
| Omit `-SkipInstaller` | Build `VODKA-Setup.exe` with NSIS. Passing `-SkipInstaller` removes a previous installer from the output directory. |
| `-TargetDir` | Select a dedicated Cargo output directory. The launcher builds under its `launcher/` subdirectory. |
| `-SkipBuild` | Repackage a previously built pair with a matching ID for the current commit. |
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
```

For focused checks see [testing](development/testing.md), [architecture](development/architecture.md) and [shader cache compatibility](development/shader-cache.md). For the standalone packer tests see [packaging checks](packaging.md#checks).

[Back to Six VODKA](../README.md)
