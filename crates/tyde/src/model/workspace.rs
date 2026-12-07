//! [`Workspace`]: what one window works on. The folder and, when it is one, its TyDE
//! project and the project's index; every file opened in this window, each an
//! [`OpenFile`] kept alive with its unsaved edits; the file shown in the centre; the
//! mode; and the [`Engine`] compiling it all, with the latest snapshot of each view.
//!
//! **Which file compiles** (`crate::session::CompileTarget`): inside a TyDE project the
//! project's main file compiles and the open file is the engine's focus, so opening
//! another file only moves the focus. Outside a project the open file is its own main
//! file, so opening another one starts a new engine. The fonts are discovered once, off
//! the UI thread, and every engine shares them, which makes that cheap.
//!
//! **Text to the engine**: the workspace listens to every open file and sends the whole
//! text on each [`FileEvent::Edited`], numbered by a counter of its own (one per window,
//! since the engine has one counter and each buffer another; `RevisionLog` maps between
//! them, see [`Workspace::buffer_revision`]).
//!
//! **Engine to the UI**: the engine's wake callback runs on its threads, once per
//! published snapshot and once per finished bitmap. It only pushes onto a channel; a
//! foreground task drains the channel (so a burst of wakes is one update), pulls the
//! snapshots and emits [`WorkspaceEvent::Compiled`] for each view that has a new one, and
//! [`WorkspaceEvent::Woke`] every time, which is what a view drawing bitmaps listens to.

use super::file::{FileEvent, OpenFile};
use super::text::FileText;
use crate::session::{self, CompileStatus, CompileTarget, Mode, RevisionLog};
use futures::channel::{mpsc, oneshot};
use futures::StreamExt as _;
use gpui::{AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Task};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use tyde_engine::{Config, Engine, ExportError, Exported, Fonts, Snapshot, View};
use tyde_project::{Discovery, PlainReason, Project, ProjectIndex};

/// What happened to the [`Workspace`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceEvent {
    /// Another file is open in the centre (or none): read [`Workspace::open_file`].
    Opened,
    /// The mode changed: read [`Workspace::mode`].
    ModeChanged,
    /// A new snapshot of this view is in [`Workspace::snapshot`]. Also sent with an empty
    /// snapshot when a new engine replaced the old one.
    Compiled(View),
    /// The engine woke: a snapshot or a bitmap asked for is ready. Views that draw bitmaps
    /// repaint on it and ask again.
    Woke,
    /// The project index was rebuilt (a component, the theme or the manifest was saved).
    IndexChanged,
    /// Something to tell the user in the status bar.
    Notice(SharedString),
}

pub struct Workspace {
    /// The folder the window shows. Absolute, symlinks resolved.
    folder: PathBuf,
    project: Option<Project>,
    /// Why the folder is not a project, when it is not.
    plain: Option<PlainReason>,
    index: Option<Arc<ProjectIndex>>,
    mode: Mode,
    /// `None` until discovered; no engine starts before.
    fonts: Option<Arc<Fonts>>,
    engine: Option<Engine>,
    /// What `engine` compiles, or what the next engine will once the fonts are in.
    target: Option<CompileTarget>,
    revisions: RevisionLog,
    snapshots: [Option<Arc<Snapshot>>; 2],
    files: HashMap<PathBuf, (Entity<OpenFile>, Subscription)>,
    /// Files opened only in the background (the theme an Inspector token edits) and not
    /// shown in the centre since: Ctrl+S saves them with the open file, as nothing else
    /// would show that they are unsaved.
    background: HashSet<PathBuf>,
    open: Option<Entity<OpenFile>>,
    /// Every file a compilation read, with its modification time when first seen or last
    /// checked: what [`Workspace::check_disk`] compares against.
    disk: HashMap<PathBuf, Option<SystemTime>>,
    wake: mpsc::UnboundedSender<()>,
    _pump: Task<()>,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

impl Workspace {
    /// A workspace on `folder` in `mode`, with nothing open yet. Starts discovering the
    /// fonts in the background.
    pub fn new(folder: PathBuf, mode: Mode, cx: &mut Context<Self>) -> Workspace {
        let (project, plain) = match Project::discover(&folder) {
            Discovery::Project(project) => (Some(project), None),
            Discovery::Plain { reason, .. } => (None, Some(reason)),
        };
        let index = project.as_ref().map(|p| Arc::new(p.index()));

        let (wake, mut woken) = mpsc::unbounded::<()>();
        let pump = cx.spawn(async move |this, cx| {
            while woken.next().await.is_some() {
                // Everything that arrived meanwhile is the same news.
                while woken.try_recv().is_ok() {}
                if this.update(cx, |ws, cx| ws.pump(cx)).is_err() {
                    break;
                }
            }
        });

        let fonts = cx.background_spawn(async { Fonts::discover(true) });
        cx.spawn(async move |this, cx| {
            let fonts = fonts.await;
            let _ = this.update(cx, |ws, cx| {
                ws.fonts = Some(fonts);
                ws.start_engine(cx);
            });
        })
        .detach();

        Workspace {
            folder,
            project,
            plain,
            index,
            mode,
            fonts: None,
            engine: None,
            target: None,
            revisions: RevisionLog::default(),
            snapshots: [None, None],
            files: HashMap::new(),
            background: HashSet::new(),
            open: None,
            disk: HashMap::new(),
            wake,
            _pump: pump,
        }
    }

