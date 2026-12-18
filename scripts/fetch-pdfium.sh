#!/usr/bin/env bash
# Download a prebuilt PDFium into vendor/pdfium (Linux / macOS development).
# usage: scripts/fetch-pdfium.sh [build-number|latest]
set -euo pipefail
build="${1:-latest}"
root="$(cd "$(dirname "$0")/.." && pwd)"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)  asset=pdfium-linux-x64.tgz ;;
  Linux-aarch64) asset=pdfium-linux-arm64.tgz ;;
  Darwin-arm64)  asset=pdfium-mac-arm64.tgz ;;
  Darwin-x86_64) asset=pdfium-mac-x64.tgz ;;
  *) echo "unsupported platform" >&2; exit 1 ;;
esac
if [ "$build" = latest ]; then
  url="https://github.com/bblanchon/pdfium-binaries/releases/latest/download/$asset"
else
  url="https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$build/$asset"
fi
mkdir -p "$root/vendor/pdfium"
curl -fsSL "$url" | tar -xz -C "$root/vendor/pdfium"
echo "Installed PDFium into $root/vendor/pdfium ($(tr '\n' ' ' < "$root/vendor/pdfium/VERSION"))"
