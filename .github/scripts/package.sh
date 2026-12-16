#!/usr/bin/env bash
# Gathers a release build's files into OUT, under the names the website and the app's updater
# link to (the same in every release, so "latest" links keep working):
#
#   Almanac-macOS-arm64.dmg             the app for Apple Silicon Macs, to install
#   Almanac-macOS-arm64.app.tar.gz      the same, for the updater (with .sig)
#   Almanac-macOS-x86_64.dmg            the app for Intel Macs, to install
#   Almanac-macOS-x86_64.app.tar.gz     the same, for the updater (with .sig)
#   Almanac-Windows-x64-setup.exe       installer, also used by the updater (with .sig)
#   Almanac-Linux-x86_64.AppImage       the app, also used by the updater (with .sig)
#   Almanac-Linux-amd64.deb             Debian and Ubuntu package (with .sig)
#   almanac-cli-Linux-x86_64.tar.gz     the command line on its own, with the engine and PDFium
#
# Every app carries the almanac command too; this checks that it's there.
#
#   .github/scripts/package.sh OUT                                 this machine's build
#   .github/scripts/package.sh OUT --target x86_64-apple-darwin    the Intel Mac build, made on
#                                                                  an Apple Silicon Mac
#
# Run it after engine/build.sh and `npm run bundle` in app/ (which builds the command line too),
# both with the same --target when building for the other kind of Mac.
set -euo pipefail

out="$1"
root="$(cd "$(dirname "$0")/../.." && pwd)"
triple="$(rustc -vV | sed -n 's/^host: //p')"
release="$root/target/release"
if [[ "${2:-}" == "--target" ]]; then
  triple="$3"
  release="$root/target/$triple/release"
fi
bundle="$release/bundle"
case "$triple" in
  aarch64-apple-darwin) os=macOS arch=arm64 ;;
  x86_64-apple-darwin) os=macOS arch=x86_64 ;;
  x86_64-unknown-linux-gnu) os=Linux arch=x86_64 ;;
  x86_64-pc-windows-msvc) os=Windows arch=x64 ;;
  *) echo "Almanac isn't released for $triple." >&2; exit 1 ;;
esac
mkdir -p "$out"

# The one file matching a pattern in the bundle folder, or a stop.
one() {
  local found=()
  shopt -s nullglob
  found=("$bundle"/$1)
  shopt -u nullglob
  if [[ ${#found[@]} -ne 1 ]]; then
    echo "Expected one $1 in $bundle, found ${#found[@]}." >&2
    exit 1
  fi
  printf '%s\n' "${found[0]}"
}

# Copies a bundle file (and its updater signature, when asked for) under its release name.
put() {
  local from="$1" name="$2" signed="${3:-}"
  cp "$from" "$out/$name"
  if [[ -n "$signed" ]]; then
    if [[ ! -f "$from.sig" ]]; then
      echo "$from has no updater signature: build with createUpdaterArtifacts and the signing key." >&2
      exit 1
    fi
    cp "$from.sig" "$out/$name.sig"
  fi
  echo "  $name"
}

echo "Release files for $os ($arch):"
case "$os" in
  macOS)
    put "$(one 'dmg/*.dmg')" "Almanac-macOS-$arch.dmg"
    put "$(one 'macos/*.app.tar.gz')" "Almanac-macOS-$arch.app.tar.gz" signed
    ;;
  Windows)
    put "$(one 'nsis/*-setup.exe')" "Almanac-Windows-$arch-setup.exe" signed
    ;;
  Linux)
    put "$(one 'appimage/*.AppImage')" "Almanac-Linux-$arch.AppImage" signed
    put "$(one 'deb/*.deb')" "Almanac-Linux-amd64.deb" signed
    ;;
esac

# The app carries the almanac command, which `npm run bundle` puts in.
case "$os" in
  macOS) tar -tzf "$out/Almanac-macOS-$arch.app.tar.gz" | grep -E '\.app/Contents/MacOS/almanac$' ;;
  Windows) 7z l "$out/Almanac-Windows-$arch-setup.exe" | grep -iE '(^|[[:space:]/\\])almanac\.exe[[:space:]]*$' ;;
  Linux) dpkg -c "$out/Almanac-Linux-amd64.deb" | grep -E '(^|[[:space:]/])usr/bin/almanac$' ;;
esac > /dev/null || {
  echo "The app doesn't include the almanac command: build it with npm run bundle." >&2
  exit 1
}

# A Mac app carries the helper for Apple's speech recognition too.
if [[ "$os" == macOS ]] && ! tar -tzf "$out/Almanac-macOS-$arch.app.tar.gz" | grep -E '\.app/Contents/MacOS/apple-speech$' > /dev/null; then
  echo "The app doesn't include apple-speech: build it with npm run bundle." >&2
  exit 1
fi

# On Linux, the command line on its own too, for a computer without a desktop: almanac, the engine
# and PDFium in one folder (it finds them beside itself), called almanac-cli so it can't be taken
# for Almanac's own folder, ~/Almanac.
if [[ "$os" == Linux ]]; then
  tmp="$(mktemp -d)"
  dir="$tmp/almanac-cli"
  mkdir -p "$dir"
  cp "$release/almanac" "$dir/"
  cp "$root/engine/bin/llama-server-$triple" "$dir/llama-server"
  cp "$root/engine/bin/libpdfium.so" "$dir/"
  cp "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$dir/"
  cp "$root/engine/LLAMA_CPP_VENDOR_LICENSES.txt" "$dir/"
  cp "$root/engine/LLAMA_CPP_LICENSE.txt" "$root/engine/bin/PDFIUM_LICENSES.txt" "$dir/"
  tar -czf "$out/almanac-cli-$os-$arch.tar.gz" -C "$tmp" almanac-cli
  echo "  almanac-cli-$os-$arch.tar.gz"
  rm -rf "$tmp"
fi
