#!/bin/sh
# Optional transition gate. The main suite is self-contained.
set -eu
python3 -c 'import sys; sys.exit("Python assertions are required") if not __debug__ else None'
base=${1:?pass an isolated baseline prepared with migration/baseline.sh}
rust=${2:-"$PWD/target/release/microcms"}
test -e "$base/dist/cli.js"
test -x "$rust"
sh migration/compare.sh "$base" "$rust"
for suite in paths http_compare content_compare auth_compare; do
  python3 "migration/$suite.py" "$base/dist/cli.js" "$rust"
done
