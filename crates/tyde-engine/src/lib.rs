//! Background compilation, free of gpui: a worker that owns the World and hands out snapshots.
//!
//! The app's UI thread must never compile or rasterise: a compilation takes tens of milliseconds
//! warm and hundreds cold, a page at screen resolution several more. [`Engine`] is the app's
//! single handle on that work. It is cheap to clone and can be used from any thread; behind it
//!
//! - a **compile thread** owns one [`ProjectWorld`] per wanted [`View`] and compiles whenever the
//!   text changed. It drains every message waiting before it starts, so edits that arrive while
//!   it compiles are folded into one more compilation with the latest text, never a backlog;
//! - **render threads** turn pages and bands into bitmaps on request (see [`Engine::page_image`]),
//!   newest request first, into a cache bounded in bytes and keyed by content.
//!
//! Results are immutable and shared: each compilation publishes an `Arc<`[`Snapshot`]`>` for its
//! view, which [`Engine::snapshot`] returns, and then calls the wake callback given to
//! [`Engine::spawn`] (from the worker thread). A gpui app wakes its window from that callback and
//! pulls the latest snapshot when it paints. A failed compilation publishes its diagnostics but
//! keeps the last good [`Document`], so errors while typing do not blank the view.
//!
//! Page and Flow are two compilations of the same sources (real pages, and
//! [`PageMode::EndlessForced`](tyde_world::PageMode)), each in its own World so that each keeps its
//! library and its incremental state. Only the views marked wanted ([`Engine::set_views`]) are
//! compiled; a view that becomes wanted is brought up to date then.
//!
//! In a TyDE project the main file compiles while another file, maybe a chapter the main file
//! `#include`s, is being edited: that is the *focus* ([`Engine::set_focus`]), the file Flow cuts
//! into blocks. Outside a project the focus is the main file.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tyde_world::{PageMode, ProjectWorld, WorldOptions};

mod document;
mod raster;
mod render;

pub use document::{Caret, Document, PageInfo, SourcePosition};
pub use raster::Bitmap;
pub use render::Raster;
pub use tyde_flow::{FlowMap, PagePoint};
pub use tyde_world::{Diagnostic, Fonts, Level, WorldSnapshot};

/// The two renderings of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum View {
    /// The true paged output.
    Page,
    /// One endless page (see [`PageMode::EndlessForced`](tyde_world::PageMode)) with the focus
    /// file's blocks mapped onto it.
    Flow,
}

/// Which views are on screen and so worth compiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Views {
    pub page: bool,
    pub flow: bool,
}

impl Views {
    pub const PAGE: Self = Self {
        page: true,
        flow: false,
    };
    pub const FLOW: Self = Self {
        page: false,
        flow: true,
    };
    pub const BOTH: Self = Self {
        page: true,
        flow: true,
    };
    pub const NONE: Self = Self {
        page: false,
        flow: false,
    };

    fn wants(self, view: View) -> bool {
        match view {
            View::Page => self.page,
            View::Flow => self.flow,
        }
    }
}

/// How to start an [`Engine`].
#[derive(Clone)]
pub struct Config {
    /// The project root. Files outside it cannot be read by the document.
    pub root: PathBuf,
    /// The file that compiles, absolute or relative to `root`.
    pub main: PathBuf,
    /// The file Flow cuts into blocks; the main file if `None`.
    pub focus: Option<PathBuf>,
    /// Views compiled from the start.
    pub views: Views,
    /// Fonts shared with other engines. `None` discovers them on the compile thread, with the
    /// system's fonts if `system_fonts` is set.
    pub fonts: Option<Arc<Fonts>>,
    pub system_fonts: bool,
    /// `sys.inputs` for the document.
    pub inputs: Vec<(String, String)>,
    /// Memory for cached bitmaps, in bytes. A page at scale 2 (A4) is about 8 MB.
    pub cache_bytes: usize,
}

