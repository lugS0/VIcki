# The runner's Windows SDK can change DXC without changing its bin directory.
# Use a fresh directory so the compiler loads the matching DLLs beside it.
param([Parameter(Mandatory)][string]$Destination)

$ErrorActionPreference = 'Stop'
$sdk = '10.0.26100.7705'
$version = '1.8.2502.11'
$sha256 = 'ff455660bee071a744715a9665666fa29c07681579d3d815959a9eec5a556424'
$url = "https://api.nuget.org/v3-flatcontainer/microsoft.windows.sdk.cpp/$sdk/microsoft.windows.sdk.cpp.$sdk.nupkg"

$dir = (New-Item -ItemType Directory -Path $Destination).FullName
$package = Join-Path $dir 'sdk.nupkg'
Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $package -TimeoutSec 300
if ((Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash -ne $sha256) {
    throw "SHA-256 mismatch for Microsoft.Windows.SDK.CPP $sdk."
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($package)
try {
    foreach ($name in 'dxc.exe', 'dxcompiler.dll', 'dxil.dll') {
        $entry = $archive.GetEntry("c/bin/10.0.26100.0/x64/$name")
        if (!$entry) { throw "Missing x64 $name in Microsoft.Windows.SDK.CPP $sdk." }
        $path = Join-Path $dir $name
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $path)
        $actual = (Get-Item -LiteralPath $path).VersionInfo.FileVersion
        if ($actual -ne $version) { throw "Expected $name $version, found '$actual'." }
    }
} finally {
    $archive.Dispose()
}

Remove-Item -LiteralPath $package
Join-Path $dir 'dxc.exe'
