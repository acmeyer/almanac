#!/usr/bin/env bash
# Downloads the PDFium library pinned in engine/PDFIUM for this machine, checks its checksum,
# and puts it in engine/bin/ next to the engine. On a Mac, `--target x86_64-apple-darwin` or
# `--target aarch64-apple-darwin` gets the build for the other kind of Mac.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=PDFIUM
. "$here/PDFIUM"

system="$(uname -s)-$(uname -m)"
if [[ "${1:-}" == "--target" ]]; then
  case "${2:-}" in
    aarch64-apple-darwin) system=Darwin-arm64 ;;
    x86_64-apple-darwin) system=Darwin-x86_64 ;;
    *) echo "--target takes aarch64-apple-darwin or x86_64-apple-darwin." >&2; exit 2 ;;
  esac
fi
case "$system" in
  Darwin-arm64) platform=mac_arm64; lib=lib/libpdfium.dylib ;;
  Darwin-x86_64) platform=mac_x64; lib=lib/libpdfium.dylib ;;
  Linux-x86_64) platform=linux_x64; lib=lib/libpdfium.so ;;
  Linux-aarch64) platform=linux_arm64; lib=lib/libpdfium.so ;;
  MINGW*-x86_64|MSYS*-x86_64|CYGWIN*-x86_64) platform=win_x64; lib=bin/pdfium.dll ;;
  MINGW*-aarch64|MSYS*-aarch64) platform=win_arm64; lib=bin/pdfium.dll ;;
  *) echo "No PDFium build for $system" >&2; exit 1 ;;
esac
want_var="PDFIUM_SHA256_$platform"
want="${!want_var}"
asset="pdfium-${platform/_/-}.tgz"
url="https://github.com/bblanchon/pdfium-binaries/releases/download/$PDFIUM_TAG/$asset"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --retry 3 -o "$tmp/$asset" "$url"
got="$( (command -v sha256sum >/dev/null && sha256sum "$tmp/$asset" || shasum -a 256 "$tmp/$asset") | cut -d' ' -f1)"
if [[ "$got" != "$want" ]]; then
  echo "Checksum mismatch for $asset: got $got, expected $want" >&2
  exit 1
fi
tar -xzf "$tmp/$asset" -C "$tmp" "$lib" LICENSE licenses
# Keep the exact notices from this platform's verified archive, including PDFium's
# dependencies. A single file also replaces the old set when a library is removed.
(
  cd "$tmp"
  export LC_ALL=C
  test -s licenses/pdfium.txt
  for notice in LICENSE licenses/*; do
    printf '=== %s ===\n\n' "$notice"
    cat "$notice"
    printf '\n\n'
  done
) > "$tmp/PDFIUM_LICENSES.txt"
mkdir -p "$here/bin"
cp "$tmp/$lib" "$tmp/PDFIUM_LICENSES.txt" "$here/bin/"
echo "Fetched $here/bin/$(basename "$lib") ($PDFIUM_TAG)"