impl Config {
    /// A project at `root` whose `main` file compiles, showing the Page view, system fonts on.
    pub fn new(root: impl Into<PathBuf>, main: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            main: main.into(),
            focus: None,
            views: Views::PAGE,
            fonts: None,
            system_fonts: true,
            inputs: Vec::new(),
            cache_bytes: 256 << 20,
        }
    }

    /// A lone file: its directory is the root and it is its own main file.
    pub fn for_file(file: impl AsRef<Path>) -> io::Result<Self> {
        let file = file.as_ref().canonicalize()?;
        let root = file
            .parent()
            .ok_or_else(|| io::Error::other("file has no parent"))?
            .to_path_buf();
        Ok(Self::new(root, file))
    }
}

/// The outcome of the latest compilation for one view.
#[derive(Debug)]
pub struct Snapshot {
    pub view: View,
    /// The revision of the sources compiled: the one given with the last
    /// [`set_text`](Engine::set_text)/[`clear_text`](Engine::clear_text) before the compilation
    /// started (0 before any).
    pub revision: u64,
    /// Of this compilation: errors first, then warnings. Paths are relative to their root.
    pub diagnostics: Vec<Diagnostic>,
    /// Wall-clock time of this compilation (Flow: including the block mapping).
    pub duration: Duration,
    /// The document of this compilation or, if it failed, of the last one that succeeded.
    /// `None` until one has.
    pub document: Option<Arc<Document>>,
}

impl Snapshot {
    /// Whether this compilation failed.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.level == Level::Error)
    }

    /// Whether the document is the one compiled from [`revision`](Self::revision), rather than an
    /// older one kept because this compilation failed.
    pub fn is_current(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|d| d.revision() == self.revision)
    }
}

/// What a successful [`export_pdf`](Engine::export_pdf) wrote.
#[derive(Debug, Clone)]
pub struct Exported {
    pub path: PathBuf,
    pub revision: u64,
    pub bytes: usize,
}

/// Why an export failed.
#[derive(Debug)]
pub enum ExportError {
    /// The current text does not compile; nothing was written.
    Compile(Vec<Diagnostic>),
    /// The PDF exporter refused the document.
    Pdf(Vec<Diagnostic>),
    Io(io::Error),
    /// The engine shut down first.
    Stopped,
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let first = |d: &[Diagnostic]| d.first().map(|d| d.message.clone()).unwrap_or_default();
        match self {
            Self::Compile(d) => write!(f, "the document does not compile: {}", first(d)),
            Self::Pdf(d) => write!(f, "PDF export failed: {}", first(d)),
            Self::Io(e) => write!(f, "{e}"),
            Self::Stopped => write!(f, "the engine stopped"),
        }
    }
}

impl std::error::Error for ExportError {}

type Wake = Arc<dyn Fn() + Send + Sync>;
type ExportDone = Box<dyn FnOnce(Result<Exported, ExportError>) + Send>;

/// The handle on the engine. See the crate documentation. Every method returns at once; none
/// compiles or renders on the calling thread. Dropping the last clone stops the threads (a
/// compilation under way finishes first).
#[derive(Clone)]
pub struct Engine(Arc<Handle>);

struct Handle {
    tx: Sender<Msg>,
    shared: Arc<Shared>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shared.renderer.shutdown();
    }
}

struct Shared {
    snapshots: Mutex<[Option<Arc<Snapshot>>; 2]>,
    /// Messages sent, and the number the worker had applied when it last ran out of work
    /// (`u64::MAX` until it first did): busy while they differ.
    sent: AtomicU64,
    idle_at: AtomicU64,
    renderer: Arc<render::Renderer>,
    wake: Wake,
}

enum Msg {
    Text {
        path: PathBuf,
        text: Option<String>,
        revision: u64,
    },
    Focus(PathBuf),
    Views(Views),
    Disk,
    Export(PathBuf, ExportDone),
}

