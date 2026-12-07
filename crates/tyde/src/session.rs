//! What a window has open: the folder, the file, and the folder's listing. No gpui here.
//!
//! This is the shell's stand-in for the real model. `tyde-project` will say whether the
//! folder is a TyDE project and `tyde-world` will own the file's text; until then the
//! shell reads the disk itself, once, when a file is opened.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The three ways to look at a document (`CLAUDE.md`, "Three modes").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Source,
    Flow,
    Page,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Source, Mode::Flow, Mode::Page];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Source => "Source",
            Mode::Flow => "Flow",
            Mode::Page => "Page",
        }
    }

    pub fn next(self) -> Mode {
        match self {
            Mode::Source => Mode::Flow,
            Mode::Flow => Mode::Page,
            Mode::Page => Mode::Source,
        }
    }
}

/// The left panel's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftTab {
    Document,
    Components,
    Files,
}

impl LeftTab {
    pub const ALL: [LeftTab; 3] = [LeftTab::Document, LeftTab::Components, LeftTab::Files];

    pub fn label(self) -> &'static str {
        match self {
            LeftTab::Document => "Document",
            LeftTab::Components => "Components",
            LeftTab::Files => "Files",
        }
    }
}

/// What the command line named: the folder to show and the file to open in it.
pub struct Opened {
    pub root: PathBuf,
    pub file: Option<PathBuf>,
    /// The mode to start in: Source for a file named outright, Flow for a folder.
    pub mode: Mode,
}

/// A folder opens with its `main.typ`, else its first `.typ` file by name; a file opens
/// in its own folder. A path that does not exist is taken as a folder and shows empty.
pub fn resolve(arg: Option<&Path>) -> Opened {
    let path = arg
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    if path.is_file() {
        let root = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        return Opened {
            root,
            file: Some(path),
            mode: Mode::Source,
        };
    }
    let main = path.join("main.typ");
    let file = if main.is_file() {
        Some(main)
    } else {
        read_dir(&path)
            .into_iter()
            .find(|e| !e.is_dir && is_typst(&e.path))
            .map(|e| e.path)
    };
    Opened {
        root: path,
        file,
        mode: Mode::Flow,
    }
}

pub fn is_typst(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "typ")
}

/// A file as the shell holds it: read once, never written.
pub struct Document {
    pub path: PathBuf,
    pub lines: Vec<String>,
    pub words: usize,
}

impl Document {
    pub fn load(path: &Path) -> std::io::Result<Document> {
        let bytes = std::fs::read(path)?;
        Ok(Document::from_text(path, &String::from_utf8_lossy(&bytes)))
    }

    pub fn from_text(path: &Path, text: &str) -> Document {
        Document {
            path: path.to_path_buf(),
            lines: text.lines().map(str::to_string).collect(),
            words: count_words(text),
        }
    }

    pub fn file_name(&self) -> String {
        name_of(&self.path)
    }
}

/// Words of the source text: runs of non-space characters holding a letter or a digit,
/// so `=`, `#[` and `$` alone do not count. The typeset document's count will come from
/// the compiler; this is the file's.
pub fn count_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count()
}

/// `1234567` as `1,234,567`, as the status bar writes counts.
pub fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// One entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

