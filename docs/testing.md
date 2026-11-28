# Testing

## The gate

```sh
scripts/gate.sh            # tests on both backends, doctests, clippy, formatting
scripts/gate.sh --regen    # regenerate screenshot goldens first, then look at each changed image
```

It needs about 100 GB of disk for both backends and takes 10 to 25 minutes on a 16-thread machine.

| Kind | What it protects |
|---|---|
| Model and property tests | Edits, undo, sorting, layout and indexing against simple reference models |
| Interaction tests | Pointer, keyboard, focus and accessibility roles in a headless window |
| Screenshot goldens | Appearance in light and dark on both backends |
| Integration app | The [gallery](../examples/gallery): real shell, router, store, overlays and devtools together |
| Render counters | That a change re-renders only what it should |
| Allocation gates | Warm paths, judged by allocation counts that machine load can't distort |
| Scaling tests | That per-frame work doesn't follow dataset size |
| Catalogue drift | That builder options are available to DataUi or documented as Rust-only |
| Fuzz targets | Clipboard and line-index models (see [fuzz](../fuzz/README.md)) |

## Screenshots and CI

Text is compared pixel for pixel, so goldens depend on fonts. CI runs the screenshot tests in an
Arch Linux image with a dated package snapshot and on a pinned Rust, both set in
[ci.yml](../.github/workflows/ci.yml). On other fonts the screenshot tests fail.

CI draws with lavapipe, which rounds a few anti-aliased pixels differently from a GPU. Where that
exceeds the tolerance, `<name>.lavapipe.png` is compared instead, with the same tolerance.
A failed CI test run lists the failing tests and differences as annotations on the run.

### Before a push

Before any push to GitHub, `scripts/ci-local.sh` must pass. It runs the `checks` and `gpui-fast`
jobs in docker as CI does. The image, package snapshot, Rust version, environment and commands are
read from ci.yml. `--all` runs every job of the workflow. Use it before pushing a change to the
benchmarks, the workflow or its scripts, or to performance-sensitive code.

```sh
scripts/ci-local.sh                    # formatting, clippy and the tests of both jobs
scripts/ci-local.sh --all              # also deny, size-and-leaks and instructions
scripts/ci-local.sh --regen-lavapipe   # rewrite the lavapipe overrides, then check again
```

`scripts/gate.sh --regen` writes the GPU goldens only and never the lavapipe overrides, so after a
golden changes, run `scripts/ci-local.sh --regen-lavapipe`. It removes the overrides, then writes
one for each image that lavapipe draws outside the tolerance of its GPU golden. Look at every
override it changes next to the GPU golden. The two may differ only in anti-aliasing. A difference
in colour or layout is a bug or a stale GPU golden, so fix that instead of committing the override.

`--job <name>` runs one job. `--only '--test render'` narrows the workspace
tests while iterating and skips the other steps, so it does not count as a pass.

Build output goes to docker volumes, one target per job and checkout, and step logs go to
`target/ci-local/<job>/`. `scripts/ci-local.sh --clean` deletes the checkout's volumes. The first
run builds the images and the targets.

The `instructions` job compares with the commit a push replaces. Locally it applies the hard
limits only, unless `--base <commit>` names that commit. The limits are measured in the CI image,
because the counts include the C library's allocator and differ between distributions.
`size-and-leaks` runs on the runner's Ubuntu with unpinned packages, and `deny` uses the newest
cargo-deny, so those two can still differ slightly from GitHub.

## Mounted size sweep

Build the probes and run the same sweep as the CI job from the checkout root.

```sh
cargo build --release --locked -p guiraffe-bench --example soak --example limits
python3 -I .github/scripts/size-sweep.py
```

The sweep starts at 16 items, doubles the size, and includes the full fixture size.
Each report in `target/size-sweep/` records mount time, frame p99, and peak memory above an
empty window. The job log records the host load for each probe. Probe errors and unexpected
budget misses fail the job. The exceptions in the script match a component, size, and metric
from the [known performance issues](../KNOWN_ISSUES.md#performance).

## Leaks

```sh
CARGO_TARGET_DIR=target/gate-up cargo build --release -p guiraffe-bench --example soak
scripts/leak-check.py --soak target/gate-up/release/examples/soak --out target/leak
```

This needs Valgrind and takes about five minutes. It runs every soak scenario short and four times
longer and fails if lost memory grows. It also fails on invalid memory accesses, or if the mixed
scenario's live heap grows more than 2 %.

## What isn't tested

macOS, Windows, native screen readers, and performance on low-end hardware.
