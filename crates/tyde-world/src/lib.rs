//! TyDE's Typst core, free of gpui.
//!
//! [`ProjectWorld`] is a Typst [`World`] over a project directory on disk. It
//!
//! - serves unsaved editor buffers through in-memory *overrides* that shadow the file on disk,
//! - keeps every [`Source`](typst::syntax::Source) alive between compilations and edits it in
//!   place (typst-kit's `FileStore` does the diffing), which is what makes comemo's incremental
//!   compilation effective,
//! - loads the fonts embedded in Typst plus, optionally, the system fonts (lazily),
//! - resolves `@namespace/name:version` packages from the standard data and cache directories.
//!
//! The World is written here rather than taken from `tinymist-world`: on top of typst-kit's
//! `FileStore`/`FontStore`/`SystemPackages` it is ~300 lines with no dependency beyond the Typst
//! crates themselves, whereas tinymist-world 0.15.0 pins Typst 0.15.0 exactly, brings its own VFS,
//! snapshot and revision machinery (and reflexo), and would tie TyDE's Typst bumps to Tinymist's
//! release schedule. Its extra value (shared snapshots for an LSP) is not needed until Tinymist
//! is run alongside, and then it runs out of process.

use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use typst::diag::{FileResult, Severity, SourceDiagnostic, Warned};
use typst::foundations::{Bytes, Datetime, Dict, IntoValue, Smart, Str};
use typst::layout::PageElem;
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World, WorldExt};
use typst_kit::datetime::Time;
use typst_kit::downloader::Downloader;
use typst_kit::files::{FileLoader, FileStore, FsRoot, SystemFiles};
use typst_kit::fonts::FontStore;
use typst_kit::packages::SystemPackages;

pub use typst_layout::PagedDocument;

mod endless;

/// How the page is shaped for a compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageMode {
    /// The document as the author wrote it: real pages.
    #[default]
    Paged,
    /// `page.height` defaults to `auto`, as if `#set page(height: auto)` preceded the main file.
    /// Any `set page(height: ..)`/`set page(paper: ..)` in the document or its template still
    /// wins, as does every `pagebreak()`.
    EndlessDefault,
    /// One endless page, enforced: after evaluation, every `page.height` (and `page.paper`'s
    /// height) set by the document or its template is rewritten to `auto`, and manual page breaks
    /// are dropped. Only styles visible in the evaluated content are reached; a `set page` issued
    /// from inside a show rule's closure is applied later, during realization, and survives.
    EndlessForced,
}

/// Options for a [`ProjectWorld`].
#[derive(Debug, Clone)]
pub struct WorldOptions {
    /// Page shaping, see [`PageMode`].
    pub page_mode: PageMode,
    /// Scan and offer the system's fonts in addition to the ones embedded in Typst.
    pub system_fonts: bool,
    /// String inputs visible to the document as `sys.inputs`. In the endless modes
    /// `sys.inputs.tyde-flow` is additionally set to `"true"` so that a cooperating theme can
    /// drop its page furniture.
    pub inputs: Vec<(String, String)>,
}

impl Default for WorldOptions {
    fn default() -> Self {
        Self {
            page_mode: PageMode::Paged,
            system_fonts: true,
            inputs: Vec::new(),
        }
    }
}

/// The fonts of a session. Scanning the system takes a while, so build this once and share it
/// between worlds.
pub struct Fonts(FontStore);

impl Fonts {
    /// The fonts embedded in Typst, plus the system's if `system` is set. Font files are only
    /// read when a document first uses them.
    pub fn discover(system: bool) -> Arc<Self> {
        let mut store = FontStore::new();
        // System fonts go first so that an installed family shadows the embedded fallback,
        // matching the CLI.
        if system {
            store.extend(typst_kit::fonts::system());
        }
        store.extend(typst_kit::fonts::embedded());
        Arc::new(Self(store))
    }

    /// Number of font faces known.
    pub fn len(&self) -> usize {
        self.0
            .book()
            .families()
            .map(|(_, infos)| infos.count())
            .sum()
    }

