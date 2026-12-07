//! What the side panels and the breadcrumb know about the open file, worked out once per change
//! rather than once per frame: the Document tab's rows, the row and block the shared caret is
//! in, and the component call there.
//!
//! [`Shell::sync_panels`] runs at the start of every render and does nothing unless the open
//! file, a buffer's revision, the project or the caret moved since the last time. The outline
//! of a file comes from its buffer when it is open in the window (the parsed `Source` the model
//! keeps, so this is syntax only), else from disk, cached by modification time. The pieces that
//! decide anything (the outline, the tree across includes, argument parsing) are gpui-free, in
//! `tyde_flow::outline` and `tyde_project::call`.
//!
//! The open file is cut into blocks once per revision (`tyde_flow::cut`, and its outline from
//! those blocks); a caret move then finds its block by a binary search. That cut scales with
//! the file, so when it is not cheap (a long file) it runs off the UI thread: while the user
//! types, the panels keep showing the last revision cut, and `facts_revision` says which
//! revision their ranges are in (map them with `TrackedRange::since` before touching the live
//! text). A keystroke then costs the panels nothing.

use super::Shell;
use crate::model::OpenFile;
use gpui::{AppContext as _, Context, Entity, ScrollStrategy, UniformListScrollHandle};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};
use tyde_flow::{BlockKind, DocRow, OutlineItem, SourceBlock};
use tyde_project::Call;
use tyde_text::Selection;
use typst_syntax::Source;

/// A cut that took less than this is made on the UI thread, in step with every edit.
const CHEAP: Duration = Duration::from_millis(4);

/// A file this long is cut off the UI thread from the start.
const LONG: usize = 256 * 1024;

/// The open file cut into blocks, with its outline, at one revision.
struct OpenCut {
    path: PathBuf,
    revision: u64,
    blocks: Rc<Vec<SourceBlock>>,
    outline: Rc<Vec<OutlineItem>>,
}

/// Where a file's cached outline came from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stamp {
    Buffer(u64),
    Disk(Option<SystemTime>),
}

/// What the rows depend on.
#[derive(Clone, PartialEq, Eq)]
struct TreeKey {
    open: PathBuf,
    revisions: Vec<(PathBuf, u64)>,
    /// The project's root and main file.
    main: Option<(PathBuf, PathBuf)>,
    epoch: u64,
}

#[derive(Default)]
pub(super) struct Panels {
    outlines: HashMap<PathBuf, (Stamp, Rc<Vec<OutlineItem>>)>,
    key: Option<TreeKey>,
    /// The caret offset the caret facts below were worked out for.
    head: Option<usize>,
    /// Bumped to make the rows be worked out again (a disk file may have changed, an include
    /// was opened or shut).
    epoch: u64,
    /// The Document tab's rows.
    pub rows: Vec<DocRow>,
    /// The row of the block the caret is in.
    pub current: Option<usize>,
    /// The open file's outline, and the item the caret is in.
    pub outline: Rc<Vec<OutlineItem>>,
    pub item: Option<usize>,
    /// The caret is inside item `item` (not between it and the next).
    pub inside: bool,
    /// The block of the open file holding the caret (definitions included), and the call it
    /// consists of, if any.
    pub block: Option<SourceBlock>,
    pub call: Option<Call>,
    /// The open file's buffer revision `block` and `call` (and `rows`, `outline`) are in.
    pub facts_revision: u64,
    /// The open file's latest cut.
    cut: Option<OpenCut>,
    /// What the last cut cost, to decide where the next one runs.
    cut_cost: Duration,
    /// A cut running off the UI thread: the file it is of.
    cutting: Option<(PathBuf, gpui::Task<()>)>,
    /// Includes opened or shut by hand, by the included file.
    pub expanded: HashMap<PathBuf, bool>,
    pub scroll: UniformListScrollHandle,
    /// The "Set up as project" band was put away for this window.
    pub offer_dismissed: bool,
}

impl Panels {
    /// Work everything out again at the next render (files on disk may have changed).
    pub fn refresh(&mut self) {
        self.epoch += 1;
    }

    /// The headings of every file whose outline was read (the open file and what the
    /// Document tab reaches), for "Go to anything".
    pub fn heading_candidates(&self, folder: &Path) -> Vec<crate::goto::Candidate> {
        let mut paths: Vec<&PathBuf> = self.outlines.keys().collect();
        paths.sort();
        paths
            .into_iter()
            .flat_map(|path| {
                let items = &self.outlines[path].1;
                items.iter().filter_map(move |item| {
                    Some(crate::goto::Candidate {
                        kind: crate::goto::Kind::Heading(item.level?),
                        label: item.label.clone(),
                        detail: crate::goto::relative(folder, path),
                        path: path.clone(),
                        offset: item.range.start,
                    })
                })
            })
            .collect()
    }

    /// The first heading of `path`, as far as its outline was read: what an include of it
    /// is called in the tree.
    pub fn title_of(&self, path: &Path) -> Option<&str> {
        let (_, items) = self.outlines.get(path)?;
        items
            .iter()
            .find(|i| i.level.is_some())
            .map(|i| i.label.as_str())
    }
}

