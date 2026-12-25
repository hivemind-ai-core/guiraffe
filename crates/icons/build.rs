// GUIraffe adaptation of gpui-kit-assets 0.9.1 (see NOTICE-kit).
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    path::PathBuf,
};

mod catalogue;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = PathBuf::from(env::var("OUT_DIR")?);
    let mut files = BTreeMap::new();
    let mut kit = BTreeMap::new();
    // GUIraffe has always preferred its Lucide revision over Kit's fallback.
    for dir in ["assets/kit", "assets/lucide", "assets/guiraffe"] {
        println!("cargo:rerun-if-changed={dir}");
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "svg") {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("invalid SVG filename")?;
            let key = format!("icons/{name}");
            let source = format!("{dir}/{name}");
            if dir == "assets/kit" {
                kit.insert(key.clone(), source.clone());
            }
            let prior = files.insert(key, source);
            assert!(
                dir != "assets/guiraffe" || prior.is_none(),
                "shadowed icon: {name}"
            );
        }
    }
    assert!(files.len() > 2000, "missing Lucide catalogue");
    println!("cargo:rerun-if-changed=default-icons.txt");
    let defaults = fs::read_to_string("default-icons.txt")?;
    let paths: BTreeSet<_> = defaults.lines().filter(|s| !s.is_empty()).collect();
    let compact: BTreeMap<_, _> = kit
        .iter()
        .filter(|(path, _)| paths.contains(path.as_str()))
        .map(|(path, file)| (path.clone(), file.clone()))
        .collect();
    assert!(
        !compact.is_empty() && compact.len() == paths.len(),
        "missing component SVG"
    );
    let mut code = String::new();
    for (name, table) in [("ICONS", &files), ("COMPONENT_ICONS", &compact)] {
        writeln!(code, "static {name}: IconTable = &[")?;
        for (path, file) in table {
            writeln!(
                code,
                "({path:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{file}\"))),"
            )?;
        }
        code.push_str("];\n");
    }
    fs::write(output.join("icons.rs"), code)?;
    catalogue::generate(&files, &kit, &output)?;
    Ok(())
}
