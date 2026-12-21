function Get-ShareRevisions {
    param($Repo, $Head)

    # Follow only the checked-out branch's first parents. Any other file change
    # (including a merge that changes the source tree) requires a new build.
    $base = & git -C $Repo log -1 --first-parent --format=%H $Head -- . @(
        ':(exclude,top,literal).gitignore'
        ':(exclude)scripts/pack-vodka-share.cmd'
        ':(exclude)scripts/pack-vodka-share.ps1'
        ':(exclude)scripts/vodka-share-inputs.ps1'
        ':(exclude)scripts/tests/test_pack_vodka_share.py'
    )
    if ($LASTEXITCODE -ne 0) { throw 'Cannot determine the last VODKA source change.' }
    if (-not $base -or $base -eq $Head) { return $Head }
    & git -C $Repo rev-list --first-parent "$base..$Head"
    if ($LASTEXITCODE -ne 0) { throw 'Cannot determine eligible VODKA builds.' }
    $base
}

# Read stamps without running any candidate. Copies and branch switches can
# change filesystem times, so only use the timestamp inside the shared ID.
function Get-ShareBinaries {
    param([string[]]$Paths, [string[]]$Revisions)

    foreach ($path in ($Paths | Select-Object -Unique)) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { continue }
        $file = Get-Item -LiteralPath $path
        $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($file.FullName))
        $prefix = 'VODKA-BUILD-ID:'
        $start = 0
        $ids = @()
        while (($offset = $text.IndexOf($prefix, $start, [StringComparison]::Ordinal)) -ge 0) {
            $start = $offset + $prefix.Length
            $sample = $text.Substring($start, [Math]::Min(65, $text.Length - $start))
            if ($sample -cmatch '^([A-Za-z0-9._+-]{1,64});' -and $ids -cnotcontains $Matches[1]) {
                $ids += $Matches[1]
            }
        }
        $text = $null
        $commits = @()
        if ($ids.Count -eq 1 -and $ids[0] -cmatch '^([a-f0-9]{7,40})-.+$') {
            $commits = @($Revisions -clike "$($Matches[1])*")
        }
        if ($commits.Count -ne 1) {
            Write-Host "Skipping $path (expected a single ID for current sources, found '$($ids -join ', ')')"
            continue
        }
        # Upstream: <sha12>-yyyyMMddHHmmss. Custom: <sha7>-<label>-yyyyMMddTHHmm[ss]Z.
        $stamp = ''
        if ($ids[0] -cmatch '-(\d{8})T?(\d{4})(\d{2})?Z?$') {
            $stamp = ($Matches[1] + $Matches[2] + $Matches[3]).PadRight(14, '0')
        }
        [pscustomobject]@{ Path = $file.FullName; Id = $ids[0]; Stamp = $stamp; Commit = $commits[0] }
    }
}

