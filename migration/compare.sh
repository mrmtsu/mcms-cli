#!/bin/sh
# Run against an isolated, built archive only. No keytar, no live doc process.
set -eu
root=$(pwd)
baseline=${1:?pass the extracted baseline directory}
rust=${2:-"$root/target/release/microcms"}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
test -x "$rust"
test -d "$baseline/tests/e2e"
test ! -e "$baseline/.git"
python3 migration/prepare.py "$baseline"
cd "$baseline"
mkdir -p temp home
run() {
  env -i HOME="$PWD/home" PATH="$PATH" TMPDIR="$PWD/temp" "$@" npm test -- tests/e2e tests/contract --testTimeout=30000
}
run MCMS_TRACE="${MCMS_TRACE:-}"
run MCMS_BIN="$rust" MCMS_EXPECT_VERSION="$version"
