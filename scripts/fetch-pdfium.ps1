<#
.SYNOPSIS
  Download a prebuilt PDFium (bblanchon/pdfium-binaries) into vendor\pdfium.

.DESCRIPTION
  Bookify loads pdfium.dll at runtime. `cargo run` finds it in vendor\pdfium\bin
  (see .cargo\config.toml); release builds look next to bookify.exe.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\fetch-pdfium.ps1
  powershell -ExecutionPolicy Bypass -File scripts\fetch-pdfium.ps1 -Build 8206
#>
param(
    # Chromium build number of the pdfium-binaries release, or "latest".
    [string]$Build = "latest",
    # x64 | arm64 | x86
    [string]$Arch = "x64"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root "vendor\pdfium"
$asset = "pdfium-win-$Arch.tgz"
$url = if ($Build -eq "latest") {
    "https://github.com/bblanchon/pdfium-binaries/releases/latest/download/$asset"
} else {
    "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$Build/$asset"
}

New-Item -ItemType Directory -Force -Path $dest | Out-Null
$archive = Join-Path $env:TEMP $asset
Write-Host "Downloading $url"
Invoke-WebRequest -Uri $url -OutFile $archive -UseBasicParsing
# tar.exe ships with Windows 10 1803+.
tar -xzf $archive -C $dest
Remove-Item $archive

$dll = Join-Path $dest "bin\pdfium.dll"
if (-not (Test-Path $dll)) { throw "pdfium.dll not found in the archive" }
Write-Host "PDFium $(Get-Content (Join-Path $dest 'VERSION') -Raw)".Trim()
Write-Host "Installed $dll"
