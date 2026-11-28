#!/usr/bin/env bash
# usage: [BASE_SHA=<commit>] instructions.sh
# Instruction-count gate: the hard limits in bench/benches/instructions.rs always apply, and with a
# base commit the counts may not grow more than 2 percent over it. Run from the checkout root.
set -euo pipefail
export IAI_CALLGRIND_HOME="$PWD/target/iai"
bench=(cargo bench --locked -p guiraffe-bench --features instruction-counts --bench instructions --)
base_sha=${BASE_SHA:-}
compare=()
if [ -z "$base_sha" ] || ! git cat-file -e "$base_sha^{commit}" 2> /dev/null; then
  echo "::warning::No base commit (new branch or rewritten history): instruction counts are not compared."
elif ! git cat-file -e "$base_sha:bench/benches/instructions.rs" 2> /dev/null; then
  echo "::warning::The base predates the benchmarks: instruction counts are not compared."
else
  # A plain copy of the base, so nothing is written to the repository.
  base=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/guiraffe-base.XXXXXX")
  git archive "$base_sha" | tar -x -C "$base"
  # The base is measured only to compare against: its own hard limits don't fail this job
  # (a limit it exceeds is checked again on this revision below).
  (cd "$base" && "${bench[@]}" --save-baseline=pr_base) || \
    echo "::warning::The base revision exceeds a hard limit; comparing against its counts anyway."
  rm -rf "$base"
  compare=(--baseline=pr_base)
fi
"${bench[@]}" "${compare[@]}" --save-summary=json
