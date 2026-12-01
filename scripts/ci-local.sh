#!/usr/bin/env bash
# Run the CI jobs on this machine, the way GitHub runs them: the same image, package snapshot,
# Rust, environment and commands, all read from .github/workflows/ci.yml.
# It must pass before any push to GitHub.
#
#   scripts/ci-local.sh                     check: every step of the checks job;
#                                           non-zero if any fails
#   scripts/ci-local.sh --all               every job of the workflow
#   scripts/ci-local.sh --regen-lavapipe    rewrite the <name>.lavapipe.png overrides (then LOOK
#                                           at each one next to its GPU golden), nothing else
#   --job <name>                            one job only (repeatable): checks, deny,
#                                           instructions, size-and-leaks
#   --base <commit>                         instructions: also compare with this commit, as CI
#                                           does with the commit a push replaces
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
  local failed=0 n=0 step log rc start found
  mkdir -p "$RUNNER_TEMP"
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
      found=$(strip_ansi "$log" | grep -aE '^test .* \.\.\. FAILED|differing_pixels|test failed, to rerun|^error|^Diff in |panicked at|Performance has regressed|^::error|ERROR SUMMARY: [1-9]' \
        | grep -av '^::error title=\(Failed\|Screenshot\|Panics\|Build\|End of log\)' | awk '!seen[$0]++' | cut -c1-300 | head -n 80)
      [ -n "$found" ] || found=$(strip_ansi "$log" | tail -n 15 | cut -c1-300)
      printf '%s\n' "$found" | sed 's/^/      /'
    fi
  done <<< "$CI_LOCAL_STEPS"
  return "$failed"
}

if [ "${1:-}" = --in-container ]; then
  run_steps
  exit $?
fi

die() { echo "ci-local: $*" >&2; exit 2; }

regen=0 clean=0 all=0 only='' base='' jobs=()
while [ $# -gt 0 ]; do
  case "$1" in
    --regen-lavapipe) regen=1 ;;
    --clean) clean=1 ;;
    --all) all=1 ;;
    --base) [ $# -ge 2 ] || die "--base needs a commit"; base=$2; shift ;;
    --job) [ $# -ge 2 ] || die "--job needs a name"; jobs+=("$2"); shift ;;
    --only) [ $# -ge 2 ] || die "--only needs cargo test arguments"; only=$2; shift ;;
    -h | --help) sed -n '2,/^set -uo/p' "$0" | sed '$d' | sed -E 's/^# ?//'; exit 0 ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
  shift
done

cd "$(git rev-parse --show-toplevel)" || exit 2
ws=$PWD
yml=.github/workflows/ci.yml
key=$(basename "$ws" | tr -c 'A-Za-z0-9_.\n-' '_')-$(printf '%s' "$ws" | sha256sum | cut -c1-8)
home_volume=guiraffe-ci-local-cargo-home
target_volume() { echo "guiraffe-ci-local-target-$1-$key"; }

all_jobs=$(awk '/^jobs:/ {on = 1; next} on && /^  [A-Za-z0-9_-]+:$/ {sub(/:$/, ""); print $1}' "$yml")
if [ "$clean" = 1 ]; then
  for job in $all_jobs; do
    docker volume rm "$(target_volume "$job")" 2> /dev/null && echo "removed $(target_volume "$job")"
  done
  echo "The cargo home shared by every checkout stays: docker volume rm $home_volume"
  exit 0
