//! The app's gpui-free corner: what the command line names, the folder's listing, and the
//! small decisions the model in `crate::model` makes that are worth a test of their own
//! (which file compiles, how a compile result reads in the status bar, which buffer
//! revision a compiled document saw). No gpui here.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tyde_engine::{Level, Snapshot, View, Views};
use tyde_project::Project;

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

    /// The compilation this mode shows, and whose result the status bar reports. Source
    /// shows none of its own but reports the real pages, so its diagnostics stay live.
    pub fn view(self) -> View {
        match self {
            Mode::Source | Mode::Page => View::Page,
            Mode::Flow => View::Flow,
        }
    }

    /// What the engine should compile while this mode is on screen.
    pub fn views(self) -> Views {
        match self.view() {
            View::Page => Views::PAGE,
            View::Flow => Views::FLOW,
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
/// in its TyDE project's folder when it is in one (a chapter opened by name shows the whole
/// project around it), else in its own folder. A path that does not exist is taken as a
/// folder and shows empty.
pub fn resolve(arg: Option<&Path>) -> Opened {
    let path = arg
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    if path.is_file() {
        // The project's folder, or (no manifest above) the file's own.
        let root = match Project::discover(&path) {
            tyde_project::Discovery::Project(project) => project.root,
            tyde_project::Discovery::Plain { folder, .. } => folder,
        };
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

/// What the engine compiles: inside a TyDE project the project's main file, with the file
/// being edited as the focus (the file Flow cuts into blocks); outside one the open file
/// itself, within the folder that was opened so it can reach its neighbours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileTarget {
    pub root: PathBuf,
    pub main: PathBuf,
    pub focus: PathBuf,
}

impl CompileTarget {
    pub fn new(project: Option<&Project>, folder: &Path, file: &Path) -> CompileTarget {
        if let Some(project) = project {
            if file.starts_with(&project.root) {
                return CompileTarget {
                    root: project.root.clone(),
                    main: project.main_path(),
                    focus: file.to_path_buf(),
                };
            }
        }
        let root = if file.starts_with(folder) {
            folder.to_path_buf()
        } else {
            file.parent().unwrap_or(folder).to_path_buf()
        };
        CompileTarget {
            root,
            main: file.to_path_buf(),
            focus: file.to_path_buf(),
        }
    }

    /// Whether an engine compiling `self` can take `other` by changing its focus alone.
    pub fn same_compilation(&self, other: &CompileTarget) -> bool {
        self.root == other.root && self.main == other.main
    }

    /// Where Export PDF writes: beside the main file, under its name.
    pub fn pdf_path(&self) -> PathBuf {
        self.main.with_extension("pdf")
    }
}

/// Whether saving `path` changes what the project index reads: the theme or a component.
pub fn is_index_file(project: &Project, path: &Path) -> bool {
    path == project.theme_path()
        || (path.starts_with(project.components_dir()) && is_typst(path))
        || path == project.manifest_path()
}

/// The compile state as the status bar words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileStatus {
    /// No engine (nothing open, or it could not start).
    Idle,
    /// A compilation is under way or waiting.
    Compiling,
    Compiled {
        millis: u64,
    },
    Problems {
        errors: usize,
        warnings: usize,
    },
}

impl CompileStatus {
    /// From the view's latest snapshot and whether the engine has work in hand.
    pub fn of(snapshot: Option<&Snapshot>, busy: bool) -> CompileStatus {
        if busy {
            return CompileStatus::Compiling;
        }
        let Some(snapshot) = snapshot else {
            return CompileStatus::Idle;
        };
        let count = |level| {
            snapshot
                .diagnostics
                .iter()
                .filter(|d| d.level == level)
                .count()
        };
        let (errors, warnings) = (count(Level::Error), count(Level::Warning));
        if errors + warnings > 0 {
            CompileStatus::Problems { errors, warnings }
        } else {
            CompileStatus::Compiled {
                millis: duration_millis(snapshot.duration),
            }
        }
    }

    pub fn label(&self) -> String {
        match self {
            CompileStatus::Idle => "Not compiled".into(),
            CompileStatus::Compiling => "Compiling…".into(),
            CompileStatus::Compiled { millis } => format!("Compiled in {millis} ms"),
            CompileStatus::Problems { errors, warnings } => match (errors, warnings) {
                (0, w) => plural(*w, "warning"),
                (e, 0) => plural(*e, "error"),
                (e, w) => format!("{}, {}", plural(*e, "error"), plural(*w, "warning")),
            },
        }
    }
}

fn duration_millis(d: Duration) -> u64 {
    // Rounded up, so a fast compilation reads 1 ms rather than 0.
    d.as_micros().div_ceil(1000) as u64
}

/// `1 error`, `3 warnings`, `4,212 words`.
pub fn plural(n: usize, what: &str) -> String {
    format!("{} {what}{}", grouped(n), if n == 1 { "" } else { "s" })
}

/// Which text of each file the engine was sent, by engine revision.
///
/// The engine numbers its inputs with one counter for the whole compilation, while every
/// buffer counts its own edits. A compiled document carries the engine's number; a view
/// that wants to move the document's source ranges onto the live text needs the buffer
/// revision of its file at that number, to replay `Buffer::edits_since` from there. This
/// log answers that.
#[derive(Debug, Default)]
pub struct RevisionLog {
    /// The engine revision handed out last.
    current: u64,
    /// Per file, oldest first: (engine revision, buffer revision sent with it).
    sent: HashMap<PathBuf, VecDeque<(u64, u64)>>,
}

/// Entries kept per file: enough for any document still on screen.
const REVISION_LOG_DEPTH: usize = 256;

impl RevisionLog {
    /// The number to send with the next text of `path` at buffer revision `buffer`.
    pub fn record(&mut self, path: &Path, buffer: u64) -> u64 {
        self.current += 1;
        let entries = self.sent.entry(path.to_path_buf()).or_default();
        if entries.len() == REVISION_LOG_DEPTH {
            entries.pop_front();
        }
        entries.push_back((self.current, buffer));
        self.current
    }

    /// The buffer revision of `path` that a document compiled at engine revision `engine`
    /// saw. A file never sent was read from disk, which is its buffer at revision 0. `None`
    /// when the log no longer reaches back that far.
    pub fn buffer_revision(&self, path: &Path, engine: u64) -> Option<u64> {
        let Some(entries) = self.sent.get(path) else {
            return Some(0);
        };
        match entries.iter().rev().find(|(e, _)| *e <= engine) {
            Some((_, buffer)) => Some(*buffer),
            None if entries.len() < REVISION_LOG_DEPTH => Some(0),
            None => None,
        }
    }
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

    fn snapshot(levels: &[Level], millis: u64) -> Snapshot {
        Snapshot {
            view: View::Page,
            revision: 0,
            diagnostics: levels
                .iter()
                .map(|level| tyde_engine::Diagnostic {
                    level: *level,
                    file: None,
                    range: None,
                    message: String::new(),
                    hints: Vec::new(),
                })
                .collect(),
            duration: Duration::from_millis(millis),
            document: None,
        }
    }

    #[test]
    fn the_compile_status_reads_the_snapshot() {
        assert_eq!(CompileStatus::of(None, false).label(), "Not compiled");
        assert_eq!(CompileStatus::of(None, true), CompileStatus::Compiling);
        let clean = snapshot(&[], 42);
        assert_eq!(
            CompileStatus::of(Some(&clean), false).label(),
            "Compiled in 42 ms"
        );
        assert_eq!(CompileStatus::of(Some(&clean), true).label(), "Compiling…");
        let bad = snapshot(&[Level::Error, Level::Error, Level::Warning], 5);
        let status = CompileStatus::of(Some(&bad), false);
        assert_eq!(status.label(), "2 errors, 1 warning");
        let warned = snapshot(&[Level::Warning], 5);
        assert_eq!(CompileStatus::of(Some(&warned), false).label(), "1 warning");
    }

    #[test]
    fn a_project_compiles_its_main_file_and_a_lone_file_itself() {
        let dir = scratch("target");
        std::fs::create_dir_all(dir.join("chapters")).unwrap();
        std::fs::write(dir.join("main.typ"), "").unwrap();
        std::fs::write(dir.join("chapters/one.typ"), "").unwrap();
        std::fs::write(
            dir.join("tyde.toml"),
            "tyde = 1\n[project]\nname = \"T\"\nmain = \"main.typ\"\n",
        )
        .unwrap();
        let chapter = dir.join("chapters/one.typ");

        let tyde_project::Discovery::Project(project) = Project::discover(&dir) else {
            panic!("the folder is a project");
        };
        let target = CompileTarget::new(Some(&project), &dir, &chapter);
        assert_eq!(target.main, dir.join("main.typ"));
        assert_eq!(target.focus, chapter);
        assert_eq!(target.pdf_path(), dir.join("main.pdf"));
        let other = CompileTarget::new(Some(&project), &dir, &dir.join("main.typ"));
        assert!(target.same_compilation(&other));

        let lone = CompileTarget::new(None, &dir, &chapter);
        assert_eq!(
            (lone.root.as_path(), lone.main.as_path()),
            (dir.as_path(), chapter.as_path())
        );
        let lone_main = CompileTarget::new(None, &dir, &dir.join("main.typ"));
        assert!(!lone.same_compilation(&lone_main));
        let outside = CompileTarget::new(None, &dir.join("chapters"), &dir.join("main.typ"));
        assert_eq!(outside.root, dir);

        assert!(is_index_file(&project, &dir.join("theme.typ")));
        assert!(is_index_file(&project, &dir.join("components/callout.typ")));
        assert!(!is_index_file(&project, &chapter));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_revision_log_finds_the_text_a_document_saw() {
        let mut log = RevisionLog::default();
        let (a, b) = (Path::new("/p/a.typ"), Path::new("/p/b.typ"));
        assert_eq!(log.buffer_revision(a, 0), Some(0));
        let e1 = log.record(a, 3);
        let e2 = log.record(b, 1);
        let e3 = log.record(a, 7);
        assert_eq!((e1, e2, e3), (1, 2, 3));
        // Before the first send, a was the disk's text.
        assert_eq!(log.buffer_revision(a, 0), Some(0));
        assert_eq!(log.buffer_revision(a, 1), Some(3));
        assert_eq!(log.buffer_revision(a, 2), Some(3));
        assert_eq!(log.buffer_revision(a, 3), Some(7));
        assert_eq!(log.buffer_revision(b, 1), Some(0));
        assert_eq!(log.buffer_revision(b, 9), Some(1));
        for i in 0..REVISION_LOG_DEPTH as u64 {
            log.record(a, 10 + i);
        }
        assert_eq!(log.buffer_revision(a, 3), None);
        assert_eq!(
            log.buffer_revision(a, u64::MAX),
            Some(9 + REVISION_LOG_DEPTH as u64)
        );
    }

    #[test]
    fn modes_ask_for_their_compilation() {
        assert_eq!(Mode::Source.views(), Views::PAGE);
        assert_eq!(Mode::Flow.views(), Views::FLOW);
        assert_eq!(Mode::Page.view(), View::Page);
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
        // A file in a project's subfolder opens in the project's folder.
        std::fs::create_dir_all(dir.join("chapters")).unwrap();
        std::fs::write(dir.join("chapters/one.typ"), "").unwrap();
        std::fs::write(
            dir.join("tyde.toml"),
            "tyde = 1\n\n[project]\nname = \"R\"\nmain = \"main.typ\"\n",
        )
        .unwrap();
        let opened = resolve(Some(&dir.join("chapters/one.typ")));
        assert_eq!(opened.root, std::fs::canonicalize(&dir).unwrap());
        assert_eq!(
            opened.file.as_deref().map(name_of),
            Some("one.typ".to_string())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
