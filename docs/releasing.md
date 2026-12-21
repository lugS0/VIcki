# Publish a Six VODKA release

**Pushing a new release tag publishes both archives after both builds pass** when GitHub Actions is enabled. Ordinary branch pushes, pull requests and local tags do not start the [release workflow](../.github/workflows/release.yml).

| Tag example | GitHub release |
| --- | --- |
| `v1.0.0-beta.1` | Prerelease, excluded from Latest |
| `v1.0.0-rc.1` | Prerelease, excluded from Latest |
| `v1.0.0` | Stable, eligible for Latest |

## Before the first tag

1. Check that the workflow is on `custom-pack` in `lugS0/six-vodka`. Enable Actions in the repository's **Settings → Actions → General** before pushing the tag. The workflow uses only GitHub-owned actions pinned to full commits.
2. Limit release tag creation to trusted maintainers. A repository ruleset targeting `v*` can restrict tag creation, updates and deletion. Sign tags locally with the Git signing key. The workflow checks the target commit and version. It does not verify the signer's identity.
3. The workflow uses GitHub's per-job token. Keep personal tokens and SSH keys off the runner. Only the publishing job requests write access.

## Prepare and review

Use the [version command](versioning.md) and write the release notes under the first numbered heading in [CHANGELOG.md](../CHANGELOG.md). The workflow takes that section only and adds Windows and Linux setup instructions. Preview the result locally without creating a tag.

```powershell
python -I -B scripts/release_tag.py --preview
python -I -B scripts/tests/test_release_tag.py
node --test scripts/tests/pr-limits.test.mjs
```

Commit and push the reviewed changes to `custom-pack`. Test a [clean public build and first launch](building.md#test-first-launch). Check the game, shader preparation, warm restart and any hardware-specific changes separately before tagging. The hosted build has no game files and does not perform these checks.

## Sign and push one tag

The example below targets the first release candidate. Replace the tag with `v` followed by the exact `project.version` from [version.toml](../version.toml). Run it from the clean checkout you tested. Confirm the two commit IDs match before signing.

```powershell
git fetch origin custom-pack
git status --short --branch
git rev-parse HEAD origin/custom-pack
git tag -s v1.0.0-rc.1 -m "Six VODKA v1.0.0-rc.1"
git verify-tag v1.0.0-rc.1
```

**The next command initiates publication.** Push only this tag. A checkout can contain historical tags from upstream.

```powershell
git push origin refs/tags/v1.0.0-rc.1
```

## What gets published

1. The Windows job verifies that the event, tag and checkout match a commit on `custom-pack`. It checks the manifests and changelog, runs the packaging tests, builds the public ZIP and runs the frontend tests. The launcher and runtime share a fresh build ID.
2. The Linux job checks out the same commit with full history and verifies the Windows ZIP before extraction. It builds a native launcher with the same ID, checks the runner scripts and shader fingerprint, then packages the Windows runtime and shader files with the native launcher. A virtual desktop test verifies the archived payload, opens the UI and exercises quick play with a simulated runner. Test [gameplay and Six Mods](../linux/README.md#six-mods-and-gameplay-checks) on real hardware separately.
3. The publishing job downloads the exact artifacts by ID, verifies both checksums and checks the live tag again. It creates the [GitHub release](https://github.com/lugS0/six-vodka/releases) without checking out source or running build tools.

The three assets are **`vodka-win64.zip`**, **`vodka-linux-x86_64.tar.gz`** and **`SHA256SUMS.txt`**. The release notes become the release description. Six Mods, game files and the [local share archive](packaging.md) stay separate.

After publication, download all three files to one directory and run `sha256sum -c SHA256SUMS.txt` on Linux. Both archives must pass. The hosted build has its own build ID and checksums, even if a local build used the same commit.

## If a run fails

- Inspect the failed step in [Actions](https://github.com/lugS0/six-vodka/actions/workflows/release.yml). For a temporary runner or network failure, check that the tag is unchanged and that no release or partial draft exists, then rerun the workflow.
- If a draft remains after a failed upload, inspect it before retrying. The workflow does not replace existing assets.
- If the code or release notes need a correction, commit the fix, choose a new version and push a new signed tag. Keep published tags in place. Users can [return to a previous build](installation.md#change-builds-or-roll-back).

[Back to Six VODKA](../README.md)