fi
if [ "$all" = 1 ]; then
  [ ${#jobs[@]} -eq 0 ] && [ "$regen" = 0 ] && [ -z "$only" ] || die "--all goes alone"
  read -r -a jobs <<< "$(echo $all_jobs)"
fi
[ ${#jobs[@]} -gt 0 ] || jobs=(checks)

# One ci-local run at a time on this machine: each job keeps a 10-30 GiB Docker target volume,
# and concurrent runs from several worktrees fill the disk and starve the build slots.
# GUIRAFFE_CI_LOCK overrides the lock file; set it to an empty string to disable the lock.
lock=${GUIRAFFE_CI_LOCK-${XDG_RUNTIME_DIR:-/tmp}/guiraffe-ci-local.lock}
if [ -n "$lock" ]; then
  exec {ci_lock}>>"$lock" || die "cannot open the lock $lock"
  if ! flock -n "$ci_lock"; then
    echo "ci-local: waiting for another ci-local run to finish ($lock)" >&2
    flock "$ci_lock"
  fi
fi
if [ "$regen" = 1 ] || [ -n "$only" ]; then
  for job in "${jobs[@]}"; do
    case "$job" in checks) ;; *) die "--regen-lavapipe and --only are for the checks job" ;; esac
  done
fi
if [ -n "$base" ]; then
  base=$(git rev-parse --verify --quiet "$base^{commit}") || die "--base is not a commit"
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
mirror=$(grep -oE "Server=[^']+" "$yml" | one "pacman mirror") || exit 2
pacman_args=$(sed -nE 's/.*pacman -Syyuu (.*) > \/tmp\/pacman\.log.*/\1/p' "$yml" | one "pacman command") || exit 2
rust=$(grep -oE 'dtolnay/rust-toolchain@\S+' "$yml" | cut -d@ -f2 | one "Rust toolchain") || exit 2

# The job's block of the workflow, then its one-line `run:` steps and its `env:` entries.
job_block() { awk -v head="  $1:" '$0 == head {on = 1; next} on && /^  [^ ]/ {on = 0} on' "$yml"; }
job_steps() { job_block "$1" | sed -nE 's/^ +(- )?run: ([^|].*)$/\2/p'; }
job_env() {
  job_block "$1" | awk '/^    env:/ {on = 1; next} on && !/^      / {on = 0} on' \
    | sed -nE 's/^ +([A-Z_]+): (.*)$/\1=\2/p' | sed "s|\${{ github.workspace }}|$ws|g"
}

# The image for a job: the workflow's pinned container, or the runner's Ubuntu with the job's apt
# packages. Built once per distinct setup.
job_image() {
  local job=$1 from setup tag runs_on packages
  if job_block "$job" | grep -q '^      image: ' || [ "$job" = deny ]; then
    from=$image
    setup="printf '%s\n' '$mirror' > /etc/pacman.d/mirrorlist; for attempt in 1 2 3 4; do pacman -Syyuu $pacman_args && rm -rf /var/cache/pacman/pkg && exit 0; sleep \$((attempt * 30)); done; exit 1"
  else
    runs_on=$(job_block "$job" | sed -nE 's/^    runs-on: (.*)$/\1/p')
    case "$runs_on" in ubuntu-*) from=ubuntu:${runs_on#ubuntu-} ;; *) die "job $job runs on $runs_on, which ci-local.sh cannot imitate" ;; esac
    packages=$(job_block "$job" | sed -nE 's/.*apt-get install -y (.*)$/\1/p' | tr '\n' ' ')
    setup="apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y ca-certificates curl git python3 sudo $packages && rm -rf /var/lib/apt/lists/*"
  fi
  tag=guiraffe-ci-local:$(printf '%s\n' "$from" "$setup" "$rust" | cat - scripts/ci-local.Dockerfile | sha256sum | cut -c1-12)
  if ! docker image inspect "$tag" > /dev/null 2>&1; then
    echo "ci-local: building $tag for $job (from ${from%%@*}, Rust $rust)" >&2
    docker build -q -t "$tag" --build-arg IMAGE="$from" --build-arg SETUP="$setup" --build-arg RUST="$rust" \
      - < scripts/ci-local.Dockerfile >&2 || die "the image for $job did not build"
  fi
  echo "$tag"
}

# A linked worktree keeps its git directory in the main checkout; tests run git.
mounts=(-v "$ws:$ws" -v "$home_volume:/cargo-home")
common=$(git rev-parse --path-format=absolute --git-common-dir)
case "$common" in "$ws"/*) ;; *) mounts+=(-v "$common:$common:ro") ;; esac

container=''
trap '[ -n "$container" ] && docker stop "$container" > /dev/null 2>&1' INT TERM
status=0 started=$SECONDS results=()
for job in "${jobs[@]}"; do
  job_started=$SECONDS
  steps=$(job_steps "$job" | grep -v '^sudo apt-get ')
  # The deny job is an action with no commands of its own: these are that action's defaults.
  if job_block "$job" | grep -q 'cargo-deny-action'; then
    steps=$(printf '%s\n' 'git config --global --add safe.directory "$GITHUB_WORKSPACE"' 'cargo install cargo-deny --locked' 'cargo deny --log-level warn --all-features check')
  fi
  [ -n "$steps" ] || die "no job '$job' with run steps in $yml"
  if [ -n "$only" ]; then
    steps=$(printf '%s\n' "$steps" | grep -E '^git config|^cargo fetch|test\.sh .*--workspace' | sed "s|--workspace|--workspace $only|")
  elif [ "$regen" = 1 ]; then
    steps=$(printf '%s\n' "$steps" | grep -E '^git config|^cargo fetch|test\.sh')
    # Start from the GPU goldens, so only the overrides lavapipe still needs come back.
    git ls-files -z -c -o -- "*/snapshots/*.lavapipe.png" | xargs -0 -r rm -f
  fi
  tag=$(job_image "$job") || exit 2
  envs=(-e CI=true -e CARGO_BUILD_JOBS=4 -e CARGO_HOME=/cargo-home -e GITHUB_WORKSPACE="$ws"
    -e RUNNER_TEMP=/tmp/runner -e BASE_SHA="$base"
    -e CI_LOCAL_STEPS="$steps" -e CI_LOCAL_REGEN="$regen" -e CI_LOCAL_JOB="$job"
    -e CI_LOCAL_OWNER="$(id -u):$(id -g)")
  while IFS= read -r entry; do [ -n "$entry" ] && envs+=(-e "$entry"); done <<< "$(job_env "$job")"
  job_options=$(job_block "$job" | sed -nE 's/^      options: (.*)$/\1/p')
  logs=$ws/target/ci-local/$job
  mkdir -p "$logs" && rm -f "$logs"/*.log
  container=guiraffe-ci-local-$job-$key
  echo "== $job"
  # shellcheck disable=SC2086 # the workflow's container options are several words
  if docker run --rm --init --name "$container" --cpus 8 $job_options "${envs[@]}" "${mounts[@]}" \
    -v "$(target_volume "$job"):$ws/target" -v "$logs:/ci-logs" -w "$ws" \
    "$tag" bash scripts/ci-local.sh --in-container; then
    results+=("CI-LOCAL-PASS $job ($((SECONDS - job_started))s)")
  else
    status=1
    results+=("CI-LOCAL-FAIL $job ($((SECONDS - job_started))s)")
  fi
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
printf '%s\n' "${results[@]}"
[ "$status" -eq 0 ] && result=PASS || result=FAIL
echo "CI-LOCAL-$result ($((SECONDS - started))s)"
exit "$status"
