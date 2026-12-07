//! The `tyde.toml` manifest: what it contains, how it is read and written.
//!
//! ```toml
//! tyde = 1
//!
//! [project]
//! name = "Pendulum"
//! main = "main.typ"
//!
//! [structure]
//! theme = "theme.typ"
//! components = "components"
//! assets = "assets"
//! bibliography = "refs.bib"
//! ```
//!
//! Every key but `project.name` has a default. Keys TyDE does not know are kept and written back,
//! so a newer TyDE (or a user) can add settings without an older one dropping them.

use anyhow::{bail, Context as _};
use serde::{Deserialize, Serialize};

/// The file name of the manifest at a project's root.
pub const MANIFEST_FILE: &str = "tyde.toml";

/// The manifest format version this crate reads and writes.
pub const MANIFEST_VERSION: u32 = 1;

/// The parsed contents of `tyde.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Format version (`tyde = 1`). A missing key reads as the current version.
    #[serde(default = "default_version")]
    pub tyde: u32,
    /// The `[project]` table.
    pub project: ProjectSection,
    /// The `[structure]` table. Missing entirely means all defaults.
    #[serde(default)]
    pub structure: StructureSection,
    /// Top-level keys and tables this version does not know, kept for round-tripping.
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// The `[project]` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSection {
    /// Human-readable project name, shown in the title bar.
    pub name: String,
    /// The content file compiled as the document root, relative to the project root.
    #[serde(default = "default_main")]
    pub main: String,
    /// Unknown keys, kept for round-tripping.
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// The `[structure]` table: where the parts of the assisted structure live, relative to the
/// project root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StructureSection {
    /// The theme file holding `#let tokens = (...)` and `theme(body)`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// The folder of component files (`*.typ`, not searched recursively).
    #[serde(default = "default_components")]
    pub components: String,
    /// The folder of images and data.
    #[serde(default = "default_assets")]
    pub assets: String,
    /// The bibliography file. Optional: it may also simply not exist.
    #[serde(
        default = "default_bibliography",
        skip_serializing_if = "Option::is_none"
    )]
    pub bibliography: Option<String>,
    /// Unknown keys, kept for round-tripping.
    #[serde(flatten)]
    pub extra: toml::Table,
}

fn default_version() -> u32 {
    MANIFEST_VERSION
}
fn default_main() -> String {
    "main.typ".into()
}
fn default_theme() -> String {
    "theme.typ".into()
}
fn default_components() -> String {
    "components".into()
}
fn default_assets() -> String {
    "assets".into()
}
fn default_bibliography() -> Option<String> {
    Some("refs.bib".into())
}

impl Default for StructureSection {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            components: default_components(),
            assets: default_assets(),
            bibliography: default_bibliography(),
            extra: toml::Table::new(),
        }
    }
}

impl Manifest {
    /// A manifest with the given name and main file and the default structure.
    pub fn new(name: impl Into<String>, main: impl Into<String>) -> Self {
        Self {
            tyde: MANIFEST_VERSION,
            project: ProjectSection {
                name: name.into(),
                main: main.into(),
                extra: toml::Table::new(),
            },
            structure: StructureSection::default(),
            extra: toml::Table::new(),
        }
    }

    /// Parses a manifest, rejecting versions newer than [`MANIFEST_VERSION`] and paths that are
    /// absolute or climb out of the project.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let manifest: Self = toml::from_str(text).context("tyde.toml is not a valid manifest")?;
        if manifest.tyde == 0 || manifest.tyde > MANIFEST_VERSION {
            bail!(
                "tyde.toml has format version {}, this TyDE reads version {MANIFEST_VERSION}",
                manifest.tyde
            );
        }
        let s = &manifest.structure;
        for (key, value) in [
            ("project.main", Some(&manifest.project.main)),
            ("structure.theme", Some(&s.theme)),
            ("structure.components", Some(&s.components)),
            ("structure.assets", Some(&s.assets)),
            ("structure.bibliography", s.bibliography.as_ref()),
        ] {
            if let Some(value) = value {
                check_relative(key, value)?;
            }
        }
        Ok(manifest)
    }

    /// Serialises the manifest as TOML, unknown keys included.
    pub fn to_toml(&self) -> String {
        // Serialising plain strings, integers and `toml::Table`s cannot fail.
        toml::to_string(self).expect("manifest serialises")
    }
}

/// Rejects absolute paths and `..` components: everything a manifest names stays in the project.
fn check_relative(key: &str, value: &str) -> anyhow::Result<()> {
    let path = std::path::Path::new(value);
    if value.is_empty() {
        bail!("tyde.toml: `{key}` is empty");
    }
    if path.is_absolute()
        || path.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        bail!("tyde.toml: `{key}` must be a path inside the project, got {value:?}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_manifest_gets_defaults() {
        let m = Manifest::parse("[project]\nname = \"P\"\n").unwrap();
        assert_eq!(m.tyde, 1);
        assert_eq!(m.project.main, "main.typ");
        assert_eq!(m.structure, StructureSection::default());
        assert_eq!(m.structure.bibliography.as_deref(), Some("refs.bib"));
    }

    #[test]
    fn round_trip_keeps_unknown_keys() {
        let text = r#"
tyde = 1
future = "yes"

[project]
name = "P"
main = "doc.typ"
authors = ["A"]

[structure]
theme = "style/theme.typ"
fonts = "fonts"

[export]
pdf-standard = "a-2b"
"#;
        let m = Manifest::parse(text).unwrap();
        assert_eq!(m.project.main, "doc.typ");
        assert_eq!(m.structure.theme, "style/theme.typ");
        assert!(m.extra.contains_key("future"));
        assert!(m.extra.contains_key("export"));
        assert!(m.project.extra.contains_key("authors"));
        assert!(m.structure.extra.contains_key("fonts"));

        let written = m.to_toml();
        assert!(written.starts_with("tyde = 1"), "{written}");
        assert_eq!(Manifest::parse(&written).unwrap(), m);
    }

    #[test]
    fn new_manifest_round_trips() {
        let m = Manifest::new("Name with \"quotes\"", "main.typ");
        assert_eq!(Manifest::parse(&m.to_toml()).unwrap(), m);
    }

    #[test]
    fn rejects_newer_version_and_escaping_paths() {
        let err = Manifest::parse("tyde = 2\n[project]\nname = \"P\"\n").unwrap_err();
        assert!(err.to_string().contains("version 2"), "{err}");
        assert!(Manifest::parse("[project]\nname = \"P\"\nmain = \"../x.typ\"\n").is_err());
        assert!(Manifest::parse("[project]\nname = \"P\"\nmain = \"/x.typ\"\n").is_err());
        assert!(
            Manifest::parse("[project]\nmain = \"x.typ\"\n").is_err(),
            "name is required"
        );
        assert!(Manifest::parse("not toml").is_err());
    }
}
