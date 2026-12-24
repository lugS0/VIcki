<#
.SYNOPSIS
    Packages a portable vicki-runtime ZIP for both AMD and NVIDIA testers.
.DESCRIPTION
    Streams vicki.exe, vicki-launcher.exe, SDL3.dll, Agility SDK (D3D12), DLSS, FSR,
    XeSS, Streamline, MFG, shader-replace, ultrawide, keymappings.xml (VIcki PC preset),
    bindings.ini, clean settings.ini, Linux scripts, and portable %~dp0 CLI helpers into
    a shareable ZIP. Excludes machine-specific launcher-config.json, launcher-window.json,
    logs, backups, webview cache, and shader/PSO caches by default. Mods are excluded
    in every profile. Finds the newest complete VODKA_BUILD_ID pair for Git HEAD,
    allowing only changes to this packer, its tests and the root .gitignore since the build.
    Runtime inputs and dist default to sibling directories of this checkout.
    -VickiExePath and -LauncherExePath can pin candidates but must still match.
#>
param(
    [string]$RuntimeDir,
    [string]$OutputPath,
    [Alias('VodkaExePath')][string]$VickiExePath,
    [string]$LauncherExePath,
    [ValidateSet('Lean', 'Full', 'CoreOnly')]
    [string]$Profile = 'Lean',
    [switch]$Full,
    [switch]$CoreOnly,
    [switch]$IncludeShaderCache,
    [switch]$IncludeSaves,
    [switch]$IncludeUserKeymap
)

$ErrorActionPreference = 'Stop'

if ($Full -and $CoreOnly) {
    throw 'Cannot specify both -Full and -CoreOnly.'
}
if ($Full) { $Profile = 'Full' }
elseif ($CoreOnly) { $Profile = 'CoreOnly' }

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$vodkaRepo = Split-Path -Parent $PSScriptRoot
$workspace = Split-Path -Parent $vodkaRepo
if (-not $RuntimeDir) { $RuntimeDir = Join-Path $workspace 'vodka-runtime' }
if (-not $OutputPath) { $OutputPath = Join-Path $workspace 'dist\vicki-share-amd-nvidia.zip' }

$RuntimeDir = (Resolve-Path -LiteralPath $RuntimeDir).Path

. (Join-Path $PSScriptRoot 'vodka-share-inputs.ps1')
$head = & git -C $vodkaRepo rev-parse --verify HEAD
if ($LASTEXITCODE -ne 0 -or $head -notmatch '^[a-f0-9]{40}$') { throw 'Cannot determine VIcki Git HEAD.' }
$build = Resolve-ShareBuild $vodkaRepo $RuntimeDir $head $VickiExePath $LauncherExePath
$resolvedVodkaExe = $build.Core
$resolvedLauncherExe = $build.Launcher
$shaders = Resolve-ShareShaders $vodkaRepo $RuntimeDir
Write-Host "Build ID: $($build.Id)"
Write-Host "Runtime:  $resolvedVodkaExe"
Write-Host "Launcher: $resolvedLauncherExe"
Write-Host "Shaders:  $($shaders.Root) ($($shaders.Names.Count) files)"

$requiredPaths = @('SDL3.dll', 'bindings.ini', 'D3D12')
if ($Profile -ne 'CoreOnly') {
    $requiredPaths += @('dlss', 'dlss\nvngx_dlss.dll', 'fsr')
}
foreach ($req in $requiredPaths) {
    $fullReqPath = Join-Path $RuntimeDir $req
    if (-not (Test-Path -LiteralPath $fullReqPath)) {
        throw "Missing required runtime path: $fullReqPath"
    }
}

$vodkaKeymapPath = Join-Path $vodkaRepo 'launcher\public\keymap-vodka-pc.xml'
if (-not $IncludeUserKeymap -and -not (Test-Path -LiteralPath $vodkaKeymapPath)) {
    throw "Missing VIcki PC keymap preset: $vodkaKeymapPath"
}

$outDir = Split-Path -Parent $OutputPath
if ($outDir -and -not (Test-Path -LiteralPath $outDir)) {
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
}
$tmpPath = "$OutputPath.tmp"
if (Test-Path -LiteralPath $tmpPath) {
    Remove-Item -LiteralPath $tmpPath -Force
}