    /// Whether no font is known.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Whether a diagnostic stops compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

/// A compiler diagnostic resolved to plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub level: Level,
    /// Path of the file relative to its root (the project, or a package), if any.
    pub file: Option<String>,
    /// Byte range in that file.
    pub range: Option<Range<usize>>,
    pub message: String,
    pub hints: Vec<String>,
}

/// The outcome of [`ProjectWorld::compile`].
pub struct Compiled {
    /// The laid-out document; `None` if there were errors.
    pub document: Option<PagedDocument>,
    /// Errors first, then warnings.
    pub diagnostics: Vec<Diagnostic>,
    /// Wall-clock time of this compilation.
    pub duration: Duration,
}

impl Compiled {
    /// Whether any diagnostic is an error.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.level == Level::Error)
    }
}

/// A Typst world over a project directory.
pub struct ProjectWorld {
    root: PathBuf,
    main: FileId,
    library: LazyHash<Library>,
    fonts: Arc<Fonts>,
    files: FileStore<Loader>,
    time: Time,
    options: WorldOptions,
}

impl ProjectWorld {
    /// A world rooted at `root` whose main file is `main` (absolute, or relative to `root`).
    pub fn new(root: &Path, main: &Path, options: WorldOptions) -> io::Result<Self> {
        let fonts = Fonts::discover(options.system_fonts);
        Self::with_fonts(root, main, options, fonts)
    }

    /// A world for a lone file: its directory is the root.
    pub fn for_file(file: &Path, options: WorldOptions) -> io::Result<Self> {
        let file = file.canonicalize()?;
        let root = file
            .parent()
            .ok_or_else(|| io::Error::other("file has no parent"))?;
        Self::new(root, &file, options)
    }

    /// Like [`new`](Self::new) with fonts discovered earlier.
    pub fn with_fonts(
        root: &Path,
        main: &Path,
        options: WorldOptions,
        fonts: Arc<Fonts>,
    ) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let main_abs = if main.is_absolute() {
            main.to_path_buf()
        } else {
            root.join(main)
        };
        let main_abs = main_abs.canonicalize()?;
        let vpath = VirtualPath::virtualize(&root, &main_abs)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        let main = RootedPath::new(VirtualRoot::Project, vpath).intern();

        // TODO(packages): downloading from Typst Universe. Packages already present in the data
        // or cache directory (e.g. fetched once by the `typst` CLI) load fine; a missing one is
        // reported as "package not found". typst-kit's `SystemDownloader` needs native-tls and
        // thus OpenSSL headers at build time, which is why it is left out for now.
        let packages = SystemPackages::new(NoDownloads);
        let loader = Loader {
            system: SystemFiles::new(FsRoot::new(root.clone()), packages),
            overrides: HashMap::new(),
        };

