#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo run --locked --quiet --bin generate-skill -- --check
# In CI the packager creates and tests its own clean release build.
if [ "${1-}" != "--skip-build" ]; then
  cargo build --release --locked --bin microcms
fi