function Resolve-ShareBuild {
    param($Repo, $Runtime, $Head, $VodkaPath, $LauncherPath)

    $targets = @(Join-Path $Repo 'target')
    if ($env:CARGO_TARGET_DIR) { $targets += $env:CARGO_TARGET_DIR }
    $cores = @()
    $launchers = @()
    foreach ($target in $targets) {
        $cores += Join-Path $target 'release\vodka.exe'
        $cores += Join-Path $target 'x86_64-pc-windows-msvc\release\vodka.exe'
        $launchers += Join-Path $target 'launcher\release\larp-launcher.exe'
        $launchers += Join-Path $target 'release\larp-launcher.exe'
        $launchers += Join-Path $target 'x86_64-pc-windows-msvc\release\larp-launcher.exe'
    }
    $launchers += Join-Path $Repo 'launcher\src-tauri\target\release\larp-launcher.exe'
    $launchers += Join-Path $Repo 'launcher\src-tauri\target\x86_64-pc-windows-msvc\release\larp-launcher.exe'
    foreach ($dir in @($Runtime, (Join-Path $Repo 'dist\vodka-win64'))) {
        $cores += Join-Path $dir 'vodka.exe'
        $launchers += Join-Path $dir 'vodka-launcher.exe'
    }
    # A path override constrains that side of the search, never bypasses pairing.
    if ($VodkaPath) { $cores = @((Resolve-Path -LiteralPath $VodkaPath).Path) }
    if ($LauncherPath) { $launchers = @((Resolve-Path -LiteralPath $LauncherPath).Path) }
    $revisions = @(Get-ShareRevisions $Repo $Head)
    $runners = @(Get-ShareBinaries $cores $revisions)
    $guis = @(Get-ShareBinaries $launchers $revisions)
    $pairs = foreach ($runner in $runners) {
        $gui = $guis | Where-Object Id -CEQ $runner.Id | Select-Object -First 1
        if ($gui) {
            [pscustomobject]@{
                Id = $runner.Id; Stamp = $runner.Stamp; Commit = $runner.Commit
                Core = $runner.Path; Launcher = $gui.Path
            }
        }
    }
    $ordered = @($pairs | Group-Object Id -CaseSensitive |
        ForEach-Object { $_.Group[0] } | Sort-Object Stamp -Descending)
    if (-not $ordered.Count) {
        throw "No matching runtime and launcher for $Head. Rebuild both with the same VODKA_BUILD_ID prefixed by the commit. Runtime IDs: $($runners.Id -join ', '); launcher IDs: $($guis.Id -join ', ')."
    }
    if ($ordered.Count -gt 1 -and (-not $ordered[-1].Stamp -or $ordered[0].Stamp -eq $ordered[1].Stamp)) {
        throw 'Multiple builds match HEAD without a unique latest timestamp. Specify -VodkaExePath and -LauncherExePath.'
    }
    $ordered[0]
}

# Match the release list and fingerprint in launcher/src-tauri/src/pcsetup.rs.
# Both target and the live installation can contain retired shader files.
function Resolve-ShareShaders {
    param($Repo, $Runtime)

    $setup = Get-Content -LiteralPath "$Repo\launcher\src-tauri\src\pcsetup.rs" -Raw
    if ($setup -notmatch 'const SHADER_PACK_SHA256:\s*&str\s*=\s*"([a-f0-9]{64})"') {
        throw 'Missing launcher shader fingerprint.'
    }
    $expected = $Matches[1]
    $retiredSource = Get-Content -LiteralPath "$Repo\crates\larp-gpu\src\retired_shaders.rs" -Raw
    $retired = [regex]::Matches($retiredSource, '"([a-f0-9]{16}\.\w+)"') | ForEach-Object { $_.Groups[1].Value }
    $names = foreach ($file in Get-ChildItem -LiteralPath "$Repo\shaders\replace" -File) {
        if ($file.BaseName -in $retired) { continue }
        if ($file.Extension -eq '.hlsl') { $file.BaseName + '.dxil' }
        elseif ($file.Extension -in '.views','.interface','.cbvs','.srvs','.tsrvs','.tuavs') { $file.Name }
    }
    [string[]]$names = @($names)
    if ($setup -match 'const SHADOW_OD:\s*&str\s*=\s*"(nvidia-od/[a-f0-9]{16}\.compute\.dxil)"') {
        $names += $Matches[1]
    }
    [Array]::Sort($names, [StringComparer]::Ordinal)
    foreach ($dir in "$Repo\target\shader-replace", "$Runtime\shader-replace", "$Repo\dist\vodka-win64\shader-replace") {
        if (-not (Test-Path -LiteralPath $dir -PathType Container)) { continue }
        $hash = [Security.Cryptography.SHA256]::Create()
        try {
            $manifest = [IO.MemoryStream]::new()
            foreach ($name in $names) {
                $path = Join-Path $dir $name
                if (-not [IO.File]::Exists($path)) { break }
                $bytes = [Text.Encoding]::UTF8.GetBytes($name)
                $manifest.Write($bytes, 0, $bytes.Length)
                $manifest.WriteByte(0)
                $manifest.Write($hash.ComputeHash([IO.File]::ReadAllBytes($path)), 0, 32)
            }
            $digest = [BitConverter]::ToString($hash.ComputeHash($manifest.ToArray())).Replace('-', '')
            if ($digest -eq $expected) {
                return [pscustomobject]@{ Root = $dir; Names = $names; Fingerprint = $expected }
            }
        } finally {
            $hash.Dispose()
            $manifest.Dispose()
        }
    }
    throw "No shader pack matches the launcher fingerprint $expected. Rebuild the release shaders before packing."
}