impl Engine {
    /// Starts the threads and the first compilation of the wanted views. `wake` is called from
    /// the engine's threads whenever a new snapshot is published or a requested bitmap is ready;
    /// it should only schedule work on the UI side (and must not call back into the engine while
    /// holding a lock the engine's caller holds). Fails if the root or main file does not exist
    /// or the main file lies outside the root.
    pub fn spawn(config: Config, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Engine> {
        let root = config.root.canonicalize()?;
        let main = resolve(&root, &config.main).canonicalize()?;
        if !main.starts_with(&root) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is outside {}", main.display(), root.display()),
            ));
        }
        let focus = match &config.focus {
            Some(focus) => normalize(&root, focus),
            None => main.clone(),
        };
        let wake: Wake = Arc::new(wake);
        let threads = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(1, 4))
            .unwrap_or(2);
        let shared = Arc::new(Shared {
            snapshots: Mutex::new([None, None]),
            sent: AtomicU64::new(0),
            idle_at: AtomicU64::new(u64::MAX),
            renderer: render::Renderer::start(config.cache_bytes, threads, wake.clone()),
            wake,
        });
        let (tx, rx) = mpsc::channel();
        let worker = Worker {
            root,
            main,
            focus,
            views: config.views,
            fonts: config.fonts,
            system_fonts: config.system_fonts,
            inputs: config.inputs,
            overrides: HashMap::new(),
            revision: 0,
            page: Slot::default(),
            flow: Slot::default(),
            exports: Vec::new(),
            shared: shared.clone(),
            passes: 0,
            applied: 0,
        };
        std::thread::Builder::new()
            .name("tyde-compile".into())
            .spawn(move || worker.run(rx))?;
        Ok(Engine(Arc::new(Handle { tx, shared })))
    }

    /// Replaces the text of a file with an unsaved buffer's (absolute path, or relative to the
    /// root). `revision` is the buffer's revision; snapshots compiled from this text carry it.
    /// Send the whole text: the World diffs it against the previous one and reparses only what
    /// changed. A path outside the root is ignored.
    pub fn set_text(&self, path: impl AsRef<Path>, text: impl Into<String>, revision: u64) {
        self.send(Msg::Text {
            path: path.as_ref().to_path_buf(),
            text: Some(text.into()),
            revision,
        });
    }

    /// Drops the buffer of a file (closed, or saved and identical to the disk); the file is
    /// read from disk again.
    pub fn clear_text(&self, path: impl AsRef<Path>, revision: u64) {
        self.send(Msg::Text {
            path: path.as_ref().to_path_buf(),
            text: None,
            revision,
        });
    }

    /// Files changed on disk (a watcher fired): compile again.
    pub fn files_changed(&self) {
        self.send(Msg::Disk);
    }

    /// The file Flow cuts into blocks: the one open in the editor.
    pub fn set_focus(&self, path: impl AsRef<Path>) {
        self.send(Msg::Focus(path.as_ref().to_path_buf()));
    }

    /// Which views are visible. A view that is not wanted is not compiled; its last snapshot
    /// stays available.
    pub fn set_views(&self, views: Views) {
        self.send(Msg::Views(views));
    }

    /// The latest snapshot of a view; `None` before its first compilation finished.
    pub fn snapshot(&self, view: View) -> Option<Arc<Snapshot>> {
        let snapshots = self
            .0
            .shared
            .snapshots
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        snapshots[view as usize].clone()
    }

    /// Whether a compilation is under way or a change is waiting for one.
    pub fn is_busy(&self) -> bool {
        let shared = &self.0.shared;
        shared.idle_at.load(Ordering::Acquire) != shared.sent.load(Ordering::Acquire)
    }

    /// The bitmap of a page at `scale` pixels per point (device scale × zoom), for painting.
    /// Returns the cached bitmap if there is one. Otherwise queues a render, calls the wake
    /// callback when it is done, and meanwhile returns a stand-in (the bitmap last shown for this
    /// page index, `exact: false`) or `None`. Call it for the visible pages every time the view
    /// paints; pages not asked for are never rendered.
    pub fn page_image(&self, document: &Arc<Document>, page: usize, scale: f32) -> Option<Raster> {
        self.0.shared.renderer.page(document, page, scale)
    }

    /// The bitmap of the band `y0..y1` (points from the top of the page) of a page, for Flow,
    /// which paints the endless page band by band. The band is clamped to the page. Cached and
    /// queued like [`page_image`](Self::page_image), without a stand-in: keep showing the
    /// previous image of the band until this returns one. A band whose content did not change
    /// across an edit, even if it moved down the page, is found in the cache, though only after
    /// a render thread has cut it out and hashed it: the first request for a band of a new
    /// document returns `None` and wakes the view when the answer is in. The calling thread only
    /// ever does a lookup.
    pub fn band_image(
        &self,
        document: &Arc<Document>,
        page: usize,
        y0: f64,
        y1: f64,
        scale: f32,
    ) -> Option<Arc<Bitmap>> {
        self.0.shared.renderer.band(document, page, y0, y1, scale)
    }

    /// Writes the current text as a PDF file to `out`, on the compile thread: compiles the Page
    /// view first if it is not up to date (whether or not it is wanted), then exports. `done` is
    /// called on the compile thread with the outcome.
    pub fn export_pdf(
        &self,
        out: impl Into<PathBuf>,
        done: impl FnOnce(Result<Exported, ExportError>) + Send + 'static,
    ) {
        let done: ExportDone = Box::new(done);
        self.0.shared.sent.fetch_add(1, Ordering::AcqRel);
        if let Err(mpsc::SendError(Msg::Export(_, done))) =
            self.0.tx.send(Msg::Export(out.into(), done))
        {
            done(Err(ExportError::Stopped));
        }
    }

    fn send(&self, msg: Msg) {
        // Counted before the worker can see it, so that `is_busy` never reports a false idle.
        self.0.shared.sent.fetch_add(1, Ordering::AcqRel);
        let _ = self.0.tx.send(msg);
    }
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

