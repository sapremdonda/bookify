<#
.SYNOPSIS
  Build a release and package it:
    dist\Bookify\                 portable folder (bookify.exe, pdfium.dll, licenses)
    dist\Bookify-windows-x64.zip  portable zip (also what the in-app updater downloads)
    dist\Bookify-Setup-x64.exe    installer wizard (Inno Setup 6)

.PARAMETER SkipInstaller
  Only build the folder and zip (e.g. when Inno Setup isn't installed).

.NOTES
  Inno Setup: https://jrsoftware.org/isdl.php  (or: winget install JRSoftware.InnoSetup)
  Set BOOKIFY_BUILD=<n> to stamp a build number into the exe and installer.
#>
param([switch]$SkipInstaller)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo build --release --locked -p bookify
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    $out = Join-Path $root "dist\Bookify"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    Copy-Item "target\release\bookify.exe" $out -Force
    $dll = "vendor\pdfium\bin\pdfium.dll"
    if (-not (Test-Path $dll)) { & (Join-Path $PSScriptRoot "fetch-pdfium.ps1") }
    Copy-Item $dll $out -Force
    Copy-Item "vendor\pdfium\LICENSE" (Join-Path $out "PDFIUM-LICENSE.txt") -Force -ErrorAction SilentlyContinue

    $zip = Join-Path $root "dist\Bookify-windows-x64.zip"
    if (Test-Path $zip) { Remove-Item $zip }
    Compress-Archive -Path $out -DestinationPath $zip
    Write-Host "Portable build: $zip"

    if ($SkipInstaller) { return }

    $iscc = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
    if (-not $iscc) {
        $iscc = @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    }
    if (-not $iscc) { throw "Inno Setup 6 (ISCC.exe) not found. Install it or pass -SkipInstaller." }

    $version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
    $build = if ($env:BOOKIFY_BUILD) { $env:BOOKIFY_BUILD } else { "0" }
    & $iscc "/DAppVersion=$version" "/DAppBuild=$build" "/DPayloadDir=$out" "/DOutputDir=$(Join-Path $root 'dist')" "installer\bookify.iss"
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }
    Write-Host "Installer: $(Join-Path $root 'dist\Bookify-Setup-x64.exe')"
} finally {
    Pop-Location
}
