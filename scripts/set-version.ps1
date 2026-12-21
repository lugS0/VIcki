#requires -Version 5.1
<#
.SYNOPSIS
Check version metadata, or synchronize the Six version and prepare a changelog heading.
.EXAMPLE
.\scripts\set-version.ps1 -Check
.EXAMPLE
.\scripts\set-version.ps1 1.0.0-rc.2
#>
[CmdletBinding(DefaultParameterSetName='Check')]
param(
    [Parameter(Mandatory, Position=0, ParameterSetName='Set')]
    [string]$Version,
    [Parameter(ParameterSetName='Check')]
    [switch]$Check
)
$ErrorActionPreference = 'Stop'
$argument = if ($PSCmdlet.ParameterSetName -eq 'Set') { $Version } else { '--check' }
& python -I -B (Join-Path $PSScriptRoot 'set_version.py') $argument
if ($LASTEXITCODE -ne 0) { throw 'Six VODKA version check or synchronization failed.' }
