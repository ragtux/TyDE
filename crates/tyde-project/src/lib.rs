//! TyDE projects, free of gpui: detecting, reading and setting up the assisted project structure.
//!
//! A *TyDE project* is a folder with a `tyde.toml` manifest and this layout (paths configurable
//! in the manifest):
//!
//! ```text
//! tyde.toml             manifest
//! main.typ              content: markup plus calls to known components only
//! theme.typ             `#let tokens = (...)` + `theme(body)`
//! components/*.typ      component functions with named parameters
//! assets/               images, data
//! refs.bib              bibliography (optional)
//! ```
//!
//! [`Project::discover`] finds the project around a path, [`Project::index`] lists components
//! and theme tokens for the Inspector, [`check_content`] finds what Flow view cannot edit, and
//! [`Project::scaffold`] / [`Project::adopt`] set a project up. For the Inspector, [`Call`] reads
//! a component call's arguments and makes the edit that changes one, and [`value`] reads and
//! writes the values of its controls.

mod call;
mod check;
mod index;
mod manifest;
pub mod value;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _};

pub use call::{bind, binds_name, call_snippet, ArgMode, Binding, Call, CallArg, TextEdit};
pub use check::{
    check_content, is_builtin, ContentDiagnostic, DiagnosticKind, BUILTIN_CALLABLES, THEME_FUNCTION,
};
pub use index::{
    index_components, index_tokens, infer_kind, Component, Param, ParamMode, Token, ValueKind,
    TOKENS_BINDING,
};
pub use manifest::{Manifest, ProjectSection, StructureSection, MANIFEST_FILE, MANIFEST_VERSION};

/// A loaded TyDE project.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// The folder holding `tyde.toml`. Absolute.
    pub root: PathBuf,
    /// The parsed manifest.
    pub manifest: Manifest,
}

/// The result of [`Project::discover`].
// Made once per opened folder; boxing the project would only add noise for callers.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Discovery {
    /// A project encloses the path.
    Project(Project),
    /// No usable project: the app opens the folder plainly and offers "Set up as project".
    Plain {
        /// The folder to offer setting up: the folder of the manifest when one was found but is
        /// unusable, else the folder of the given path.
        folder: PathBuf,
        /// Why this is not a project.
        reason: PlainReason,
    },
}

/// Why [`Project::discover`] found no usable project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlainReason {
    /// No `tyde.toml` in the folder or any parent.
    NoManifest,
    /// A `tyde.toml` exists but cannot be read or parsed. Holds the error message.
    InvalidManifest(String),
    /// The manifest names a main file that does not exist. Holds its path.
    MissingMain(PathBuf),
}

impl std::fmt::Display for PlainReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoManifest => write!(f, "this folder is not a TyDE project (no {MANIFEST_FILE})"),
            Self::InvalidManifest(err) => write!(f, "{MANIFEST_FILE} cannot be used: {err}"),
            Self::MissingMain(path) => {
                write!(
                    f,
                    "the main file {} named in {MANIFEST_FILE} is missing",
                    path.display()
                )
            }
        }
    }
}

/// Everything the Inspector needs from the project's code files.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectIndex {
    /// Components from all component files, ordered by file name, then position.
    pub components: Vec<Component>,
    /// Entries of the theme's tokens dictionary.
    pub tokens: Vec<Token>,
    /// Non-fatal problems: unreadable files, duplicate component names, a missing theme.
    pub problems: Vec<String>,
}

impl ProjectIndex {
    /// The component with this name.
    pub fn component(&self, name: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.name == name)
    }

    /// The token with this (dotted) key.
    pub fn token(&self, key: &str) -> Option<&Token> {
        self.tokens.iter().find(|t| t.key == key)
    }

    /// The tokens `component` reads, each once, in order of first use: every read resolved to
    /// the longest known key it starts with (`note.lighten` reads `note`).
    pub fn tokens_read(&self, component: &Component) -> Vec<&Token> {
        let mut out: Vec<&Token> = Vec::new();
        for read in &component.reads {
            let found = self
                .tokens
                .iter()
                .filter(|t| {
                    read == &t.key
                        || read
                            .strip_prefix(t.key.as_str())
                            .is_some_and(|rest| rest.starts_with('.'))
                })
                .max_by_key(|t| t.key.len());
            if let Some(token) = found {
                if !out.iter().any(|t| t.key == token.key) {
                    out.push(token);
                }
            }
        }
        out
    }

    /// Checks a content file against this project's components; see [`check_content`].
    pub fn check_content(&self, text: &str) -> Vec<ContentDiagnostic> {
        check_content(text, |name| self.component(name).is_some())
    }
}

