# Build the native PixelDeck app in release mode and wrap it in an NSIS installer.
# Usage: pwsh scripts/package-native.ps1 [-Version 1.2.3]
# Without -Version the installer is labelled with the version in native/Cargo.toml.
param([string]$Version)
$ErrorActionPreference = "Stop"
$native = Join-Path $PSScriptRoot "..\native"
$manifestVersion = (Select-String -Path (Join-Path $native "Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($Version -and $Version -cne $manifestVersion) {
  throw "Requested version '$Version' does not match native/Cargo.toml '$manifestVersion'"
}
$version = $manifestVersion

# GPUI compiles its Direct3D shaders with fxc.exe in release builds; find it in the Windows SDK.
if (-not $env:GPUI_FXC_PATH) {
  $sdkBin = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
  $fxc = Get-ChildItem -Path $sdkBin -Filter fxc.exe -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.Directory.Name -eq "x64" } |
    Sort-Object FullName |
    Select-Object -Last 1
  if (-not $fxc) { throw "fxc.exe was not found; install the Windows SDK or set GPUI_FXC_PATH" }
  $env:GPUI_FXC_PATH = $fxc.FullName
}

cargo build --release --manifest-path (Join-Path $native "Cargo.toml")
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$makensis = Get-Command makensis -ErrorAction SilentlyContinue
$makensisPath = if ($makensis) { $makensis.Source } else { Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe" }
if (-not (Test-Path $makensisPath)) { throw "NSIS (makensis) is not installed" }

& $makensisPath "/DVERSION=$version" (Join-Path $native "installer\pixeldeck.nsi")
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }
Write-Host "Installer: $(Join-Path $PSScriptRoot "..\target\PixelDeck-$version-setup.exe")"
