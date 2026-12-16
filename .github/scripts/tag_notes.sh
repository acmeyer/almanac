#!/usr/bin/env bash
# Checkout can leave a lightweight local tag pointing at the release commit.
# Fetch the original object from the remote and insist on an annotation for HEAD.
set -euo pipefail
ref="refs/tags/$1"
git -c credential.helper= -c 'credential.https://github.com.helper=!gh auth git-credential' \
  fetch --no-tags origin "+$ref:$ref"
if [[ "$(git cat-file -t "$ref")" != tag || "$(git rev-parse "$ref^{commit}")" != "$(git rev-parse HEAD)" ]]; then
  echo "Expected an annotated release tag for the checked-out commit." >&2
  exit 1
fi
git for-each-ref --format='%(contents:subject)%0a%0a%(contents:body)' "$ref"