/// The files of the built-in project template, as (relative path, contents). `tyde.toml` is
/// generated separately so the project name is escaped properly.
pub const TEMPLATE_FILES: &[(&str, &str)] = &[
    ("main.typ", include_str!("../templates/default/main.typ")),
    ("theme.typ", include_str!("../templates/default/theme.typ")),
    (
        "components/callout.typ",
        include_str!("../templates/default/components/callout.typ"),
    ),
    (
        "assets/pendulum.svg",
        include_str!("../templates/default/assets/pendulum.svg"),
    ),
    ("refs.bib", include_str!("../templates/default/refs.bib")),
];

impl Project {
    /// Walks up from `path` (a file or folder) to the nearest folder with a `tyde.toml` and loads
    /// the project there. The search stops at the first manifest found, usable or not.
    pub fn discover(path: &Path) -> Discovery {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let start = if path.is_file() {
            path.parent().map(Path::to_path_buf).unwrap_or(path)
        } else {
            path
        };
        let Some(root) = start
            .ancestors()
            .find(|dir| dir.join(MANIFEST_FILE).is_file())
        else {
            return Discovery::Plain {
                folder: start,
                reason: PlainReason::NoManifest,
            };
        };
        let root = root.to_path_buf();
        match Self::load(&root) {
            Ok(project) => {
                let main = project.main_path();
                if main.is_file() {
                    Discovery::Project(project)
                } else {
                    Discovery::Plain {
                        folder: root,
                        reason: PlainReason::MissingMain(main),
                    }
                }
            }
            Err(err) => Discovery::Plain {
                folder: root,
                reason: PlainReason::InvalidManifest(format!("{err:#}")),
            },
        }
    }

    /// Loads the project whose `tyde.toml` is directly in `root`.
    pub fn load(root: &Path) -> anyhow::Result<Self> {
        let root = std::path::absolute(root)?;
        let manifest_path = root.join(MANIFEST_FILE);
        let text = fs::read_to_string(&manifest_path)
            .with_context(|| format!("reading {}", manifest_path.display()))?;
        Ok(Self {
            manifest: Manifest::parse(&text)?,
            root,
        })
    }

