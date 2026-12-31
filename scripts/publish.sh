#!/usr/bin/env bash
# Publish only changed crates, in dependency order. RELEASE_BASE overrides the previous tag.
# Use --dry-run to build the packages together before the irreversible --go step.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
  ""|--dry-run|--go) ;;
  *) echo "usage: scripts/publish.sh [--dry-run|--go]" >&2; exit 2 ;;
esac
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "the checkout has uncommitted changes" >&2; exit 1
fi

published() {
  curl -fsS -A guiraffe-publish "https://index.crates.io/${1:0:2}/${1:2:2}/$1" 2>/dev/null \
    | grep -qF "\"vers\":\"$version\""
}

plan=$(python3 scripts/publish-plan.py)
if [[ -z "$plan" ]]; then echo "No changed crates"; exit 0; fi
if [[ ${1:-} == --dry-run ]]; then
  packages=()
  while read -r crate version; do packages+=(-p "$crate"); done <<< "$plan"
  exec cargo publish --locked --dry-run "${packages[@]}"
fi

while read -r crate version; do
  if published "$crate"; then echo "$crate $version is already there"; continue; fi
  if [ "${1:-}" != --go ]; then echo "$crate $version would be published"; continue; fi
  for attempt in $(seq 1 12); do
    echo "$(date +%T) publishing $crate $version"
    # Every crate was built by the dry run; building each again here would take hours.
    if out=$(cargo publish --locked --no-verify -p "$crate" 2>&1); then break; fi
    if published "$crate"; then break; fi
    printf '%s\n' "$out" | tail -n 5
    if ! grep -qiE '429|too many|rate limit' <<< "$out" || [ "$attempt" = 12 ]; then
      echo "stopped at $crate" >&2; exit 1
    fi
    sleep 150
  done
done <<< "$plan"
