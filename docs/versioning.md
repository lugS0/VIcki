# Six VODKA versioning

[version.toml](../version.toml) records the Six release, the upstream VODKA base and the target game build separately. The launcher shows all three under **Settings → Launcher → Version**. A selected runtime from a different build gets its own mismatch warning.

| Field | Example | Meaning |
| --- | --- | --- |
| `project.version` | `1.0.0-rc.1` | Six release candidate 1. This is the version built into both programs. |
| `upstream.version` | `0.8.1` | Last integrated upstream VODKA base. Change it when integrating a new base. |
| `compatibility.game` | `1.0.2.1` | Target game build. Changing this field alone cannot add support for another build. |

Use a major bump for incompatible public interface or configuration changes, a minor bump for compatible features and a patch bump for compatible fixes. Use `-beta.N` for testing and `-rc.N` for release candidates. The stable release drops the suffix. An upstream merge can land independently of the Six release number.

## Check the current version

Run either command from the repository root with Python 3.11 or newer. The PowerShell wrapper uses `python` on PATH. Neither check writes files.

```powershell
.\scripts\set-version.ps1 -Check
```

```sh
python3 -I -B scripts/set_version.py --check
```

## Prepare a version change

For example, to prepare the second release candidate, run one of these commands.

```powershell
.\scripts\set-version.ps1 1.0.0-rc.2
```

```sh
python3 -I -B scripts/set_version.py 1.0.0-rc.2
```

The command accepts an optional leading `v` and stores the version without it. It synchronizes `version.toml`, the `larp` and `larp-launcher` package entries in both Cargo manifests and lockfiles, `launcher/package.json` and `launcher/src-tauri/tauri.conf.json`. It inserts a heading in [CHANGELOG.md](../CHANGELOG.md) when needed and preserves previous release notes. Repeating the same command can repair a stale manifest.

1. Fill in the new changelog section with changes users will notice. Record any impact on existing saves, mods and shader caches.
2. If the upstream base or target game build changed, edit those fields in `version.toml` and update the [compatibility table](../README.md#compatibility).
3. Review `git diff` and run the version check. Run `python -B scripts/tests/test_set_version.py` on Windows to test synchronization in temporary checkouts.
4. Commit the reviewed files together before creating a [clean build](building.md).

The version command only edits local files. To publish a reviewed build, follow the [release guide](releasing.md).

## Identify an exact build

The release version describes the code users receive. A build ID identifies one compilation of the launcher and runtime. The Windows build uses the first 12 hexadecimal digits of the source commit followed by a hyphen and a 14-digit UTC timestamp. Both executables must share this ID. The display build number defaults to the Git commit count and can differ in shallow clones. Use the build ID when investigating a mismatch.

The Linux launcher uses the same version, commit and build ID as the Windows pair. Both packages contain the same `vodka.exe` and shaders. The public Windows build uses the launcher to download recommended runtime components during setup. The [local share packer](packaging.md) retains its separate runtime profiles and excludes mods. After a version change, rebuild the launchers and runtime together. The version change alone leaves the shader cache format unchanged.

[Back to Six VODKA](../README.md)