    /// Path of `tyde.toml`.
    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(MANIFEST_FILE)
    }

    /// Path of the main content file.
    pub fn main_path(&self) -> PathBuf {
        self.root.join(&self.manifest.project.main)
    }

    /// Path of the theme file.
    pub fn theme_path(&self) -> PathBuf {
        self.root.join(&self.manifest.structure.theme)
    }

    /// Path of the components folder.
    pub fn components_dir(&self) -> PathBuf {
        self.root.join(&self.manifest.structure.components)
    }

    /// Path of the assets folder.
    pub fn assets_dir(&self) -> PathBuf {
        self.root.join(&self.manifest.structure.assets)
    }

    /// Path of the bibliography, if the manifest names one and it exists.
    pub fn bibliography_path(&self) -> Option<PathBuf> {
        let path = self
            .root
            .join(self.manifest.structure.bibliography.as_ref()?);
        path.is_file().then_some(path)
    }

    /// The component files (`*.typ` directly in the components folder), sorted by name. A
    /// missing folder gives an empty list.
    pub fn component_files(&self) -> io::Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        let entries = match fs::read_dir(self.components_dir()) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(files),
            Err(err) => return Err(err),
        };
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "typ") && path.is_file() {
                files.push(path);
            }
        }
        files.sort();
        Ok(files)
    }

    /// Reads and indexes the component files and the theme. Component file paths in the result
    /// are relative to the project root. Problems are collected rather than failing the index.
    pub fn index(&self) -> ProjectIndex {
        let mut index = ProjectIndex::default();
        match self.component_files() {
            Ok(files) => {
                for path in files {
                    let rel = path.strip_prefix(&self.root).unwrap_or(&path);
                    match fs::read_to_string(&path) {
                        Ok(text) => index.components.extend(index_components(rel, &text)),
                        Err(err) => index.problems.push(format!("{}: {err}", rel.display())),
                    }
                }
            }
            Err(err) => index
                .problems
                .push(format!("reading the components folder: {err}")),
        }
        for (i, c) in index.components.iter().enumerate() {
            if let Some(first) = index.components[..i].iter().find(|d| d.name == c.name) {
                index.problems.push(format!(
                    "component `{}` is defined in both {} and {}",
                    c.name,
                    first.file.display(),
                    c.file.display()
                ));
            }
        }
        match fs::read_to_string(self.theme_path()) {
            Ok(text) => index.tokens = index_tokens(&text),
            Err(err) => index
                .problems
                .push(format!("{}: {err}", self.manifest.structure.theme)),
        }
        index
    }

    /// Creates a new project named `name` in `dir` (created if needed) from the built-in
    /// template: `tyde.toml`, `main.typ`, `theme.typ`, `components/callout.typ`, an asset and
    /// `refs.bib`. Fails without writing anything if any of those files already exists.
    pub fn scaffold(dir: &Path, name: &str) -> anyhow::Result<Self> {
        let manifest = Manifest::new(name, "main.typ");
        let manifest_text = manifest.to_toml();
        let files: Vec<(&str, &str)> = std::iter::once((MANIFEST_FILE, manifest_text.as_str()))
            .chain(TEMPLATE_FILES.iter().copied())
            .collect();
        let existing: Vec<&str> = files
            .iter()
            .map(|(rel, _)| *rel)
            .filter(|rel| dir.join(rel).exists())
            .collect();
        if !existing.is_empty() {
            bail!(
                "{} already contains {}; not overwriting",
                dir.display(),
                existing.join(", ")
            );
        }
        for (rel, contents) in files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            write_new(&path, contents)?;
        }
        Self::load(dir)
    }

    /// Turns an existing folder into a project by writing only `tyde.toml`, naming `main`
    /// (relative to `dir`) as the main file and the folder name as the project name. The rest of
    /// the structure keeps its defaults whether or not those files exist. Fails if `dir` already
    /// has a manifest or `main` does not exist.
    pub fn adopt(dir: &Path, main: &Path) -> anyhow::Result<Self> {
        let dir = std::path::absolute(dir)?;
        let main_rel = if main.is_absolute() {
            main.strip_prefix(&dir)
                .with_context(|| format!("{} is not inside {}", main.display(), dir.display()))?
        } else {
            main
        };
        if !dir.join(main_rel).is_file() {
            bail!("main file {} does not exist", dir.join(main_rel).display());
        }
        let main_str = main_rel
            .to_str()
            .context("the main file path is not valid UTF-8")?
            .replace('\\', "/");
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_string();
        let manifest = Manifest::new(name, main_str);
        // Validate the same way loading would (e.g. no `..` in the main path).
        Manifest::parse(&manifest.to_toml())?;
        write_new(&dir.join(MANIFEST_FILE), &manifest.to_toml())?;
        Self::load(&dir)
    }
}