    // ---- reading ---------------------------------------------------------------

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The TyDE project around the folder, if there is one. Flow and the Inspector are
    /// meant for files inside one.
    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    /// Why the folder is not a project (for the "Set up as project" offer).
    pub fn plain_reason(&self) -> Option<&PlainReason> {
        self.plain.as_ref()
    }

    /// The project's components and theme tokens, as of the last save of one of them.
    pub fn index(&self) -> Option<&Arc<ProjectIndex>> {
        self.index.as_ref()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The file in the centre.
    pub fn open_file(&self) -> Option<&Entity<OpenFile>> {
        self.open.as_ref()
    }

    /// Every file opened in this window, the open one included.
    pub fn files(&self) -> impl Iterator<Item = &Entity<OpenFile>> {
        self.files.values().map(|(file, _)| file)
    }

    /// The buffer of `path` if it was opened in this window (`path` absolute, symlinks
    /// resolved, as [`FileText::path`] has it).
    pub fn file(&self, path: &Path) -> Option<&Entity<OpenFile>> {
        self.files.get(path).map(|(file, _)| file)
    }

    /// The opened files with unsaved edits, the open one first.
    pub fn dirty_files(&self, cx: &gpui::App) -> Vec<Entity<OpenFile>> {
        let mut dirty: Vec<Entity<OpenFile>> = self
            .files()
            .filter(|f| f.read(cx).is_dirty())
            .cloned()
            .collect();
        dirty.sort_by_key(|f| {
            (
                self.open.as_ref() != Some(f),
                f.read(cx).path().to_path_buf(),
            )
        });
        dirty
    }

    /// The engine, for bitmaps (`page_image`, `band_image`). `None` before the fonts are
    /// discovered and when it could not start.
    pub fn engine(&self) -> Option<&Engine> {
        self.engine.as_ref()
    }

    /// What the engine compiles.
    pub fn target(&self) -> Option<&CompileTarget> {
        self.target.as_ref()
    }

    /// The latest snapshot of `view` this workspace has taken in (the one its last
    /// [`WorkspaceEvent::Compiled`] announced).
    pub fn snapshot(&self, view: View) -> Option<&Arc<Snapshot>> {
        self.snapshots[view as usize].as_ref()
    }

    /// The compile state of the view the current mode shows.
    pub fn compile_status(&self) -> CompileStatus {
        let busy = match &self.engine {
            Some(engine) => engine.is_busy(),
            // The fonts are still being found and the engine will start then.
            None => self.target.is_some() && self.fonts.is_none(),
        };
        CompileStatus::of(self.snapshot(self.mode.view()).map(|s| &**s), busy)
    }

    /// The revision of `path`'s buffer that a document compiled at engine revision
    /// `engine_revision` (`Document::revision`, `Snapshot::revision`) was made from: replay
    /// `buffer.edits_since(it)` to move the document's source offsets onto the live text.
    /// `None` when that is too long ago to tell; treat the document as stale then.
    pub fn buffer_revision(&self, path: &Path, engine_revision: u64) -> Option<u64> {
        self.revisions.buffer_revision(path, engine_revision)
    }

    // ---- changing --------------------------------------------------------------

    /// Opens `path` in the centre: the buffer of an earlier opening if there is one, with
    /// its unsaved edits, else the file from disk. Points the engine at it.
    pub fn open(&mut self, path: &Path, cx: &mut Context<Self>) -> io::Result<Entity<OpenFile>> {
        let path = path.canonicalize()?;
        let file = match self.files.get(&path) {
            Some((file, _)) => file.clone(),
            None => self.add_file(&path, cx)?,
        };
        self.background.remove(&path);
        self.open = Some(file.clone());
        let target = CompileTarget::new(self.project.as_ref(), &self.folder, &path);
        match (&self.engine, &self.target) {
            (Some(engine), Some(old)) if old.same_compilation(&target) => {
                if old.focus != target.focus {
                    engine.set_focus(&target.focus);
                }
                self.target = Some(target);
            }
            _ => {
                self.target = Some(target);
                self.start_engine(cx);
            }
        }
        cx.emit(WorkspaceEvent::Opened);
        cx.notify();
        Ok(file)
    }

    /// The buffer of `path`, opened without showing it in the centre (an Inspector edit of
    /// the theme while a chapter is open): the buffer of an earlier opening if there is one,
    /// else the file from disk. Its edits reach the engine like the open file's.
    pub fn open_in_background(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> io::Result<Entity<OpenFile>> {
        let path = path.canonicalize()?;
        if let Some((file, _)) = self.files.get(&path) {
            return Ok(file.clone());
        }
        let file = self.add_file(&path, cx)?;
        self.background.insert(path);
        Ok(file)
    }

    /// Reads `path` (canonical) into a new buffer of this window and hands its text to the
    /// engine at once. The engine must never read a file a buffer holds from disk: the
    /// buffer normalises line endings (and drops a BOM), so offsets into the disk's text
    /// would not be offsets into the buffer's.
    fn add_file(&mut self, path: &Path, cx: &mut Context<Self>) -> io::Result<Entity<OpenFile>> {
        let text = FileText::open(path)?;
        let file = cx.new(|_| OpenFile::new(text));
        let subscription = cx.subscribe(&file, Self::file_event);
        self.files
            .insert(path.to_path_buf(), (file.clone(), subscription));
        self.send_text(&file, cx);
        Ok(file)
    }

    /// Sends `file`'s text to the engine, numbered.
    fn send_text(&mut self, file: &Entity<OpenFile>, cx: &gpui::App) {
        let text = file.read(cx);
        let number = self.revisions.record(text.path(), text.revision());
        if let Some(engine) = &self.engine {
            engine.set_text(text.path(), text.buffer().text(), number);
        }
    }

    /// Looks for the project around the folder again, after a `tyde.toml` was written there
    /// ("Set up as project"): the project, its index and what compiles follow, and the open
    /// file stays open. Emits [`WorkspaceEvent::IndexChanged`].
    pub fn rediscover(&mut self, cx: &mut Context<Self>) {
        let (project, plain) = match Project::discover(&self.folder) {
            Discovery::Project(project) => (Some(project), None),
            Discovery::Plain { reason, .. } => (None, Some(reason)),
        };
        self.project = project;
        self.plain = plain;
        self.index = self.project.as_ref().map(|p| Arc::new(p.index()));
        if let Some(file) = self.open.clone() {
            let path = file.read(cx).path().to_path_buf();
            // Opening it again works out what compiles now, and restarts the engine if that
            // changed.
            if let Err(e) = self.open(&path, cx) {
                self.notice(
                    format!("Cannot reopen {}: {e}", session::name_of(&path)),
                    cx,
                );
            }
        }
        cx.emit(WorkspaceEvent::IndexChanged);
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        if let Some(engine) = &self.engine {
            engine.set_views(mode.views());
        }
        cx.emit(WorkspaceEvent::ModeChanged);
        cx.notify();
    }

    /// Ctrl+S: writes the open file, and any file edited only in the background (a theme
    /// token changed from the Inspector), to disk; see [`Workspace::save_file`].
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let mut files: Vec<Entity<OpenFile>> = self.open.iter().cloned().collect();
        files.extend(
            self.dirty_files(cx)
                .into_iter()
                .filter(|f| self.background.contains(f.read(cx).path())),
        );
        let mut saved = Vec::new();
        for file in &files {
            if !self.save_file(file, cx) {
                return;
            }
            saved.push(file.read(cx).file_name());
        }
        if saved.len() > 1 {
            self.notice(format!("Saved {}", saved.join(", ")), cx);
        }
    }

    /// Whether any buffer of this window has unsaved edits (the title's mark).
    pub fn any_dirty(&self, cx: &gpui::App) -> bool {
        self.files().any(|f| f.read(cx).is_dirty())
    }

    /// Writes every opened file with unsaved edits. True when all of them were written.
    pub fn save_all(&mut self, cx: &mut Context<Self>) -> bool {
        let dirty = self.dirty_files(cx);
        let mut ok = true;
        for file in &dirty {
            ok &= self.save_file(file, cx);
        }
        if ok && dirty.len() > 1 {
            self.notice(format!("Saved {} files", dirty.len()), cx);
        }
        ok
    }

    /// Writes `file` (one opened in this window) to disk; rebuilds the project index when
    /// the file is one it reads. True when it was written.
    pub fn save_file(&mut self, file: &Entity<OpenFile>, cx: &mut Context<Self>) -> bool {
        let file = file.clone();
        let name = file.read(cx).file_name();
        if let Err(e) = file.update(cx, |file, cx| file.save(cx)) {
            self.notice(format!("Cannot save {name}: {e}"), cx);
            return false;
        }
        // The engine keeps the buffer's text (it has had it since the file was opened), not
        // the disk's: the two may differ in line endings and a BOM, and offsets must stay the
        // buffer's.
        let path = file.read(cx).path().to_path_buf();
        if let Some(project) = &self.project {
            if session::is_index_file(project, &path) {
                if path == project.manifest_path() {
                    if let Ok(reloaded) = Project::load(&project.root) {
                        self.project = Some(reloaded);
                    }
                }
                self.index = self.project.as_ref().map(|p| Arc::new(p.index()));
                cx.emit(WorkspaceEvent::IndexChanged);
            }
        }
        self.disk
            .insert(path, super::text::modified(file.read(cx).path()));
        self.notice(format!("Saved {name}"), cx);
        true
    }

    /// Looks at the disk for changes made by other programs (on window activation): a clean
    /// buffer whose file changed is reloaded (one undo step; the views and the engine
    /// follow), a buffer with unsaved edits is left alone and named in a notice, and when
    /// any file the last compilation read changed the engine compiles again (and the index
    /// is rebuilt when the file is one it reads). A buffer whose file was deleted keeps its
    /// text, becomes unsaved and is named in a notice. Returns the changed paths.
    pub fn check_disk(&mut self, cx: &mut Context<Self>) -> Vec<PathBuf> {
        let mut changed: Vec<PathBuf> = Vec::new();
        let mut kept: Vec<String> = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        let mut gone: Vec<String> = Vec::new();
        let files: Vec<Entity<OpenFile>> = self.files().cloned().collect();
        for file in files {
            if file.read(cx).gone_from_disk() {
                gone.push(file.read(cx).file_name());
                file.update(cx, |f, cx| f.forget_disk(cx));
                continue;
            }
            let (stale, dirty, path, name) = {
                let f = file.read(cx);
                (
                    f.changed_on_disk(),
                    f.is_dirty(),
                    f.path().to_path_buf(),
                    f.file_name(),
                )
            };
            if !stale {
                continue;
            }
            if dirty {
                kept.push(name);
                continue;
            }
            match file.update(cx, |f, cx| f.reload(cx)) {
                Ok(_) => changed.push(path),
                Err(e) => failed.push(format!("{name}: {e}")),
            }
        }
        // The files the compilation read that no buffer holds.
        for (path, seen) in self.disk.iter_mut() {
            let now = super::text::modified(path);
            if now != *seen {
                *seen = now;
                if !self.files.contains_key(path) && !changed.contains(path) {
                    changed.push(path.clone());
                }
            }
        }
        if !changed.is_empty() {
            if let Some(engine) = &self.engine {
                engine.files_changed();
            }
            if let Some(project) = &self.project {
                if changed.iter().any(|p| session::is_index_file(project, p)) {
                    if let Ok(reloaded) = Project::load(&project.root) {
                        self.project = Some(reloaded);
                    }
                    self.index = self.project.as_ref().map(|p| Arc::new(p.index()));
                    cx.emit(WorkspaceEvent::IndexChanged);
                }
            }
        }
        let names = |list: &[String]| list.join(", ");
        if !gone.is_empty() {
            self.notice(
                format!(
                    "{} deleted on disk; the text is kept here as unsaved (Ctrl+S writes it back)",
                    names(&gone)
                ),
                cx,
            );
        } else if !failed.is_empty() {
            self.notice(format!("Cannot reload {}", names(&failed)), cx);
        } else if !kept.is_empty() {
            self.notice(
                format!(
                    "{} changed on disk; your unsaved edits are kept (saving overwrites it)",
                    names(&kept)
                ),
                cx,
            );
        } else if !changed.is_empty() {
            let (deleted, written): (Vec<&PathBuf>, Vec<&PathBuf>) =
                changed.iter().partition(|p| !p.exists());
            let list = |paths: &[&PathBuf]| -> String {
                let shown: Vec<String> = paths.iter().map(|p| session::name_of(p)).collect();
                names(&shown)
            };
            let text = match (deleted.is_empty(), written.is_empty()) {
                (true, _) => format!("Changed on disk: {}", list(&written)),
                (false, true) => format!("Deleted on disk: {}", list(&deleted)),
                (false, false) => format!(
                    "Changed on disk: {}; deleted: {}",
                    list(&written),
                    list(&deleted)
                ),
            };
            self.notice(text, cx);
        }
        cx.notify();
        changed
    }

    /// Exports the compiled document as a PDF beside the main file; the outcome arrives as
    /// a notice.
    pub fn export_pdf(&mut self, cx: &mut Context<Self>) {
        let (Some(engine), Some(target)) = (&self.engine, &self.target) else {
            self.notice("Nothing to export yet", cx);
            return;
        };
        let out = target.pdf_path();
        let (done, outcome) = oneshot::channel::<Result<Exported, ExportError>>();
        engine.export_pdf(out, move |result| {
            let _ = done.send(result);
        });
        self.notice("Exporting PDF…", cx);
        cx.spawn(async move |this, cx| {
            let text = match outcome.await {
                Ok(Ok(exported)) => format!(
                    "Exported {} ({} KB)",
                    session::name_of(&exported.path),
                    exported.bytes.div_ceil(1024)
                ),
                Ok(Err(e)) => format!("Export failed: {e}"),
                Err(_) => "Export failed: the engine stopped".to_string(),
            };
            let _ = this.update(cx, |ws, cx| ws.notice(text, cx));
        })
        .detach();
    }

    fn notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(WorkspaceEvent::Notice(text.into()));
    }

