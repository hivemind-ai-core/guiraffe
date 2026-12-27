#!/bin/bash
# Full gate (AGENTS.md). Run from any worktree: scripts/gate.sh [--regen]
#   --regen  regenerate snapshot goldens first (then LOOK at every changed PNG).
# One target dir for the gate, inside this worktree. Doctests run per crate: workspace-wide
# rustdoc hits E0460 when a crate is built twice with different features in one invocation.
# Logs go to target/gate-logs (not /tmp).
set -u
cd "$(git rev-parse --show-toplevel)" || exit 2
LOG=target/gate-logs; mkdir -p "$LOG"
# Gate builds are one-shot: incremental caches cost ~15 GB per worktree for little reuse.
export CARGO_INCREMENTAL=0
# GATE_WRAPPER (optional) runs each cargo step, e.g. a host's build-slot script, so a slot is held
# per step rather than for the whole gate.
W=${GATE_WRAPPER:-}
G="env CARGO_TARGET_DIR=target/gate $W"
T="--workspace --no-fail-fast --lib --bins --tests"
CRATES=$(cargo metadata --no-deps --format-version 1 2>/dev/null | python3 -c "import json,sys;print(' '.join(p['name'] for p in json.load(sys.stdin)['packages'] if any('lib' in t['kind'] or 'proc-macro' in t['kind'] for t in p['targets'])))")
fail=0
step(){ local name=$1; shift; "$@" > "$LOG/$name.log" 2>&1; local rc=$?; echo "$name exit=$rc"
  [ $rc -ne 0 ] && { fail=1; grep -E "FAILED|panicked|^error" -A3 "$LOG/$name.log" | head -10; }; return 0; }
if [ "${1:-}" = "--regen" ]; then
  GUIRAFFE_UPDATE_SNAPSHOTS=1 $G cargo test -q $T > "$LOG/regen.log" 2>&1; echo "regen exit=$?"
  find crates bench \( -name "*.actual.png" -o -name "*.diff.png" \) -delete
fi
step test $G cargo test -q $T
for c in $CRATES; do $G cargo test -q -p "$c" --doc > "$LOG/doc-$c.log" 2>&1 || { echo "doctest FAIL $c"; fail=1; }; done
echo "doctests done"
# The gallery devtools test only exists with that feature, which the workspace runs do not enable.
step devtools $G cargo test -q -p guiraffe-gallery --features devtools --test devtools
# The standalone compare app must still build with --locked (the Electron comparison needs it).
step compare env CARGO_TARGET_DIR="$PWD/target/gate" $W cargo check -q --locked --manifest-path bench/electron/guiraffe-app/Cargo.toml
# Nothing may rely on unwinding to be correct (docs/architecture.md, "Panics").
step abort $G cargo run -q --profile abort -p guiraffe-abort-tests
step clippy $G cargo clippy -q --workspace --all-targets -- -D warnings
step fmt cargo fmt --all --check
echo "changed goldens:"; git status --short -- '*.png' | head -50
[ $fail -eq 0 ] && echo GATE-PASS || echo GATE-FAIL
exit $fail
