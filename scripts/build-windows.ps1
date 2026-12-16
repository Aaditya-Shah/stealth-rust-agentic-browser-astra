<#
.SYNOPSIS
  Builds Aster natively on Windows with the MSVC toolchain.

.DESCRIPTION
  Runs `cargo build --release`, then copies WebView2Loader.dll (which aster.exe imports) from the
  webview2-com-sys build output next to aster.exe, so the exe can be started straight from the
  target folder.

  Prerequisites (one time):
    1. Visual Studio 2022 Build Tools (or Visual Studio) with the
       "Desktop development with C++" workload (MSVC compiler, Windows SDK, rc.exe).
    2. Rust from https://rustup.rs (default host: x86_64-pc-windows-msvc).
    3. The Microsoft Edge WebView2 Runtime (built into Windows 11).

.PARAMETER Package
  Also assembles dist\Aster-<version>-windows-<arch>\ and zips it.

.PARAMETER Run
  Starts aster.exe after building.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
  powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Package
  powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Run
#>
[CmdletBinding()]
param(
    [switch]$Package,
    [switch]$Run
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$Root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Manifest = Join-Path $Root 'Cargo.toml'

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'cargo was not found. Install Rust from https://rustup.rs and open a new terminal.'
}

# Target dir: CARGO_TARGET_DIR if set (cargo resolves a relative one against the current
# folder), else <repo>\target.
if ($env:CARGO_TARGET_DIR) {
    if ([System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) {
        $TargetDir = $env:CARGO_TARGET_DIR
    } else {
        $TargetDir = Join-Path (Get-Location).Path $env:CARGO_TARGET_DIR
    }
} else {
    $TargetDir = Join-Path $Root 'target'
}

# Version from the [package] section of Cargo.toml.
$Version = $null
$inPackage = $false
foreach ($line in Get-Content $Manifest) {
    if ($line -match '^\s*\[') { $inPackage = ($line.Trim() -eq '[package]') }
    elseif ($inPackage -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $Version = $Matches[1]; break }
}
if (-not $Version) { throw "Could not read the package version from $Manifest" }

# Folder name of the WebView2 loader that matches the Rust host toolchain (what cargo builds for).
$HostLine = (& rustc -vV | Select-String '^host:').ToString()
switch -Wildcard ($HostLine) {
    '*aarch64*' { $Arch = 'arm64' }
    '*i686*'    { $Arch = 'x86' }
    default     { $Arch = 'x64' }
}

Write-Host "==> Building Aster $Version (target dir: $TargetDir)"
& cargo build --release --manifest-path $Manifest
if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit code $LASTEXITCODE)" }

$ReleaseDir = Join-Path $TargetDir 'release'
$Exe = Join-Path $ReleaseDir 'aster.exe'
if (-not (Test-Path $Exe)) { throw "Build finished but $Exe is missing" }

# webview2-com-sys copies the SDK's loaders to target\release\build\webview2-com-sys-<hash>\out\<arch>\.
# There can be several such folders over time: take the newest.
$Loader = Get-ChildItem -Path (Join-Path $ReleaseDir 'build') -Directory -Filter 'webview2-com-sys-*' -ErrorAction SilentlyContinue |
    ForEach-Object { Join-Path $_.FullName "out\$Arch\WebView2Loader.dll" } |
    Where-Object { Test-Path $_ } |
    ForEach-Object { Get-Item $_ } |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $Loader) { throw "WebView2Loader.dll ($Arch) not found under $ReleaseDir\build\webview2-com-sys-*\out\$Arch\" }

Copy-Item $Loader.FullName (Join-Path $ReleaseDir 'WebView2Loader.dll') -Force
Write-Host "==> $Exe"
Write-Host "    WebView2Loader.dll copied next to it"

if ($Package) {
    $Name = "Aster-$Version-windows-$Arch"
    $Dist = Join-Path $Root 'dist'
    $Out = Join-Path $Dist $Name
    $Zip = Join-Path $Dist "$Name.zip"
    Write-Host "==> Packaging $Zip"
    New-Item -ItemType Directory -Force -Path $Dist | Out-Null
    if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
    if (Test-Path $Zip) { Remove-Item -Force $Zip }
    New-Item -ItemType Directory -Path $Out | Out-Null
    Copy-Item $Exe (Join-Path $Out 'aster.exe')
    Copy-Item $Loader.FullName (Join-Path $Out 'WebView2Loader.dll')
    @"
Aster $Version for Windows ($Arch)

Requirements: Windows 10 or 11 with the Microsoft Edge WebView2 Runtime
(built into Windows 11; for Windows 10 see
https://developer.microsoft.com/microsoft-edge/webview2/).

Run: extract the zip and start aster.exe. Keep WebView2Loader.dll next to it.
Windows SmartScreen may warn because the program is not code-signed:
click "More info", then "Run anyway".

Your data (settings, history, bookmarks, session, website data, extensions):
%LOCALAPPDATA%\Aster

Aster: all rights reserved, no open-source license chosen yet.
WebView2Loader.dll: Copyright (c) Microsoft Corporation, redistributed under the
WebView2 SDK license.
"@ | Set-Content -Encoding UTF8 (Join-Path $Out 'README-WINDOWS.txt')
    Compress-Archive -Path $Out -DestinationPath $Zip
    Get-ChildItem $Out | Format-Table Name, Length -AutoSize
    Write-Host "==> $Zip ($((Get-Item $Zip).Length) bytes)"
}

if ($Run) {
    Write-Host '==> Starting Aster'
    Start-Process -FilePath $Exe -WorkingDirectory $ReleaseDir
}
