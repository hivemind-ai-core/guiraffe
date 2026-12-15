Work in worktrees

Merge changes into a release branch. After multiple changes are ready, test them together in batch, once tests pass, merge to main. Then open a new release branch for upcoming changes.
Only the foreman should merge to main. The foreman also controls who can merge to the release branch at any given time.
Its the foremans responsibility to make sure agents have appropriate work, and that the quality of the work is high.

## GUIraffe specifics
- Read docs/architecture.md and docs/contributing/api-conventions.md first. GPUI, GPUI Kit, Taffy and the Mermaid renderer are forked into crates/ (guiraffe-gpui*, docs/gpui-fork.md); import `guiraffe_gpui`.
- Worktrees live in `worktrees/<branch>`; branch off the current release branch; never merge yourself, report to the foreman.
- Gate: `cargo test -p <crate>` and `cargo clippy -p <crate> --all-targets -- -D warnings` pass, `cargo fmt`.
- No `unwrap`/`expect` in library code; split pure logic from GPUI and test it; add GPUI TestAppContext tests for interaction.
- Don't edit other crates' files except to add workspace deps; ask the foreman.
- Build isolation: each worktree builds into its OWN target dir (the default `target/` inside the worktree). Never point CARGO_TARGET_DIR at another worktree's or the main checkout's target dir; mixing branches in one target dir links stale crate versions and produces false gate failures. Keep TMPDIR and build output out of /tmp (small RAM disk).
- Gates must include: the workspace tests, `cargo test -p guiraffe-bench` (allocation gates), per-crate doctests, clippy -D warnings, fmt; look at every changed golden. Run `scripts/gate.sh` (add `--regen` to regenerate goldens first); it does all of this.
- `scripts/ci-local.sh --all` must pass before every push to GitHub, no exceptions (every CI job in docker, drawn with lavapipe). `scripts/gate.sh --regen` does not regenerate the `.lavapipe.png` overrides; `scripts/ci-local.sh --regen-lavapipe` does. Look at every changed override next to its GPU golden: only anti-aliasing may differ. See docs/testing.md.
- Building blocks over widgets: GUIraffe provides highly optimised, composable building blocks and orientation-generic base controls; app-specific widgets belong in the app (Passage builds its own from the blocks). Answer a widget request with the missing block. See the "Building blocks" issue. GUIraffe owns general-purpose (Mantine-style) controls plus extensible bases such as DopeSheet (animation editors) and TracksView (scheduling and sequencing); apps build their domain controls on them. Many app-shaped controls are compositions of general ones: a meter is a progress bar; curves and waveforms are charts or the curve editor. Apps ask GUIraffe only for bugs, block and API gaps, or changes to GUIraffe-owned controls.
- Triage every app (Passage) request first: (1) does it belong in GUIraffe or the app? (2) If the app, is a GUIraffe gap (a primitive, block or API) stopping the app doing it itself? Fix that root cause and let the app build it. Build in GUIraffe only broadly useful components or changes, or work clearly in its domain (blocks, rendering and compositing performance, the state model). Apps state needs; GUIraffe designs the APIs (cohesive, clear, clean, broadly useful, fast). Treat an app's proposed API as a hint about the need, not the spec.
- Don't commit test reports, logs, review write-ups or handover notes. Durable facts go in docs/, KNOWN_ISSUES.md or ROADMAP.md.
