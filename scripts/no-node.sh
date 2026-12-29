#!/bin/sh
# Runs the checks with Cargo offline and only compiler tools on PATH, to show
# that building and testing need no network and no JavaScript runtime
# (versions up to 0.12 needed Node.js).
# Run on a POSIX host after cargo fetch --locked.
set -eu
tools=$(mktemp -d)
trap 'find "$tools" -type l -delete; rmdir "$tools"' EXIT
for tool in cargo rustup rustc rustdoc rustfmt cargo-fmt cargo-clippy clippy-driver cc ld ar ranlib as gcc clang clang++ xcrun strip dsymutil dirname sh; do
  bin=$(command -v "$tool") || continue
  ln -s "$bin" "$tools/$tool"
done
(
  export PATH="$tools" CARGO_NET_OFFLINE=true
  for bin in node npm npx tsx; do
    if command -v "$bin"; then exit 1; fi
  done
  sh scripts/check.sh "$@"
)
