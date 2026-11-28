#!/usr/bin/env bash
# Run the CI 'checks' and 'gpui-fast' jobs on this machine, the way GitHub runs them: the same
# image, package snapshot, Rust, environment and commands, all read from .github/workflows/ci.yml.
# It must pass before any push to GitHub.
#
#   scripts/ci-local.sh                     check: every step of both jobs; non-zero if any fails
#   scripts/ci-local.sh --regen-lavapipe    rewrite the <name>.lavapipe.png overrides (then LOOK
#                                           at each one next to its GPU golden), nothing else
#   --job checks|gpui-fast                  one job only (repeatable)
#   --only '<cargo test arguments>'         only the workspace tests, narrowed, for iterating:
#                                           --only '--test render --test visual'. Not a pass.
#   --clean                                 delete this checkout's build volumes
#
# Builds go to docker volumes: one target per job and checkout, one cargo home for all. The
# container gets 8 CPUs and 4 build jobs. Step logs: target/ci-local/<job>/.
# On a shared host, take a build slot for the whole run: <slot wrapper> bash scripts/ci-local.sh
set -uo pipefail

strip_ansi() { sed -E 's/\x1b\[[0-9;]*m//g' "$@"; }

# Inside the container: run each step as a workflow `run:` does, and say what failed.
run_steps() {
  trap 'find "$PWD" /ci-logs -xdev -user 0 -exec chown -h "$CI_LOCAL_OWNER" {} +' EXIT
  local failed=0 n=0 step log rc start
  while IFS= read -r step; do
    [ -n "$step" ] || continue
    n=$((n + 1))
    log=/ci-logs/$(printf '%02d' "$n").log
    start=$SECONDS
    if [ "$CI_LOCAL_REGEN" = 1 ] && [[ $step == *test.sh* ]]; then
      GUIRAFFE_UPDATE_SNAPSHOTS=1 sh -e -c "$step" > "$log" 2>&1 < /dev/null
    else
      sh -e -c "$step" > "$log" 2>&1 < /dev/null
    fi
    rc=$?
    if [ "$rc" -eq 0 ]; then
      echo "  ok      $((SECONDS - start))s  $step"
    else
      failed=1
      echo "  FAILED  $((SECONDS - start))s  $step   (exit $rc, log: target/ci-local/$CI_LOCAL_JOB/${log##*/})"
      strip_ansi "$log" | grep -aE '^test .* \.\.\. FAILED|differing_pixels|test failed, to rerun|^error|^Diff in |panicked at' \
        | grep -av '^::' | awk '!seen[$0]++' | cut -c1-300 | head -n 80 | sed 's/^/      /'
    fi
  done <<< "$CI_LOCAL_STEPS"
  return "$failed"
}

if [ "${1:-}" = --in-container ]; then
  run_steps
  exit $?
fi

die() { echo "ci-local: $*" >&2; exit 2; }

regen=0 clean=0 only='' jobs=()
while [ $# -gt 0 ]; do
  case "$1" in
    --regen-lavapipe) regen=1 ;;
    --clean) clean=1 ;;
    --job) [ $# -ge 2 ] || die "--job needs a name"; jobs+=("$2"); shift ;;
    --only) [ $# -ge 2 ] || die "--only needs cargo test arguments"; only=$2; shift ;;
    -h | --help) sed -n '2,/^set -uo/p' "$0" | sed '$d' | sed -E 's/^# ?//'; exit 0 ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
  shift
