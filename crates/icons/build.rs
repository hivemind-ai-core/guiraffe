//! Embed every vendored Lucide SVG as a sorted `(path, bytes)` table.
use std::{fmt::Write, path::Path};

fn main() {
    // Read the manifest dir at run time: `env!` would bake in the path of whichever checkout
    // first compiled this script, and a cached script from a deleted worktree then silently
    // embedded zero icons.
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into());
    let dir = Path::new(&manifest).join("assets/lucide");
    println!("cargo:rerun-if-changed={}", dir.display());
    let names: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".svg"))
            .collect(),
        Err(e) => panic!("guiraffe-icons: cannot read {}: {e}", dir.display()),
    };
    assert!(
        names.len() > 1000,
        "guiraffe-icons: only {} icons found in {}",
        names.len(),
        dir.display()
    );
    // GUIraffe's own icons (interpolation modes, ...) sit beside Lucide's under `icons/`.
    let own = Path::new(&manifest).join("assets/guiraffe");
    println!("cargo:rerun-if-changed={}", own.display());
    let mut entries: Vec<(String, std::path::PathBuf)> =
        names.iter().map(|n| (n.clone(), dir.join(n))).collect();
    if let Ok(rd) = std::fs::read_dir(&own) {
        for e in rd.filter_map(|e| e.ok()) {
            if let Ok(n) = e.file_name().into_string()
                && n.ends_with(".svg")
            {
                assert!(
                    !names.contains(&n),
                    "guiraffe-icons: {n} would shadow the Lucide icon of the same name"
                );
                entries.push((n, own.join(e.file_name())));
            }
        }
    }
    entries.sort();
    let mut out = String::from("pub(crate) static ICONS: &[(&str, &[u8])] = &[\n");
    for (n, path) in &entries {
        let _ = writeln!(
            out,
            "    (\"icons/{n}\", include_bytes!(\"{}\")),",
            path.display()
        );
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap_or_else(|_| ".".into())).join("icons.rs");
    if let Err(e) = std::fs::write(&dest, out) {
        println!("cargo:warning=writing icon table: {e}");
    }
}