/// The block among `blocks` (those `source` was cut into, in order) holding `offset` (its end
/// included), definitions too, and the call it consists of when it is one (a paragraph's
/// inline calls, `#emph[..]`, are not its own): a binary search.
fn block_in(
    source: &Source,
    blocks: &[SourceBlock],
    offset: usize,
) -> Option<(SourceBlock, Option<Call>)> {
    let ix = blocks.partition_point(|b| b.range.end < offset);
    let block = blocks.get(ix).filter(|b| b.range.start <= offset)?.clone();
    let call = match block.kind {
        BlockKind::Paragraph | BlockKind::List | BlockKind::Enum | BlockKind::Terms => None,
        _ => Call::find(source.root(), block.range.clone()),
    };
    Some((block, call))
}

impl Shell {
    /// Brings [`Panels`] up to date with the workspace. Cheap when nothing changed.
    pub(super) fn sync_panels(&mut self, cx: &mut Context<Self>) {
        let ws = self.workspace.read(cx);
        let Some(open) = ws.open_file().cloned() else {
            let panels = &mut self.panels;
            panels.rows.clear();
            panels.current = None;
            panels.outline = Rc::default();
            panels.item = None;
            panels.inside = false;
            panels.block = None;
            panels.call = None;
            panels.key = None;
            return;
        };
        let buffers: HashMap<PathBuf, Entity<OpenFile>> = ws
            .files()
            .map(|f| (f.read(cx).path().to_path_buf(), f.clone()))
            .collect();
        let main = ws.project().map(|p| {
            let main = p.main_path();
            (p.root.clone(), main.canonicalize().unwrap_or(main))
        });
        let self_folder = ws.folder().to_path_buf();
        let (open_path, revision, source) = {
            let file = open.read(cx);
            (
                file.path().to_path_buf(),
                file.revision(),
                file.source().clone(),
            )
        };

        // ---- the open file's cut, here or off the UI thread ----------------------------
        let current = self
            .panels
            .cut
            .as_ref()
            .is_some_and(|c| c.path == open_path && c.revision == revision);
        if !current {
            let long = self.panels.cut_cost > CHEAP || source.text().len() > LONG;
            if long {
                // One cut at a time: when it lands and the text has moved on, the next one
                // starts from the render it asks for (so fast typing is cut every so often,
                // not once per key).
                let pending = self
                    .panels
                    .cutting
                    .as_ref()
                    .is_some_and(|(p, _)| *p == open_path);
                if !pending {
                    let path = open_path.clone();
                    let source = source.clone();
                    let job = cx.background_spawn(async move {
                        let started = Instant::now();
                        let blocks = tyde_flow::cut(&source);
                        let outline = tyde_flow::outline_of(&source, &blocks);
                        (blocks, outline, started.elapsed())
                    });
                    let task = cx.spawn(async move |this, cx| {
                        let (blocks, outline, cost) = job.await;
                        let _ = this.update(cx, |this, cx| {
                            let panels = &mut this.panels;
                            panels.cutting = None;
                            panels.cut_cost = cost;
                            crate::probe::mark(|| format!("P cut off-thread in {cost:?}"));
                            panels.cut = Some(OpenCut {
                                path,
                                revision,
                                blocks: Rc::new(blocks),
                                outline: Rc::new(outline),
                            });
                            cx.notify();
                        });
                    });
                    self.panels.cutting = Some((open_path.clone(), task));
                }
                // Until it is in, the panels show the last cut of this file (another file's
                // would be wrong: show nothing).
                if self
                    .panels
                    .cut
                    .as_ref()
                    .is_some_and(|c| c.path != open_path)
                {
                    self.panels.cut = None;
                    self.panels.key = None;
                    self.panels.rows.clear();
                    self.panels.outline = Rc::default();
                    self.panels.item = None;
                    self.panels.inside = false;
                    self.panels.current = None;
                    self.panels.block = None;
                    self.panels.call = None;
                }
                if self.panels.cut.is_none() {
                    return;
                }
            } else {
                let started = Instant::now();
                let blocks = tyde_flow::cut(&source);
                let outline = tyde_flow::outline_of(&source, &blocks);
                self.panels.cut_cost = started.elapsed();
                self.panels.cut = Some(OpenCut {
                    path: open_path.clone(),
                    revision,
                    blocks: Rc::new(blocks),
                    outline: Rc::new(outline),
                });
            }
        }
        let Some(cut) = self.panels.cut.as_ref() else {
            return;
        };
        let cut_revision = cut.revision;
        let open_outline = cut.outline.clone();
        let blocks = cut.blocks.clone();

        // ---- the rows -------------------------------------------------------------------
        let mut revisions: Vec<(PathBuf, u64)> = buffers
            .iter()
            .map(|(path, f)| {
                let r = if *path == open_path {
                    cut_revision
                } else {
                    f.read(cx).revision()
                };
                (path.clone(), r)
            })
            .collect();
        revisions.sort();
        let key = TreeKey {
            open: open_path.clone(),
            revisions,
            main,
            epoch: self.panels.epoch,
        };
        let rebuilt = self.panels.key.as_ref() != Some(&key);
        if rebuilt {
            let panels = &mut self.panels;
            let outlines = &mut panels.outlines;
            let mut outline_of = |path: &Path| -> Option<Rc<Vec<OutlineItem>>> {
                if path == open_path {
                    return Some(open_outline.clone());
                }
                let stamp = match buffers.get(path) {
                    Some(f) => Stamp::Buffer(f.read(cx).revision()),
                    None => Stamp::Disk(std::fs::metadata(path).ok()?.modified().ok()),
                };
                if let Some((at, items)) = outlines.get(path) {
                    if *at == stamp {
                        return Some(items.clone());
                    }
                }
                let items = match buffers.get(path) {
                    Some(f) => tyde_flow::outline(f.read(cx).source()),
                    None => {
                        let text = std::fs::read_to_string(path).ok()?;
                        tyde_flow::outline(&Source::detached(text))
                    }
                };
                let items = Rc::new(items);
                outlines.insert(path.to_path_buf(), (stamp, items.clone()));
                Some(items)
            };
            let mut rows = match &key.main {
                Some((root, main)) => tyde_flow::document_rows(
                    root,
                    main,
                    &open_path,
                    &panels.expanded,
                    &mut outline_of,
                ),
                None => Vec::new(),
            };
            // A file the main file does not reach (a component, the theme, a plain folder's
            // file) shows its own outline.
            if !rows.iter().any(|r| r.file == open_path) {
                let root = match &key.main {
                    Some((root, _)) => root.clone(),
                    None => self_folder.clone(),
                };
                rows = file_rows(&open_path, &root, &open_outline);
            }
            // The title of the open file, for an include of it in the tree.
            outlines.insert(
                open_path.clone(),
                (Stamp::Buffer(cut_revision), open_outline.clone()),
            );
            panels.outline = open_outline;
            panels.rows = rows;
            panels.key = Some(key);
        }

        // ---- where the caret is -------------------------------------------------------------
        // Only in the cut's revision: while a newer cut is being made the caret's offset is in
        // a text the blocks do not describe, so the facts wait for it.
        if cut_revision != revision {
            return;
        }
        let head = open.read(cx).selection().head;
        if !rebuilt && self.panels.head == Some(head) && self.panels.facts_revision == revision {
            return;
        }
        let panels = &mut self.panels;
        panels.head = Some(head);
        panels.facts_revision = revision;
        panels.item = tyde_flow::item_at(&panels.outline, head);
        // The outline marks the caret's row only when the caret is in that block, as the
        // Inspector shows a block only then (between blocks both show nothing).
        let inside = panels
            .item
            .and_then(|ix| panels.outline.get(ix))
            .is_some_and(|i| i.range.start <= head && head <= i.range.end);
        panels.inside = inside;
        let current = panels.item.filter(|_| inside).and_then(|ix| {
            panels
                .rows
                .iter()
                .position(|r| r.file == open_path && r.item.as_ref().is_some_and(|(i, _)| *i == ix))
        });
        if current != panels.current {
            if let Some(row) = current {
                panels.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
            panels.current = current;
        }
        let (block, call) = block_in(&source, &blocks, head).unzip();
        panels.block = block;
        panels.call = call.flatten();
    }

    /// Opens or shuts an include of the Document tab.
    pub(super) fn toggle_include(&mut self, target: PathBuf, open: bool, cx: &mut Context<Self>) {
        self.panels.expanded.insert(target, !open);
        self.panels.refresh();
        cx.notify();
    }

    /// Moves the shared caret to `range`'s start in `path`, opening it in the centre first when
    /// another file is there.
    pub(super) fn go_to(&mut self, path: &Path, range: Range<usize>, cx: &mut Context<Self>) {
        let open = self.open(cx);
        let file = match open.filter(|f| f.read(cx).path() == path) {
            Some(file) => file,
            None => {
                self.open_file(path, None, cx);
                match self.open(cx).filter(|f| f.read(cx).path() == path) {
                    Some(file) => file,
                    None => return,
                }
            }
        };
        file.update(cx, |f, cx| {
            f.set_selection(Selection::caret(range.start), cx)
        });
        cx.notify();
    }
}

/// The rows of one file on its own: its name, then its outline one level in.
fn file_rows(path: &Path, root: &Path, items: &[OutlineItem]) -> Vec<DocRow> {
    std::iter::once(DocRow {
        file: path.to_path_buf(),
        depth: 0,
        item: None,
        target: None,
        expanded: None,
    })
    .chain(items.iter().enumerate().map(|(ix, item)| {
        DocRow {
            file: path.to_path_buf(),
            depth: item.depth + 1,
            item: Some((ix, item.clone())),
            target: item
                .include
                .as_deref()
                .map(|include| tyde_flow::resolve_include(path, root, include)),
            expanded: None,
        }
    }))
    .collect()
}