/// A folder's entries, folders first, each group by name without regard to case. Hidden
/// entries and build output are left out.
pub fn read_dir(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "target" {
                return None;
            }
            // `metadata` follows links, so a link to a folder lists as one.
            let is_dir = std::fs::metadata(e.path())
                .map(|m| m.is_dir())
                .unwrap_or(false);
            Some(Entry {
                path: e.path(),
                name,
                is_dir,
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries
}

/// A row of the Files tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRow {
    pub entry: Entry,
    pub depth: usize,
    pub expanded: bool,
}

/// The Files tab's model: the folder as rows, folders opened on demand.
pub struct FileTree {
    pub root: PathBuf,
    expanded: BTreeSet<PathBuf>,
    rows: Vec<FileRow>,
}

/// A folder deeper than this is not walked, whatever is expanded: links can loop.
const MAX_DEPTH: usize = 24;

impl FileTree {
    pub fn new(root: PathBuf) -> FileTree {
        let mut tree = FileTree {
            root,
            expanded: BTreeSet::new(),
            rows: Vec::new(),
        };
        tree.refresh();
        tree
    }

    pub fn rows(&self) -> &[FileRow] {
        &self.rows
    }

    pub fn toggle(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
        self.refresh();
    }

    /// Opens every folder between the root and `path`, so its row is in the list.
    pub fn reveal(&mut self, path: &Path) {
        let mut dir = path.parent();
        while let Some(d) = dir {
            if d == self.root || !d.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(d.to_path_buf());
            dir = d.parent();
        }
        self.refresh();
    }

    /// Reads the disk again.
    pub fn refresh(&mut self) {
        let mut rows = Vec::new();
        self.walk(&self.root, 0, &mut rows);
        self.rows = rows;
    }

    fn walk(&self, dir: &Path, depth: usize, rows: &mut Vec<FileRow>) {
        for entry in read_dir(dir) {
            let expanded = entry.is_dir && self.expanded.contains(&entry.path);
            let path = entry.path.clone();
            rows.push(FileRow {
                entry,
                depth,
                expanded,
            });
            if expanded && depth < MAX_DEPTH {
                self.walk(&path, depth + 1, rows);
            }
        }
    }
}

/// The `.typ` files of the folder's `components/`, as the Components tab lists them.
pub fn components(root: &Path) -> Vec<Entry> {
    read_dir(&root.join("components"))
        .into_iter()
        .filter(|e| !e.is_dir && is_typst(&e.path))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tyde-session-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn words_are_runs_holding_a_letter_or_a_digit() {
        assert_eq!(count_words("= Method\n\nEach sample rests on 293 K.\n"), 7);
        assert_eq!(count_words("#[ ] $ = --"), 0);
        assert_eq!(count_words(""), 0);
    }

    #[test]
    fn counts_are_grouped_in_threes() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(4212), "4,212");
        assert_eq!(grouped(1234567), "1,234,567");
    }

    #[test]
    fn a_document_counts_its_lines() {
        let doc = Document::from_text(Path::new("a.typ"), "one\ntwo\n\nfour");
        assert_eq!(doc.lines.len(), 4);
        assert_eq!(doc.words, 3);
        assert_eq!(doc.file_name(), "a.typ");
    }

    #[test]
    fn a_folder_lists_folders_first_and_opens_them_on_demand() {
        let dir = scratch("tree");
        std::fs::create_dir_all(dir.join("components")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("main.typ"), "= Hi").unwrap();
        std::fs::write(dir.join("Refs.bib"), "").unwrap();
        std::fs::write(dir.join("components/callout.typ"), "").unwrap();

        let mut tree = FileTree::new(dir.clone());
        let names = |t: &FileTree| {
            t.rows()
                .iter()
                .map(|r| r.entry.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&tree), ["components", "main.typ", "Refs.bib"]);
        tree.toggle(&dir.join("components"));
        assert_eq!(
            names(&tree),
            ["components", "callout.typ", "main.typ", "Refs.bib"]
        );
        assert_eq!(tree.rows()[1].depth, 1);
        tree.toggle(&dir.join("components"));
        assert_eq!(tree.rows().len(), 3);
        tree.reveal(&dir.join("components/callout.typ"));
        assert_eq!(tree.rows().len(), 4);

        assert_eq!(components(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_opens_its_main_file_and_a_file_its_folder() {
        let dir = scratch("resolve");
        std::fs::write(dir.join("a.typ"), "").unwrap();
        let opened = resolve(Some(&dir));
        assert_eq!(
            opened.file.as_deref().map(name_of),
            Some("a.typ".to_string())
        );
        assert_eq!(opened.mode, Mode::Flow);
        std::fs::write(dir.join("main.typ"), "").unwrap();
        assert_eq!(
            resolve(Some(&dir)).file.as_deref().map(name_of),
            Some("main.typ".to_string())
        );
        let opened = resolve(Some(&dir.join("a.typ")));
        assert_eq!(name_of(&opened.root), name_of(&dir));
        assert_eq!(opened.mode, Mode::Source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
