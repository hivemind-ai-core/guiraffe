#!/usr/bin/env bash
# usage: frame-scale.sh
# A mounted frame may not cost more instructions on 10M rows than on 100k. Run from the checkout
# root. A failed benchmark is repeated as an annotation, readable without the job log.
set -uo pipefail
export IAI_CALLGRIND_HOME="$PWD/target/iai/frame-scale"
mkdir -p "$IAI_CALLGRIND_HOME"
log=$(mktemp)
trap 'rm -f "$log"' EXIT
if ! cargo bench --locked -p guiraffe-bench --features instruction-counts --bench production_frames -- --save-summary=json > "$log" 2>&1; then
  cat "$log"
  tail -n 25 "$log" | cut -c1-280 | python3 -I -c 'import sys; print("::error title=Frame scaling benchmark::" + sys.stdin.read().replace("%", "%25").replace("\n", "%0A"))'
  exit 1
fi
cat "$log"
python3 -I .github/scripts/frame-scale.py
