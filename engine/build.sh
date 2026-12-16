#!/usr/bin/env bash
# Builds the engine Almanac ships with: llama.cpp's llama-server, from the version pinned in
# engine/LLAMA_CPP, as one self-contained file (no shared libraries, Metal shaders embedded).
#
#   engine/build.sh                              build for this machine
#   engine/build.sh --target x86_64-apple-darwin on an Apple Silicon Mac, build for Intel Macs
#   engine/build.sh --clean                      start from a fresh checkout and build directory
#
# Output: engine/bin/llama-server-<target triple>[.exe], the name Tauri expects for a sidecar.
# Apple Silicon builds use Metal. Intel Mac builds run models on the CPU.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
src="$here/.src"
build="$here/.build"
# shellcheck source=LLAMA_CPP
. "$here/LLAMA_CPP"

host="$(rustc -vV | sed -n 's/^host: //p')"
triple="$host"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --clean) rm -rf "$src" "$build" ;;
    --target) triple="${2:-}"; shift ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done
# Building for another computer works only between the two kinds of Mac.
if [[ "$triple" != "$host" && ! ("$host" == *apple-darwin && "$triple" =~ ^(aarch64|x86_64)-apple-darwin$) ]]; then
  echo "Can't build for $triple on $host. On a Mac, --target takes aarch64-apple-darwin or x86_64-apple-darwin." >&2
  exit 2
fi

if [[ ! -d "$src/.git" ]]; then
  git clone --quiet --depth 1 --branch "$LLAMA_CPP_TAG" https://github.com/ggml-org/llama.cpp "$src"
fi
actual="$(git -C "$src" rev-parse HEAD)"
if [[ "$actual" != "$LLAMA_CPP_COMMIT" ]]; then
  echo "llama.cpp checkout is at $actual, expected $LLAMA_CPP_COMMIT (tag $LLAMA_CPP_TAG)." >&2
  echo "Run engine/build.sh --clean to fetch the pinned version." >&2
  exit 1
fi

flags=(
  -DCMAKE_BUILD_TYPE=Release
  -DBUILD_SHARED_LIBS=OFF
  -DLLAMA_BUILD_SERVER=ON
  -DLLAMA_BUILD_TOOLS=ON
  -DLLAMA_BUILD_TESTS=OFF
  -DLLAMA_BUILD_EXAMPLES=OFF
  -DLLAMA_OPENSSL=OFF          # no HTTPS: the engine never downloads anything (it runs with --offline)
  -DGGML_NATIVE=OFF            # runs on any machine of this architecture, not just the build machine
  -DGGML_CCACHE=OFF
)
case "$triple" in
  aarch64-apple-darwin)
    flags+=(-DCMAKE_OSX_ARCHITECTURES=arm64 -DGGML_METAL=ON -DGGML_METAL_EMBED_LIBRARY=ON -DCMAKE_OSX_DEPLOYMENT_TARGET=13.3)
    ;;
  x86_64-apple-darwin)
    # Intel Macs run models on the CPU (AVX2, which every Intel Mac that runs macOS 13 has), as
    # llama.cpp's own Intel Mac release does: Metal on their GPUs isn't reliable.
    flags+=(-DCMAKE_OSX_ARCHITECTURES=x86_64 -DGGML_METAL=OFF -DCMAKE_OSX_DEPLOYMENT_TARGET=13.3)
    ;;
  *linux*)
    flags+=(-DGGML_VULKAN="${ALMANAC_VULKAN:-ON}" -DGGML_OPENMP=OFF)
    ;;
  *windows*)
    flags+=(-DGGML_VULKAN="${ALMANAC_VULKAN:-ON}" -DGGML_OPENMP=OFF)
    ;;
esac

# One build folder per target, so building for both kinds of Mac doesn't start over each time.
dir="$build/$triple"
cmake -S "$src" -B "$dir" "${flags[@]}"
cmake --build "$dir" --config Release --target llama-server -j "${ALMANAC_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)}"

exe=""
[[ "$triple" == *windows* ]] && exe=".exe"
mkdir -p "$here/bin"
found="$(find "$dir/bin" -name "llama-server$exe" -type f | head -1)"
# A previous check may have left a non-executable stand-in at the destination.
cp -p "$found" "$here/bin/llama-server-$triple$exe"
echo "Built $here/bin/llama-server-$triple$exe ($LLAMA_CPP_TAG)"
if [[ "$triple" == "$host" ]]; then
  "$here/fetch-pdfium.sh"
else
  "$here/fetch-pdfium.sh" --target "$triple"
fi
