// GUIraffe adaptation of gpui-kit-assets 0.9.1 (see NOTICE-kit).
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

pub fn generate(
    files: &BTreeMap<String, String>,
    kit: &BTreeMap<String, String>,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut icons = BTreeMap::new();
    for path in files.keys() {
        let stem = path.trim_start_matches("icons/").trim_end_matches(".svg");
        // Preserve the established ArrowUp01 spelling for arrow-up-0-1 etc.
        let variant = match stem {
            "arrow-up-01" => "ArrowUpDigits01".into(),
            "arrow-up-10" => "ArrowUpDigits10".into(),
            "arrow-down-01" => "ArrowDownDigits01".into(),
            "arrow-down-10" => "ArrowDownDigits10".into(),
            _ => stem
                .split(['-', '_', '.'])
                .filter_map(|part| {
                    let mut chars = part.chars();
                    Some(format!(
                        "{}{}",
                        chars.next()?.to_ascii_uppercase(),
                        chars.as_str().to_ascii_lowercase()
                    ))
                })
                .collect::<String>(),
        };
        assert!(
            icons.insert(variant, path).is_none(),
            "duplicate icon variant: {stem}"
        );
    }
    assert!(!icons.is_empty(), "bundled icons must not be empty");
    let mut code = String::from(
        "/// Names of all bundled Lucide and GPUI Kit icons.\n#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, guiraffe_gpui::IntoElement)]\npub enum IconName {\n",
    );
    for variant in icons.keys() {
        writeln!(code, "    {variant},")?;
    }
    code.push_str("}\nimpl IconName {\n    /// Every bundled icon in variant-name order.\n    pub const ALL: &'static [Self] = &[\n");
    for variant in icons.keys() {
        writeln!(code, "        Self::{variant},")?;
    }
    code.push_str("    ];\n    /// The path understood by the bundled asset source.\n    pub fn path(self) -> guiraffe_gpui::SharedString {\n        match self {\n");
    for (variant, path) in &icons {
        writeln!(code, "            Self::{variant} => {path:?},")?;
    }
    code.push_str("        }.into()\n    }\n}\n");
    code.push_str("#[doc(hidden)]\n#[allow(non_upper_case_globals)]\npub mod embedded {\n");
    for (variant, path) in &icons {
        // Selected bundles preserve the Kit revision for existing names.
        let file = kit.get(*path).unwrap_or(&files[*path]);
        writeln!(
            code,
            "pub const {variant}: (&str, &[u8]) = ({path:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{file}\")));"
        )?;
    }
    code.push_str("}\n");
    fs::write(output.join("icon_name.rs"), code)?;
    Ok(())
}