/// Writes a file that must not exist yet.
fn write_new(path: &Path, contents: &str) -> anyhow::Result<()> {
    use std::io::Write as _;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    file.write_all(contents.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_discover_and_index() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("pendulum");
        let project = Project::scaffold(&dir, "Pendulum").unwrap();
        assert_eq!(project.manifest.project.name, "Pendulum");
        let manifest = fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap();
        assert!(manifest.starts_with("tyde = 1\n"), "{manifest}");
        for (rel, _) in TEMPLATE_FILES {
            assert!(dir.join(rel).is_file(), "{rel}");
        }
        assert!(project.bibliography_path().is_some());

        // Discovery from the main file, a nested folder and the root all find the project.
        for start in [dir.join("main.typ"), dir.join("components"), dir.clone()] {
            match Project::discover(&start) {
                Discovery::Project(p) => assert_eq!(p.root, project.root),
                other => panic!("{start:?}: {other:?}"),
            }
        }

        let index = project.index();
        assert!(index.problems.is_empty(), "{:?}", index.problems);
        let callout = index.component("callout").expect("callout indexed");
        assert_eq!(callout.file, Path::new("components/callout.typ"));
        assert_eq!(
            callout.param("kind").unwrap().kind,
            ValueKind::Enum(vec!["note".into(), "warning".into(), "tip".into()])
        );
        assert_eq!(index.token("accent").unwrap().kind, ValueKind::Color);
        assert_eq!(index.token("body-size").unwrap().kind, ValueKind::Length);
        let read: Vec<&str> = index
            .tokens_read(callout)
            .iter()
            .map(|t| t.key.as_str())
            .collect();
        assert!(
            !read.is_empty() && read.iter().all(|k| index.token(k).is_some()),
            "{read:?}"
        );

        // The sample content stays inside the Flow subset.
        let main = fs::read_to_string(project.main_path()).unwrap();
        assert_eq!(index.check_content(&main), vec![]);
    }

    #[test]
    fn scaffold_refuses_to_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("main.typ"), "mine").unwrap();
        let err = Project::scaffold(tmp.path(), "P").unwrap_err();
        assert!(err.to_string().contains("main.typ"), "{err}");
        assert_eq!(
            fs::read_to_string(tmp.path().join("main.typ")).unwrap(),
            "mine"
        );
        assert!(!tmp.path().join(MANIFEST_FILE).exists(), "nothing written");
    }

    #[test]
    fn discover_plain_folder_and_broken_projects() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("notes");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.typ"), "= A").unwrap();
        match Project::discover(&dir.join("a.typ")) {
            Discovery::Plain { folder, reason } => {
                assert_eq!(folder, dir);
                assert_eq!(reason, PlainReason::NoManifest);
            }
            other => panic!("{other:?}"),
        }

        fs::write(dir.join(MANIFEST_FILE), "[project]\n").unwrap();
        match Project::discover(&dir) {
            Discovery::Plain {
                reason: PlainReason::InvalidManifest(msg),
                ..
            } => {
                assert!(msg.contains("name"), "{msg}")
            }
            other => panic!("{other:?}"),
        }

        fs::write(dir.join(MANIFEST_FILE), "[project]\nname = \"N\"\n").unwrap();
        match Project::discover(&dir) {
            Discovery::Plain {
                reason: PlainReason::MissingMain(p),
                ..
            } => {
                assert_eq!(p, dir.join("main.typ"))
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn adopt_writes_only_the_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("thesis");
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/thesis.typ"), "= Thesis").unwrap();

        assert!(Project::adopt(&dir, Path::new("missing.typ")).is_err());
        let project = Project::adopt(&dir, &dir.join("src/thesis.typ")).unwrap();
        assert_eq!(project.manifest.project.name, "thesis");
        assert_eq!(project.manifest.project.main, "src/thesis.typ");
        let mut entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        entries.sort();
        assert_eq!(entries, ["src", MANIFEST_FILE]);
        assert!(matches!(
            Project::discover(&dir.join("src")),
            Discovery::Project(_)
        ));

        // Missing theme and components are problems, not failures.
        let index = project.index();
        assert!(index.components.is_empty());
        assert_eq!(index.problems.len(), 1, "{:?}", index.problems);

        assert!(
            Project::adopt(&dir, Path::new("src/thesis.typ")).is_err(),
            "already adopted"
        );
    }

    #[test]
    fn index_reports_duplicate_components() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("main.typ"), "").unwrap();
        fs::write(dir.join("theme.typ"), "#let tokens = (a: 1)").unwrap();
        fs::create_dir(dir.join("components")).unwrap();
        fs::write(dir.join("components/a.typ"), "#let box2(x: 1) = x").unwrap();
        fs::write(dir.join("components/b.typ"), "#let box2(y: 2) = y").unwrap();
        fs::write(dir.join("components/notes.md"), "ignored").unwrap();
        let project = Project::adopt(dir, Path::new("main.typ")).unwrap();
        let index = project.index();
        assert_eq!(index.components.len(), 2);
        assert_eq!(index.problems.len(), 1);
        assert!(index.problems[0].contains("box2"));
    }

    /// Compiles the scaffolded template with the `typst` CLI when it is on PATH and requires a
    /// clean run: exit status 0 and nothing on stderr (no warnings).
    #[test]
    fn scaffolded_template_compiles() {
        let Ok(version) = std::process::Command::new("typst")
            .arg("--version")
            .output()
        else {
            eprintln!("typst not on PATH; skipping the compile check");
            return;
        };
        eprintln!(
            "compiling with {}",
            String::from_utf8_lossy(&version.stdout).trim()
        );
        let tmp = tempfile::tempdir().unwrap();
        Project::scaffold(tmp.path(), "Compile check").unwrap();
        let out = std::process::Command::new("typst")
            .args(["compile", "main.typ", "out.pdf"])
            .current_dir(tmp.path())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "typst failed:\n{stderr}");
        assert!(stderr.trim().is_empty(), "typst warned:\n{stderr}");
        assert!(tmp.path().join("out.pdf").is_file());
    }
}