$utf8NoBom = [System.Text.UTF8Encoding]::new($false)
$script:EntryCount = 0
$script:UncompressedBytes = [int64]0

function Add-FileEntry {
    param(
        [System.IO.Compression.ZipArchive]$Archive,
        [string]$SourcePath,
        [string]$EntryPath
    )
    $entryName = $EntryPath.Replace('\', '/')
    $info = Get-Item -LiteralPath $SourcePath
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
        $Archive,
        $SourcePath,
        $entryName,
        [System.IO.Compression.CompressionLevel]::Optimal
    ) | Out-Null
    $script:EntryCount++
    $script:UncompressedBytes += $info.Length
}

function Add-TextEntry {
    param(
        [System.IO.Compression.ZipArchive]$Archive,
        [string]$EntryPath,
        [string]$Text
    )
    $entryName = $EntryPath.Replace('\', '/')
    $crlf = ($Text -replace "`r?`n", "`r`n")
    $bytes = $utf8NoBom.GetBytes($crlf)
    $entry = $Archive.CreateEntry($entryName, [System.IO.Compression.CompressionLevel]::Optimal)
    $stream = $entry.Open()
    try {
        $stream.Write($bytes, 0, $bytes.Length)
    } finally {
        $stream.Dispose()
    }
    $script:EntryCount++
    $script:UncompressedBytes += $bytes.Length
}

function Add-LfFileEntry {
    param(
        [System.IO.Compression.ZipArchive]$Archive,
        [string]$SourcePath,
        [string]$EntryPath,
        [switch]$Executable
    )
    $entryName = $EntryPath.Replace('\', '/')
    $raw = [System.IO.File]::ReadAllText($SourcePath, [System.Text.Encoding]::UTF8)
    $lf = ($raw -replace "`r`n", "`n" -replace "`r", "`n")
    $bytes = $utf8NoBom.GetBytes($lf)
    $entry = $Archive.CreateEntry($entryName, [System.IO.Compression.CompressionLevel]::Optimal)
    if ($Executable) {
        $entry.ExternalAttributes = 0x81ED0000
    } else {
        $entry.ExternalAttributes = 0x81A40000
    }
    $stream = $entry.Open()
    try {
        $stream.Write($bytes, 0, $bytes.Length)
    } finally {
        $stream.Dispose()
    }
    $script:EntryCount++
    $script:UncompressedBytes += $bytes.Length
}

function Add-DirectoryFiles {
    param(
        [System.IO.Compression.ZipArchive]$Archive,
        [string]$SourceDir,
        [string]$EntryPrefix,
        [string[]]$ExcludeFileNames = @()
    )
    # Never follow links or include mod payloads nested in an allowed directory.
    if ((Get-Item -LiteralPath $SourceDir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Linked package directory: $SourceDir"
    }
    foreach ($item in Get-ChildItem -LiteralPath $SourceDir -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint -or
            $item.Name -match '^(mods?|plugins|vickimod(?:[-_.].*)?|vicki\.mods)$|\.asi($|\.)|\.vickimod(?:\.|$)' -or
            $item.Name -in $ExcludeFileNames) { continue }
        $entry = "$EntryPrefix/$($item.Name)"
        if ($item.PSIsContainer) {
            Add-DirectoryFiles $Archive $item.FullName $entry $ExcludeFileNames
        } else {
            Add-FileEntry $Archive $item.FullName $entry
        }
    }
}

$portableConfigurePs1 = @'
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSScriptRoot
$gameDirFile = Join-Path $here 'game-dir.txt'

Write-Host 'VIcki Game Folder Setup' -ForegroundColor Cyan
Write-Host 'Paste the folder path containing game_scarlett_master.exe (without quotes).'
$inputPath = (Read-Host 'Game folder path').Trim().Trim('"')
if (-not $inputPath) {
    Write-Host 'Cancelled: empty path.' -ForegroundColor Yellow
    exit 1
}
$exePath = Join-Path $inputPath 'game_scarlett_master.exe'
if (-not (Test-Path -LiteralPath $exePath)) {
    Write-Host "ERROR: Could not find game_scarlett_master.exe in: $inputPath" -ForegroundColor Red
    exit 1
}

[System.IO.File]::WriteAllText($gameDirFile, "$inputPath`r`n", [System.Text.UTF8Encoding]::new($false))
Write-Host "Saved $gameDirFile -> $inputPath" -ForegroundColor Green
'@

$portableLaunchPs1 = @'
param(
    [ValidateSet('series-x', 'series-s')]
    [string]$Console = 'series-x',
    [switch]$NoRt,
    [switch]$PrepareShaders,
    [switch]$Intro
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $here 'vicki.exe'
$gameDirFile = Join-Path $here 'game-dir.txt'

if (-not (Test-Path -LiteralPath $exe)) { throw "Missing vicki.exe at $exe" }
if (-not (Test-Path -LiteralPath $gameDirFile)) {
    throw "Missing game-dir.txt. Run configure.cmd or use vicki-launcher.exe first."
}

$gameDir = (Get-Content -LiteralPath $gameDirFile -First 1 -ErrorAction Stop).Trim().Trim('"')
if (-not $gameDir -or $gameDir -like '*REPLACE_WITH_YOUR_GAME_FOLDER_PATH*') {
    throw "game-dir.txt is not configured yet. Run configure.cmd or edit game-dir.txt."
}

$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path -LiteralPath $title)) {
    throw "Missing game_scarlett_master.exe at $title"
}

$ErrorActionPreference = 'Continue'
& $exe nvprofile | Out-Null
$nvCode = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
if ($nvCode -eq 2) {
    Write-Host '[VIcki] Registering NVIDIA shader heap profile (one-time UAC prompt)...' -ForegroundColor Yellow
    $p = Start-Process -FilePath $exe -ArgumentList 'nvprofile' -WorkingDirectory $here -Verb RunAs -Wait -PassThru
    if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3) {
        Write-Host "[VIcki] Warning: nvprofile exited with code $($p.ExitCode)." -ForegroundColor Red
    }
}

