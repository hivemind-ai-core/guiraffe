"""List changed public crates in dependency order, or reject an inconsistent release."""
import json
import os
from pathlib import Path
import subprocess
import tomllib


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def plan(base):
    root = Path.cwd()
    metadata = json.loads(output("cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"))
    public = {p["name"]: p for p in metadata["packages"] if p["publish"] != []}
    order = [line for line in Path("scripts/publish-order.txt").read_text().splitlines()
             if line and not line.startswith("#")]
    if len(set(order)) != len(order) or set(order) != public.keys():
        raise SystemExit("Update scripts/publish-order.txt to list every public crate exactly once")

    lock = tomllib.loads(output("git", "show", f"{base}:Cargo.lock"))
    previous = {p["name"]: p["version"] for p in lock["package"] if "source" not in p}
    files = output("git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD").split("\0")
    selected = []
    errors = []
    for name in order:
        package = public[name]
        manifest = Path(package["manifest_path"]).relative_to(root)
        folder = manifest.parent
        paths = [Path(f).relative_to(folder) for f in files if Path(f).is_relative_to(folder)]
        # Ignore test-only and documentation edits. A real manifest change (e.g.
        # a feature or a required dependency minimum) can itself change a crate.
        changed = any(
            p.parts[0] not in {"tests", "examples", "benches", "Cargo.toml", "Cargo.lock"}
            and p.parts[:2] not in {("src", "tests"), ("src", "tests.rs")}
            and p.suffix != ".md"
            for p in paths
        )
        if name in previous and Path("Cargo.toml") in paths:
            old = tomllib.loads(output("git", "show", f"{base}:{manifest}"))
            new = tomllib.loads(manifest.read_text())
            for doc in (old, new):
                doc["package"].pop("version", None)
            changed |= old != new
        version = package["version"]
        if previous.get(name) == version:
            if changed:
                errors.append(f"{name}: product changes since {base} need a new crate version")
        elif name in previous and not changed:
            errors.append(f"{name}: version changed without product changes since {base}")
        else:
            selected.append((name, version))
    # Updating the umbrella alone must also move a consumer's existing lockfile.
    # Require explicit minimums, including for fixes behind an older facade.
    if selected and "guiraffe" in public:
        versions = dict(selected)
        if "guiraffe" not in versions:
            errors.append("Include the guiraffe umbrella and update its dependency minimums")
        deps = {d["name"]: d["req"] for d in public["guiraffe"]["dependencies"]
                if d["kind"] == "normal" or d["kind"] is None}
        for name, version in selected:
            if name != "guiraffe" and deps.get(name) != f"^{version}":
                errors.append(f"guiraffe must require {name} {version} for this batch")
    if errors:
        raise SystemExit("\n".join(errors))
    return selected


if __name__ == "__main__":
    base = os.environ.get("RELEASE_BASE") or output("git", "describe", "--tags", "--match", "v[0-9]*", "--abbrev=0", "HEAD^")
    for item in plan(base):
        print(*item)
