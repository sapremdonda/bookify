<#
.SYNOPSIS
  Build a release and assemble a portable folder: dist\Bookify\{bookify.exe, pdfium.dll}.
#>
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo build --release -p bookify
    $out = Join-Path $root "dist\Bookify"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    Copy-Item "target\release\bookify.exe" $out -Force
    $dll = "vendor\pdfium\bin\pdfium.dll"
    if (-not (Test-Path $dll)) { & (Join-Path $PSScriptRoot "fetch-pdfium.ps1") }
    Copy-Item $dll $out -Force
    Copy-Item "vendor\pdfium\LICENSE" (Join-Path $out "PDFIUM-LICENSE.txt") -Force -ErrorAction SilentlyContinue
    Write-Host "Portable build ready in $out"
} finally {
    Pop-Location
}