$env:LARP_GAME_DIR = $gameDir
$env:LARP_CACHE_DIR = Join-Path $here 'cache'
$env:LARP_DATA_DIR = Join-Path $here 'data'
$env:LARP_SHADER_REPLACE = Join-Path $here 'shader-replace'
$env:LARP_MNK_BINDINGS = Join-Path $here 'bindings.ini'
$env:LARP_DLSS_PATH = Join-Path $here 'dlss'
$env:LARP_FSR_PATH = Join-Path $here 'fsr'
$env:LARP_XESS_PATH = Join-Path $here 'xess'
$streamlineDir = Join-Path $here 'streamline'
if (Test-Path -LiteralPath (Join-Path $streamlineDir 'sl.interposer.dll')) {
    $env:LARP_STREAMLINE_DIR = $streamlineDir
}
$mfgDll = Join-Path $here 'mfg\MFGUnlocker.dll'
if (Test-Path -LiteralPath $mfgDll) {
    $env:LARP_MFG_UNLOCKER = $mfgDll
}
if ($NoRt) {
    $env:LARP_RT = 'off'
}

$logs = Join-Path $here 'logs'
New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR, $env:LARP_DATA_DIR, $logs | Out-Null

if ($PrepareShaders) {
    Set-Location $here
    Write-Host "[VIcki] Preparing shaders for: $gameDir"
    & $exe prepare-shaders $gameDir
    exit $LASTEXITCODE
}

$log = Join-Path $logs 'play.log'
$argsList = @('run', $title, '--execute', '--console', $Console, '--')
if (-not $Intro) {
    $argsList += '-skipToIIS'
}