done
[ ${#jobs[@]} -gt 0 ] || jobs=(checks gpui-fast)

cd "$(git rev-parse --show-toplevel)" || exit 2
ws=$PWD
yml=.github/workflows/ci.yml
key=$(basename "$ws" | tr -c 'A-Za-z0-9_.\n-' '_')-$(printf '%s' "$ws" | sha256sum | cut -c1-8)
home_volume=guiraffe-ci-local-cargo-home
target_volume() { echo "guiraffe-ci-local-target-$1-$key"; }

if [ "$clean" = 1 ]; then
  for job in checks gpui-fast; do
    docker volume rm "$(target_volume "$job")" 2> /dev/null && echo "removed $(target_volume "$job")"
  done
  echo "The cargo home shared by every checkout stays: docker volume rm $home_volume"
  exit 0
fi

# One value the container jobs must agree on, or this script no longer mirrors the workflow.
one() {
  local what=$1 value
  value=$(sort -u)
  [ -n "$value" ] && [ "$(printf '%s\n' "$value" | wc -l)" -eq 1 ] \
    || die "expected one $what in $yml, found: ${value:-none}. Update scripts/ci-local.sh."
  printf '%s' "$value"
}
image=$(sed -nE 's/^ +image: (\S+)$/\1/p' "$yml" | one "container image") || exit 2
options=$(sed -nE 's/^ +options: (.*)$/\1/p' "$yml" | one "container options") || exit 2
mirror=$(grep -oE "Server=[^']+" "$yml" | one "pacman mirror") || exit 2
pacman_args=$(sed -nE 's/.*pacman -Syyuu (.*) > \/tmp\/pacman\.log.*/\1/p' "$yml" | one "pacman command") || exit 2
rust=$(grep -oE 'dtolnay/rust-toolchain@\S+' "$yml" | cut -d@ -f2 | one "Rust toolchain") || exit 2

# The job's block of the workflow, then its `- run:` steps and its `env:` entries.
job_block() { awk -v head="  $1:" '$0 == head {on = 1; next} on && /^  [^ ]/ {on = 0} on' "$yml"; }
job_steps() { job_block "$1" | sed -nE 's/^      - run: (.*)$/\1/p'; }
job_env() { job_block "$1" | awk '/^    env:/ {on = 1; next} on && !/^      / {on = 0} on' | sed -nE 's/^ +([A-Z_]+): (.*)$/\1=\2/p'; }

tag=guiraffe-ci-local:$(printf '%s\n' "$image" "$mirror" "$pacman_args" "$rust" | cat - scripts/ci-local.Dockerfile | sha256sum | cut -c1-12)
if ! docker image inspect "$tag" > /dev/null 2>&1; then
  echo "ci-local: building $tag (Rust $rust, ${mirror#Server=})"
  docker build -q -t "$tag" --build-arg IMAGE="$image" --build-arg MIRROR="$mirror" \
    --build-arg PACMAN_ARGS="$pacman_args" --build-arg RUST="$rust" - < scripts/ci-local.Dockerfile \
    || die "the image did not build"
fi

# A linked worktree keeps its git directory in the main checkout; tests run git.
mounts=(-v "$ws:$ws" -v "$home_volume:/cargo-home")
common=$(git rev-parse --path-format=absolute --git-common-dir)
case "$common" in "$ws"/*) ;; *) mounts+=(-v "$common:$common:ro") ;; esac

container=''
trap '[ -n "$container" ] && docker stop "$container" > /dev/null 2>&1' INT TERM
status=0 started=$SECONDS
for job in "${jobs[@]}"; do
  steps=$(job_steps "$job")
  [ -n "$steps" ] || die "no job '$job' with run steps in $yml"
  backend=upstream
  case "$steps" in *gpui-fast*) backend=gpui-fast ;; esac
  if [ -n "$only" ]; then
    steps=$(printf '%s\n' "$steps" | grep -E '^git config|^cargo fetch|test\.sh .*--workspace' | sed "s|--workspace|--workspace $only|")
  elif [ "$regen" = 1 ]; then
    steps=$(printf '%s\n' "$steps" | grep -E '^git config|^cargo fetch|test\.sh')
    # Start from the GPU goldens, so only the overrides lavapipe still needs come back.
    git ls-files -z -c -o -- "*/snapshots/$backend/*.lavapipe.png" | xargs -0 -r rm -f
  fi
  envs=(-e CI=true -e CARGO_BUILD_JOBS=4 -e CARGO_HOME=/cargo-home -e GITHUB_WORKSPACE="$ws"
    -e CI_LOCAL_STEPS="$steps" -e CI_LOCAL_REGEN="$regen" -e CI_LOCAL_JOB="$job"
    -e CI_LOCAL_OWNER="$(id -u):$(id -g)")
  while IFS= read -r entry; do [ -n "$entry" ] && envs+=(-e "$entry"); done <<< "$(job_env "$job")"
  logs=$ws/target/ci-local/$job
  mkdir -p "$logs" && rm -f "$logs"/*.log
  container=guiraffe-ci-local-$job-$key
  echo "== $job"
  # shellcheck disable=SC2086 # the workflow's container options are several words
  docker run --rm --init --name "$container" --cpus 8 $options "${envs[@]}" "${mounts[@]}" \
    -v "$(target_volume "$job"):$ws/target" -v "$logs:/ci-logs" -w "$ws" \
    "$tag" bash scripts/ci-local.sh --in-container || status=1
  container=''
done

if [ "$regen" = 1 ]; then
  git ls-files -z -o -- '*.actual.png' '*.diff.png' | xargs -0 -r rm -f
  echo "== lavapipe overrides that changed (look at each one next to its GPU golden):"
  git status --short -- '*.lavapipe.png'
  other=$(git status --short -- '*.png' | grep -v '\.lavapipe\.png$')
  if [ -n "$other" ]; then
    echo "== NOT overrides. A GPU golden is missing or was written by lavapipe; do not commit these:"
    echo "$other"
    status=1
  fi
fi
[ "$status" -eq 0 ] && result=PASS || result=FAIL
echo "CI-LOCAL-$result ($((SECONDS - started))s)"
exit "$status"
