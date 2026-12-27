#!/usr/bin/env bash
# Publish every crate in scripts/publish-order.txt at the workspace version, in order.
#
#   scripts/publish.sh          say what would be published
#   scripts/publish.sh --go     publish it
#
# Crates whose version is already on crates.io are skipped, so an interrupted run can be started
# again. crates.io limits how fast new crates may be added; the script waits when it is told to.
# Run `cargo publish --workspace --dry-run` first: a published version can never be replaced.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
[ -n "$version" ] || { echo "no workspace version" >&2; exit 1; }
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "the checkout has uncommitted changes" >&2; exit 1
fi

published() {
  curl -fsS -A guiraffe-publish "https://index.crates.io/${1:0:2}/${1:2:2}/$1" 2>/dev/null \
    | grep -qF "\"vers\":\"$version\""
}

while read -r crate; do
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
done < <(grep -v '^#' scripts/publish-order.txt)