Set-Location $here
Write-Host "[VIcki] game: $title ($Console)"
Write-Host "[VIcki] log:  $log"
$p = Start-Process -FilePath $exe -ArgumentList $argsList -NoNewWindow -PassThru `
    -RedirectStandardOutput $log -RedirectStandardError "$log.err"
$null = $p.Handle
$p.WaitForExit()
if (Test-Path -LiteralPath "$log.err") {
    Get-Content -LiteralPath "$log.err" | Add-Content -LiteralPath $log
    Remove-Item -LiteralPath "$log.err" -Force
}
Write-Host "[VIcki] exit $($p.ExitCode)"
exit $p.ExitCode
'@

function New-VodkaCmd {
    param([string]$Args = '')
    return @"
@echo off
setlocal
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\portable-launch.ps1" $Args %*
if errorlevel 1 (
    echo.
    pause
)
endlocal
"@
}

$vodkaInfo = Get-Item -LiteralPath $resolvedVodkaExe
$vodkaSha256 = (Get-FileHash -LiteralPath $resolvedVodkaExe -Algorithm SHA256).Hash
$launcherInfo = Get-Item -LiteralPath $resolvedLauncherExe
$launcherSha256 = (Get-FileHash -LiteralPath $resolvedLauncherExe -Algorithm SHA256).Hash

$branch = & git -C $vodkaRepo rev-parse --abbrev-ref HEAD
$commit = & git -C $vodkaRepo rev-parse --short $build.Commit
$cnt = & git -C $vodkaRepo rev-list --count $build.Commit

$buildTxt = @"
VIcki custom pack (Windows AMD + NVIDIA, Linux/Proton)
Profile: $Profile
Built/Packaged: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')
Repo: $branch @ $commit
Build: #$cnt
Build ID: $($build.Id)
Packager commit: $head
Shader pack SHA-256: $($shaders.Fingerprint)
Mods: excluded
vicki.exe size: $($vodkaInfo.Length) bytes | SHA-256: $vodkaSha256
vicki-launcher.exe size: $($launcherInfo.Length) bytes | SHA-256: $launcherSha256
"@

$readmeFirst = @"
VIcki SHARE PACKAGE (AMD + NVIDIA)
==================================

1. REQUIREMENTS
   - You need your own copy of the game dump containing:
     game_scarlett_master.exe (build 1.0.2.1) + all game .rpf/asset files.
   - Do NOT merge vicki-runtime\ into your game folder. Put both side-by-side
     on an SSD outside C:\Program Files.

2. QUICK START (RECOMMENDED - GUI LAUNCHER)
   - Double-click vicki-launcher.exe.
   - Select your game folder (containing game_scarlett_master.exe).
   - Click Prepare Shaders, adjust Settings -> Mouse & Keyboard if desired, and Play!
   - Optional runtime variations (Intel XeSS, RTX 20/30 DLSS INT8, Experimental DLSS 5
     Neural Rendering) can be installed anytime via vicki-launcher.exe -> System -> Runtimes.

3. NATIVE PC KEYBOARD & MOUSE + DUALSENSE
   - Native PC KBM (native_kbm = on) is enabled out of the box with the 0-conflict
     VIcki PC preset (keymappings.xml) and dynamic vector key/mouse prompts.
   - Open vicki-launcher.exe -> Settings -> Mouse & Keyboard for the full 933-action
     visual Keymap Configurator (VIcki PC, VIcki PC TKL, GTA V PC, Flight Mouse, etc.).
   - DualSense over USB supports controller speaker audio, adaptive triggers, and HD haptics.

4. OPTIONAL PORTABLE CLI LAUNCHERS
   - configure.cmd          : Save game folder path to game-dir.txt
   - prepare-shaders.cmd    : Pre-compile shaders before playing
   - play-series-s.cmd      : Series S profile (recommended for 8-12 GB VRAM GPUs)
   - play-series-s-no-rt.cmd: Series S + Ray Tracing OFF
   - play-vicki.cmd         : Series X profile (10-16+ GB VRAM GPUs)
   - play-no-rt.cmd         : Series X + Ray Tracing OFF

See README-SETUP.md (and linux\README.md) for the full guide.
"@

$archive = [System.IO.Compression.ZipFile]::Open($tmpPath, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    $prefix = 'vicki-runtime'

    # Core binaries
    Add-FileEntry -Archive $archive -SourcePath $resolvedVodkaExe -EntryPath "$prefix/vicki.exe"
    Add-FileEntry -Archive $archive -SourcePath $resolvedLauncherExe -EntryPath "$prefix/vicki-launcher.exe"
    Add-FileEntry -Archive $archive -SourcePath (Join-Path $RuntimeDir 'SDL3.dll') -EntryPath "$prefix/SDL3.dll"

    # Root configs & docs
    Add-FileEntry -Archive $archive -SourcePath (Join-Path $RuntimeDir 'bindings.ini') -EntryPath "$prefix/bindings.ini"
    if ($IncludeUserKeymap -and (Test-Path -LiteralPath (Join-Path $RuntimeDir 'keymappings.xml'))) {
        Add-FileEntry -Archive $archive -SourcePath (Join-Path $RuntimeDir 'keymappings.xml') -EntryPath "$prefix/keymappings.xml"
    } else {
        Add-FileEntry -Archive $archive -SourcePath $vodkaKeymapPath -EntryPath "$prefix/keymappings.xml"
    }

    # Ship the checkout's release files, not copies left by an older install.
    $repoFiles = [ordered]@{
        'CHANGELOG.md' = 'CHANGELOG.md'
        'LICENSE' = 'LICENSE'
        'README.md' = 'README.md'
        'scripts/get-runtimes.ps1' = 'scripts/get-runtimes.ps1'
        'licenses/Archivo-OFL.txt' = 'crates/larp-overlay/assets/OFL.txt'
        'licenses/VISE-asset-mods.txt' = 'docs/asset-mods-notice.txt'
        'licenses/D3D12MA-LICENSE.txt' = 'crates/larp-gpu/d3d12ma/LICENSE.txt'
        'licenses/D3D12MA-NOTICES.txt' = 'crates/larp-gpu/d3d12ma/NOTICES.txt'
        'licenses/NIS-LICENSE.txt' = 'crates/larp-gpu/src/nis/LICENSE.txt'
        'licenses/VI-Ultrawide-CREDITS.txt' = 'crates/larp-ultrawide/CREDITS.txt'
    }
    foreach ($dest in $repoFiles.Keys) {
        Add-FileEntry $archive (Join-Path $vodkaRepo $repoFiles[$dest]) "$prefix/$dest"
    }
    foreach ($doc in @('LICENSE.txt', 'sdl3-license.txt')) {
        $p = Join-Path $RuntimeDir $doc
        if (Test-Path -LiteralPath $p) {
            Add-FileEntry -Archive $archive -SourcePath $p -EntryPath "$prefix/$doc"
        }
    }
    $readmeSetupPath = Join-Path $workspace 'dist\README-SETUP.md'
    if (Test-Path -LiteralPath $readmeSetupPath) {
        Add-FileEntry -Archive $archive -SourcePath $readmeSetupPath -EntryPath "$prefix/README-SETUP.md"
    }

    # Clean portable settings.ini (Native PC KBM enabled without monitor-specific overrides)
    $cleanSettingsIni = @"
native_kbm = on
prompts = auto
"@
    Add-TextEntry -Archive $archive -EntryPath "$prefix/data/7952987A/settings.ini" -Text $cleanSettingsIni

    # Required runtime subdirectories (explicit allowlist by profile)
    foreach ($name in $shaders.Names) {
        Add-FileEntry $archive (Join-Path $shaders.Root $name) "$prefix/shader-replace/$name"
    }
    $subDirs = @('D3D12', 'ultrawide')
    if ($Profile -ne 'CoreOnly') { $subDirs += 'dlss', 'fsr', 'streamline', 'mfg' }
    if ($Profile -eq 'Full') { $subDirs += 'dlss-int8', 'xess' }
    foreach ($subDir in $subDirs) {
        $dirPath = Join-Path $RuntimeDir $subDir
        if (Test-Path -LiteralPath $dirPath) {
            $excludeFiles = if ($Profile -eq 'Lean' -and $subDir -eq 'dlss') { @('nvngx_dlssnr.dll') } else { @() }
            Add-DirectoryFiles -Archive $archive -SourceDir $dirPath -EntryPrefix "$prefix/$subDir" -ExcludeFileNames $excludeFiles
        }
    }

    # Portable CLI helpers
    Add-TextEntry -Archive $archive -EntryPath "$prefix/scripts/configure-game-dir.ps1" -Text $portableConfigurePs1
    Add-TextEntry -Archive $archive -EntryPath "$prefix/scripts/portable-launch.ps1" -Text $portableLaunchPs1
    Add-TextEntry -Archive $archive -EntryPath "$prefix/game-dir.txt" -Text "C:\REPLACE_WITH_YOUR_GAME_FOLDER_PATH_CONTAINING_game_scarlett_master.exe`r`n"
    Add-TextEntry -Archive $archive -EntryPath "$prefix/configure.cmd" -Text "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0scripts\configure-game-dir.ps1`"`r`npause`r`n"
    Add-TextEntry -Archive $archive -EntryPath "$prefix/play-vicki.cmd" -Text (New-VodkaCmd -Args '-Console series-x')
    Add-TextEntry -Archive $archive -EntryPath "$prefix/play-series-s.cmd" -Text (New-VodkaCmd -Args '-Console series-s')
    Add-TextEntry -Archive $archive -EntryPath "$prefix/play-series-s-no-rt.cmd" -Text (New-VodkaCmd -Args '-Console series-s -NoRt')
    Add-TextEntry -Archive $archive -EntryPath "$prefix/play-no-rt.cmd" -Text (New-VodkaCmd -Args '-Console series-x -NoRt')
    Add-TextEntry -Archive $archive -EntryPath "$prefix/prepare-shaders.cmd" -Text (New-VodkaCmd -Args '-PrepareShaders')

    # Linux Proton runtime scripts (pure LF, 0755 on *.sh)
    Add-LfFileEntry $archive "$vodkaRepo\linux\README.md" "$prefix/linux/README.md"
    foreach ($shFile in @('common.sh', 'setup.sh', 'run.sh')) {
        Add-LfFileEntry $archive "$vodkaRepo\linux\$shFile" "$prefix/linux/$shFile" -Executable
    }

    Add-TextEntry -Archive $archive -EntryPath "$prefix/BUILD.txt" -Text $buildTxt
    Add-TextEntry -Archive $archive -EntryPath "$prefix/README-FIRST.txt" -Text $readmeFirst

    # Optional vendor-neutral shader translation cache
    if ($IncludeShaderCache) {
        $shadersDir = Join-Path $RuntimeDir 'cache\shaders'
        if (Test-Path -LiteralPath $shadersDir) {
            Add-DirectoryFiles -Archive $archive -SourceDir $shadersDir -EntryPrefix "$prefix/cache/shaders"
        }
        foreach ($idx in @('created-pipelines.bin', 'created-shaders.bin', 'drawn-pipelines.txt', 'quad-pipelines.txt')) {
            $p = Join-Path $RuntimeDir "cache\pipelines\$idx"
            if (Test-Path -LiteralPath $p) {
                Add-FileEntry -Archive $archive -SourcePath $p -EntryPath "$prefix/cache/pipelines/$idx"
            }
        }
    }

    # Optional saves only
    if ($IncludeSaves) {
        $savesDir = Join-Path $RuntimeDir 'data\7952987A\saves'
        if (Test-Path -LiteralPath $savesDir) {
            Add-DirectoryFiles -Archive $archive -SourceDir $savesDir -EntryPrefix "$prefix/data/7952987A/saves"
        }
    }
} finally {
    $archive.Dispose()
}

Move-Item -LiteralPath $tmpPath -Destination $OutputPath -Force

$zipInfo = Get-Item -LiteralPath $OutputPath
$zipSha256 = (Get-FileHash -LiteralPath $OutputPath -Algorithm SHA256).Hash
$rawMB = [math]::Round($script:UncompressedBytes / 1MB, 2)
$zipMB = [math]::Round($zipInfo.Length / 1MB, 2)

Write-Host "Created: $OutputPath (Profile: $Profile)" -ForegroundColor Green
Write-Host "Entries: $($script:EntryCount) | Uncompressed: $rawMB MB | Zip: $zipMB MB ($($zipInfo.Length) bytes)"
Write-Host "SHA-256: $zipSha256"
