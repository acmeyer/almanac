#!/usr/bin/env bash
# Simulate a checkout that peeled the annotated tag to a commit.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/tag_notes.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
git init -q "$tmp/source"
cd "$tmp/source"
git config user.name "Release test"
git config user.email "release-test@example.invalid"
git commit -q --allow-empty -m 'Bump version'
git tag -a v1 -m 'New features' -m 'Details for users'
git tag v2
git clone -q --no-tags . "$tmp/build"
cd "$tmp/build"
git tag v1
test "$("$script" v1)" = $'New features\n\nDetails for users'
if "$script" v2; then exit 1; fi
git -c user.name=Test -c user.email=test@example.invalid commit -q --allow-empty -m 'Another commit'
if "$script" v1; then exit 1; fi