fn resolve(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

/// An absolute path with symlinks resolved, also for a file that does not exist yet.
fn normalize(root: &Path, path: &Path) -> PathBuf {
    let abs = resolve(root, path);
    if let Ok(path) = abs.canonicalize() {
        return path;
    }
    match (abs.parent(), abs.file_name()) {
        (Some(parent), Some(name)) => parent.canonicalize().map(|p| p.join(name)).unwrap_or(abs),
        _ => abs,
    }
}

#[derive(Default)]
struct Slot {
    world: Option<ProjectWorld>,
    /// Compiled since the last change.
    clean: bool,
    /// Last successful document.
    good: Option<Arc<Document>>,
    /// Pass of the last compilation, for taking turns.
    pass: u64,
}

struct Worker {
    root: PathBuf,
    main: PathBuf,
    focus: PathBuf,
    views: Views,
    fonts: Option<Arc<Fonts>>,
    system_fonts: bool,
    inputs: Vec<(String, String)>,
    /// Every unsaved buffer, to seed a World made later.
    overrides: HashMap<PathBuf, String>,
    revision: u64,
    page: Slot,
    flow: Slot,
    exports: Vec<(PathBuf, ExportDone)>,
    shared: Arc<Shared>,
    passes: u64,
    /// Messages applied.
    applied: u64,
}

impl Worker {
    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            if !self.has_work() {
                self.shared.idle_at.store(self.applied, Ordering::Release);
                match rx.recv() {
                    Ok(msg) => self.apply(msg),
                    Err(_) => break,
                }
            }
            loop {
                match rx.try_recv() {
                    Ok(msg) => self.apply(msg),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return self.stop(),
                }
            }
            if let Some(view) = self.next() {
                self.compile(view);
            } else if !self.exports.is_empty() {
                self.export();
            }
        }
        self.stop();
    }

    fn stop(self) {
        for (_, done) in self.exports {
            done(Err(ExportError::Stopped));
        }
    }

    fn slot(&mut self, view: View) -> &mut Slot {
        match view {
            View::Page => &mut self.page,
            View::Flow => &mut self.flow,
        }
    }

    fn has_work(&self) -> bool {
        self.next().is_some() || !self.exports.is_empty()
    }

    /// The wanted view to compile next: of the stale ones, the one compiled longest ago.
    fn next(&self) -> Option<View> {
        [(View::Page, &self.page), (View::Flow, &self.flow)]
            .into_iter()
            .filter(|(view, slot)| self.views.wants(*view) && !slot.clean)
            .min_by_key(|(_, slot)| slot.pass)
            .map(|(view, _)| view)
    }

    fn apply(&mut self, msg: Msg) {
        self.applied += 1;
        match msg {
            Msg::Text {
                path,
                text,
                revision,
            } => {
                let path = normalize(&self.root, &path);
                if !path.starts_with(&self.root) {
                    return;
                }
                self.revision = revision;
                for slot in [&mut self.page, &mut self.flow] {
                    if let Some(world) = &mut slot.world {
                        match &text {
                            Some(text) => world.set_override(&path, text.clone()),
                            None => {
                                world.clear_override(&path);
                                true
                            }
                        };
                    }
                    slot.clean = false;
                }
                match text {
                    Some(text) => self.overrides.insert(path, text),
                    None => self.overrides.remove(&path),
                };
            }
            Msg::Focus(path) => {
                let path = normalize(&self.root, &path);
                if path != self.focus {
                    self.focus = path;
                    self.flow.clean = false;
                }
            }
            Msg::Views(views) => self.views = views,
            Msg::Disk => {
                self.page.clean = false;
                self.flow.clean = false;
            }
            Msg::Export(path, done) => self.exports.push((path, done)),
        }
    }

    fn world(&mut self, view: View) -> io::Result<&mut ProjectWorld> {
        if self.slot(view).world.is_none() {
            let fonts = self
                .fonts
                .get_or_insert_with(|| Fonts::discover(self.system_fonts))
                .clone();
            let options = WorldOptions {
                page_mode: match view {
                    View::Page => PageMode::Paged,
                    View::Flow => PageMode::EndlessForced,
                },
                system_fonts: self.system_fonts,
                inputs: self.inputs.clone(),
            };
            // The paths were checked in `spawn`; this fails only if the disk changed since.
            let mut world = ProjectWorld::with_fonts(&self.root, &self.main, options, fonts)?;
            for (path, text) in &self.overrides {
                world.set_override(path, text.clone());
            }
            self.slot(view).world = Some(world);
        }
        Ok(self.slot(view).world.as_mut().expect("made above"))
    }

    fn compile(&mut self, view: View) {
        let revision = self.revision;
        let focus = self.focus.clone();
        self.passes += 1;
        let pass = self.passes;
        let world = match self.world(view) {
            Ok(world) => world,
            Err(e) => {
                let message = format!("cannot open {}: {e}", self.main.display());
                let slot = self.slot(view);
                slot.clean = true;
                slot.pass = pass;
                let snapshot = Arc::new(Snapshot {
                    view,
                    revision,
                    diagnostics: vec![Diagnostic {
                        level: Level::Error,
                        file: None,
                        range: None,
                        message,
                        hints: Vec::new(),
                    }],
                    duration: Duration::ZERO,
                    document: slot.good.clone(),
                });
                return self.publish(snapshot);
            }
        };
        let compiled = world.compile();
        let start = std::time::Instant::now();
        let document = compiled.document.map(|document| {
            let snapshot = world.snapshot();
            let focus = (view == View::Flow).then_some(focus.as_path());
            Arc::new(Document::new(view, revision, document, snapshot, focus))
        });
        let duration = compiled.duration + start.elapsed();
        let slot = self.slot(view);
        slot.clean = true;
        slot.pass = pass;
        if document.is_some() {
            slot.good = document;
        }
        let snapshot = Arc::new(Snapshot {
            view,
            revision,
            diagnostics: compiled.diagnostics,
            duration,
            document: slot.good.clone(),
        });
        self.publish(snapshot);
    }

    fn publish(&self, snapshot: Arc<Snapshot>) {
        {
            let mut snapshots = self
                .shared
                .snapshots
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let view = snapshot.view as usize;
            snapshots[view] = Some(snapshot);
        }
        (self.shared.wake)();
    }

    fn export(&mut self) {
        if !self.page.clean {
            self.compile(View::Page);
        }
        let snapshot = self
            .shared
            .snapshots
            .lock()
            .unwrap_or_else(|e| e.into_inner())[View::Page as usize]
            .clone();
        for (path, done) in std::mem::take(&mut self.exports) {
            let result = match &snapshot {
                Some(s) if !s.is_current() || s.has_errors() => {
                    Err(ExportError::Compile(s.diagnostics.clone()))
                }
                Some(s) => {
                    let document = s.document.as_ref().expect("current");
                    match document.pdf() {
                        Ok(bytes) => match std::fs::write(&path, &bytes) {
                            Ok(()) => Ok(Exported {
                                path,
                                revision: s.revision,
                                bytes: bytes.len(),
                            }),
                            Err(e) => Err(ExportError::Io(e)),
                        },
                        Err(diagnostics) => Err(ExportError::Pdf(diagnostics)),
                    }
                }
                None => Err(ExportError::Compile(Vec::new())),
            };
            done(result);
        }
    }
}