        Ok(Self {
            root,
            main,
            library: LazyHash::new(build_library(&options)),
            fonts,
            files: FileStore::new(loader),
            time: Time::system(),
            options,
        })
    }

    /// The project root on disk.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The options this world was built with.
    pub fn options(&self) -> &WorldOptions {
        &self.options
    }

    /// Changes the page mode. Invalidates most of the compilation cache.
    pub fn set_page_mode(&mut self, mode: PageMode) {
        if self.options.page_mode != mode {
            self.options.page_mode = mode;
            self.library = LazyHash::new(build_library(&self.options));
        }
    }

    /// The id of a project file given by its absolute path or its path relative to the root.
    /// `None` if the path lies outside the root.
    pub fn file_id(&self, path: &Path) -> Option<FileId> {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        let vpath = VirtualPath::virtualize(&self.root, &abs).ok()?;
        Some(RootedPath::new(VirtualRoot::Project, vpath).intern())
    }

    /// The path on disk of a file, if it belongs to the project or an available package.
    pub fn path_of(&self, id: FileId) -> Option<PathBuf> {
        self.files.loader().system.resolve(id).ok()
    }

    /// Shadows a file with the text of an unsaved buffer. Returns `false` if the path is outside
    /// the project.
    pub fn set_override(&mut self, path: &Path, text: impl Into<String>) -> bool {
        let Some(id) = self.file_id(path) else {
            return false;
        };
        self.files
            .loader_mut()
            .overrides
            .insert(id, Bytes::from_string(text.into()));
        true
    }

    /// Removes an override; the file is read from disk again.
    pub fn clear_override(&mut self, path: &Path) {
        if let Some(id) = self.file_id(path) {
            self.files.loader_mut().overrides.remove(&id);
        }
    }

    /// The main file as of the last compilation: the source the document was built from, and
    /// the one to hand to `tyde_flow::map_blocks` with it. An override set since is not visible
    /// here until the next `compile`.
    pub fn main_source(&self) -> FileResult<Source> {
        self.files.source(self.main)
    }

    /// The project files (not package files) the last compilation read, as absolute paths.
    /// This is the set to watch.
    pub fn dependencies(&mut self) -> Vec<PathBuf> {
        let (loader, ids) = self.files.dependencies();
        let mut paths: Vec<PathBuf> = ids
            .filter(|id| matches!(id.root(), VirtualRoot::Project))
            .filter_map(|id| loader.system.resolve(id).ok())
            .collect();
        paths.sort();
        paths
    }

    /// Compiles the project.
    ///
    /// Every file is looked at afresh (overrides, then disk), but sources that were already
    /// loaded are edited in place, so an unchanged file costs one read and a small edit costs an
    /// incremental reparse. Layout work is reused through comemo's global cache.
    pub fn compile(&mut self) -> Compiled {
        self.refresh();
        let start = Instant::now();
        let Warned { output, warnings } = match self.options.page_mode {
            PageMode::EndlessForced => endless::compile_endless(self),
            _ => typst::compile::<PagedDocument>(self),
        };
        let duration = start.elapsed();

        let mut diagnostics = Vec::new();
        let document = match output {
            Ok(doc) => Some(doc),
            Err(errors) => {
                diagnostics.extend(errors.iter().map(|d| self.diagnostic(d)));
                None
            }
        };
        diagnostics.extend(warnings.iter().map(|d| self.diagnostic(d)));
        // Bound the memoization cache: drop what the last few compilations did not touch.
        typst::comemo::evict(10);
        Compiled {
            document,
            diagnostics,
            duration,
        }
    }

    /// Marks all files stale so that the next access reloads them, keeping sources for in-place
    /// editing.
    fn refresh(&mut self) {
        self.files.reset();
        self.time.reset();
    }

    fn diagnostic(&self, diag: &SourceDiagnostic) -> Diagnostic {
        let id = diag.span.id();
        Diagnostic {
            level: match diag.severity {
                Severity::Error => Level::Error,
                Severity::Warning => Level::Warning,
            },
            file: id.map(|id| id.vpath().get_without_slash().to_string()),
            range: self.range(diag.span),
            message: diag.message.to_string(),
            hints: diag.hints.iter().map(|h| h.v.to_string()).collect(),
        }
    }
}

impl World for ProjectWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.0.book()
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        self.files.source(id)
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.0.font(index)
    }

    fn today(&self, offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        self.time.today(offset)
    }
}

fn build_library(options: &WorldOptions) -> Library {
    let endless = options.page_mode != PageMode::Paged;
    let mut inputs = Dict::new();
    for (key, value) in &options.inputs {
        inputs.insert(Str::from(key.as_str()), value.as_str().into_value());
    }
    if endless {
        inputs.insert(Str::from("tyde-flow"), "true".into_value());
    }
    let mut library = Library::builder().with_inputs(inputs).build();
    if endless {
        library.styles.set(PageElem::height, Smart::Auto);
    }
    library
}

/// Serves overrides first, then the project directory and the package directories.
struct Loader {
    system: SystemFiles,
    overrides: HashMap<FileId, Bytes>,
}

impl FileLoader for Loader {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        match self.overrides.get(&id) {
            Some(bytes) => Ok(bytes.clone()),
            None => self.system.load(id),
        }
    }
}

/// Refuses every download; see the TODO in [`ProjectWorld::with_fonts`].
struct NoDownloads;

impl Downloader for NoDownloads {
    fn stream(
        &self,
        _: &dyn std::any::Any,
        url: &str,
    ) -> io::Result<(Option<usize>, Box<dyn io::Read>)> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "TyDE does not download packages yet ({url}); fetch it once with the typst CLI"
            ),
        ))
    }
}