    // ---- the engine ------------------------------------------------------------

    /// Starts an engine on `target`, replacing the one there was, once the fonts are in.
    fn start_engine(&mut self, cx: &mut Context<Self>) {
        let (Some(fonts), Some(target)) = (&self.fonts, &self.target) else {
            return;
        };
        let mut config = Config::new(&target.root, &target.main);
        config.focus = Some(target.focus.clone());
        config.views = self.mode.views();
        config.fonts = Some(fonts.clone());
        let wake = self.wake.clone();
        let engine = Engine::spawn(config, move || {
            let _ = wake.unbounded_send(());
        });
        // The old engine's documents belong to another compilation.
        self.snapshots = [None, None];
        cx.emit(WorkspaceEvent::Compiled(View::Page));
        cx.emit(WorkspaceEvent::Compiled(View::Flow));
        match engine {
            Ok(engine) => {
                // Every buffer, so that each one's text and revision are on record with
                // this engine (it ignores files outside its root).
                self.engine = Some(engine);
                let files: Vec<Entity<OpenFile>> = self.files().cloned().collect();
                for file in &files {
                    self.send_text(file, cx);
                }
            }
            Err(e) => {
                self.engine = None;
                let name = session::name_of(&target.main);
                self.notice(format!("Cannot compile {name}: {e}"), cx);
            }
        }
        cx.notify();
    }

    /// The engine woke: take in new snapshots.
    fn pump(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = &self.engine else {
            return;
        };
        for view in [View::Page, View::Flow] {
            let latest = engine.snapshot(view);
            let slot = &mut self.snapshots[view as usize];
            let same = match (&latest, &*slot) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                // The files this compilation read, for `check_disk`.
                if let Some(document) = latest.as_ref().and_then(|s| s.document.as_ref()) {
                    for path in document.world().paths() {
                        if !self.disk.contains_key(path) {
                            let seen = super::text::modified(path);
                            self.disk.insert(path.to_path_buf(), seen);
                        }
                    }
                }
                *slot = latest;
                cx.emit(WorkspaceEvent::Compiled(view));
            }
        }
        cx.emit(WorkspaceEvent::Woke);
        cx.notify();
    }

    fn file_event(&mut self, file: Entity<OpenFile>, event: &FileEvent, cx: &mut Context<Self>) {
        if let FileEvent::Edited { .. } = *event {
            self.send_text(&file, cx);
        }
        // The shell draws the open file's state (title, caret, counts) from here.
        if self.open.as_ref() == Some(&file) {
            cx.notify();
        }
    }
}
