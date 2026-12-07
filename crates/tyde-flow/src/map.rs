//! Assigning frame items to source blocks.
//!
//! Each leaf of the page frames (a run of glyphs, a shape, an image) is given to the block that
//! produced it, trying in order:
//!
//! 1. **Tag**: Typst brackets the output of locatable elements (headings, paragraphs, lists,
//!    figures, …) with tags that carry the element's span. The innermost open tag whose span
//!    lies in the main file, inside a block that is not a definition, names the owner. This is
//!    what owns list markers, figure supplements and bibliography items, whose own spans are
//!    detached, and outline entries, whose spans point at the headings they quote. Groups laid
//!    out away from their source (floats, footnote entries) name their logical parent, which is
//!    used the same way.
//! 2. **Direct**: failing that, the item's own span, by the same test.
//! 3. **Include**: a span (the item's or a tag's) in a file that exactly one `#include` block
//!    names gives the item to that block.
//! 4. **Scope**: the innermost tag or group whose resolved items all belong to one block adopts
//!    its unresolved items. This owns what a component draws around the content it was passed
//!    (a callout's box and title).
//! 5. **Order**: what is left sits, in frame order, between items of two known blocks. If the
//!    source has blocks between those two that produced nothing so far, they are the ones.
//!    Among several such candidates, an item whose span lies in the body of `#let name(..)`
//!    (in any file) goes to the candidate that mentions `name`; without that hint, units of
//!    output are dealt to candidates one to one. This is an inference, and it is flagged: it is
//!    how a call such as `#divider()` that is handed no content from the main file gets its
//!    output.
//! 6. **Definition**: an item whose span points into a `set`/`show`/`let` block and that no
//!    other block claimed goes to that definition (the title a `#show: template.with(title: ..)`
//!    line passes in; a header from `#set page(header: ..)`).
//!
//! Whatever remains is reported as unowned.

use std::collections::HashMap;
use std::ops::Range;

use serde::Serialize;
use typst::syntax::{FileId, LinkedNode, Source, Span, SpanKind};
use typst::World;
use typst_layout::PagedDocument;

use crate::cut::{cut, BlockKind, SourceBlock};
use crate::frames::{collect, Collected, Item, ItemKind, Rect};

/// Where a region sits relative to the flow of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// In reading order, where the block stands.
    Flow,
    /// Laid out away from the block's place in the flow: a float, a footnote entry, anything
    /// `place`d.
    Displaced,
    /// Page furniture: header, footer, background, the footnote separator.
    Artifact,
}

/// How items were assigned to a block, see the module documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Via {
    pub direct: usize,
    pub include: usize,
    pub tag: usize,
    pub scope: usize,
    pub order: usize,
    pub definition: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Direct,
    Include,
    Tag,
    Scope,
    Order,
    Definition,
}

/// The area a block's output covers on one page in one role.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Region {
    /// Zero-based page index.
    pub page: usize,
    pub role: Role,
    pub rect: Rect,
    /// Number of frame items united into `rect`.
    pub items: usize,
}

/// A block of the main file with the regions it was typeset into.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    pub index: usize,
    #[serde(flatten)]
    pub source: SourceBlock,
    /// Empty for blocks without output of their own.
    pub regions: Vec<Region>,
    /// Where the block stands in the flow: the top of its flow region or, for a block whose
    /// output was all laid out elsewhere (a floating figure), the point in the flow where its
    /// element was encountered. `None` for blocks without output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    pub via: Via,
    /// Some of this block's items were assigned by position in the frame order rather than by
    /// provenance (rule 5).
    pub inferred: bool,
    /// The inference had to split a run of items among several candidate blocks without a clear
    /// correspondence. Treat the regions as a guess.
    pub ambiguous: bool,
}

impl Block {
    pub fn kind(&self) -> BlockKind {
        self.source.kind
    }

    pub fn range(&self) -> Range<usize> {
        self.source.range.clone()
    }

    pub fn is_visible(&self) -> bool {
        !self.regions.is_empty()
    }

    /// The block's region in the flow of `page`, if any.
    pub fn flow_region(&self, page: usize) -> Option<&Region> {
        self.regions
            .iter()
            .find(|r| r.page == page && r.role == Role::Flow)
    }
}

/// A vertical position on a page.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Anchor {
    pub page: usize,
    pub y: f64,
}

/// A frame item no block could be found for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unowned {
    pub page: usize,
    pub rect: Rect,
    pub kind: ItemKind,
    /// Page furniture rather than content.
    pub artifact: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// File of the item's span; `None` if the span is detached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Range<usize>>,
}

/// Size of a page in points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PageSize {
    pub width: f64,
    pub height: f64,
}

/// A compiled document cut into blocks.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlowMap {
    pub pages: Vec<PageSize>,
    /// Every block of the main file, in source order.
    pub blocks: Vec<Block>,
    pub unowned: Vec<Unowned>,
    /// Number of frame items looked at.
    pub items: usize,
}

/// Cuts `source` (the main file of `document`) into blocks and locates each in the document.
pub fn map_blocks(world: &dyn World, source: &Source, document: &PagedDocument) -> FlowMap {
    let cuts = cut(source);
    let collected = collect(document);
    let mut mapper = Mapper::new(world, source, &cuts, &collected);
    mapper.resolve();
    mapper.adopt_by_scope();
    mapper.infer_by_order();
    mapper.finish(document)
}

struct Mapper<'a> {
    world: &'a dyn World,
    main: FileId,
    cuts: &'a [SourceBlock],
    c: &'a Collected,
    includes: HashMap<FileId, Option<usize>>,
    /// Per file, the ranges of its `let` blocks and the names they define.
    lets: HashMap<FileId, Vec<(Range<usize>, String)>>,
    text: &'a str,
    /// Per file, the byte range of every syntax node by raw span. `Source::range` searches the
    /// tree per lookup, which at a root with thousands of children dominated the mapping.
    index: HashMap<FileId, HashMap<u64, Range<usize>>>,
    owner: Vec<Option<(usize, How)>>,
    ambiguous: Vec<bool>,
    /// Tags and groups that hold items of more than one block.
    shared_tags: Vec<bool>,
    shared_groups: Vec<bool>,
}

fn index_spans(node: &LinkedNode, index: &mut HashMap<u64, Range<usize>>) {
    index.insert(node.span().into_raw().get(), node.range());
    for child in node.children() {
        index_spans(&child, index);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Summary {
    Empty,
    One(usize),
    Many,
}

impl Summary {
    fn add(&mut self, block: usize) {
        *self = match *self {
            Summary::Empty => Summary::One(block),
            Summary::One(b) if b == block => Summary::One(b),
            _ => Summary::Many,
        };
    }
}

impl<'a> Mapper<'a> {
    fn new(
        world: &'a dyn World,
        source: &'a Source,
        cuts: &'a [SourceBlock],
        c: &'a Collected,
    ) -> Self {
        let main = source.id();
        // Files named by exactly one include block.
        let mut includes: HashMap<FileId, Option<usize>> = HashMap::new();
        for (i, block) in cuts.iter().enumerate() {
            let Some(path) = &block.include else { continue };
            let base = main.vpath();
            let joined = match base.parent() {
                Some(parent) => parent.join(path),
                None => base.join(path),
            };
            let Ok(vpath) = joined else { continue };
            let id = main.map(|_| vpath).intern();
            includes
                .entry(id)
                .and_modify(|e| *e = None)
                .or_insert(Some(i));
        }
        Self {
            world,
            main,
            cuts,
            c,
            includes,
            lets: HashMap::new(),
            text: source.text(),
            index: HashMap::new(),
            owner: vec![None; c.items.len()],
            ambiguous: vec![false; cuts.len()],
            shared_tags: vec![false; c.tags.len()],
            shared_groups: vec![false; c.groups.len()],
        }
    }

    fn locate(&mut self, span: Span) -> Option<(FileId, Range<usize>)> {
        let id = span.id()?;
        if let SpanKind::Range { range, .. } = span.get() {
            return Some((id, range));
        }
        let world = self.world;
        let index = self.index.entry(id).or_insert_with(|| {
            let mut index = HashMap::new();
            if let Ok(source) = world.source(id) {
                index_spans(&LinkedNode::new(source.root()), &mut index);
            }
            index
        });
        index
            .get(&span.into_raw().get())
            .cloned()
            .map(|range| (id, range))
    }

    /// The block of the main file containing `offset`.
    fn block_at(&self, offset: usize) -> Option<usize> {
        let i = self.cuts.partition_point(|b| b.range.end <= offset);
        let block = self.cuts.get(i)?;
        (block.range.start <= offset).then_some(i)
    }

    /// Rules 1 and 2 for one span.
    fn owner_of_span(&mut self, span: Span, offset: usize) -> Option<(usize, How)> {
        let (file, range) = self.locate(span)?;
        if file == self.main {
            let at = (range.start + offset)
                .min(range.end.saturating_sub(1))
                .max(range.start);
            let block = self.block_at(at)?;
            (!self.cuts[block].kind.is_definition()).then_some((block, How::Direct))
        } else {
            self.includes
                .get(&file)
                .copied()
                .flatten()
                .map(|b| (b, How::Include))
        }
    }

    /// The definition block of the main file a span points into, if any.
    fn definition_of(&mut self, span: Span) -> Option<usize> {
        let (file, range) = self.locate(span)?;
        if file != self.main {
            return None;
        }
        let block = self.block_at(range.start)?;
        self.cuts[block].kind.is_definition().then_some(block)
    }

    /// The name bound by the `let` whose body a span lies in, in whichever file.
    fn defined_by(&mut self, span: Span) -> Option<String> {
        let (file, range) = self.locate(span)?;
        let world = self.world;
        let lets = self.lets.entry(file).or_insert_with(|| {
            let Ok(source) = world.source(file) else {
                return Vec::new();
            };
            cut(&source)
                .into_iter()
                .filter_map(|b| Some((b.range, b.defines?)))
                .collect()
        });
        lets.iter()
            .find(|(r, _)| r.start <= range.start && range.start < r.end)
            .map(|(_, name)| name.clone())
    }

    /// Whether a block's source mentions `name` as a whole word.
    fn mentions(&self, block: usize, name: &str) -> bool {
        let text = &self.text[self.cuts[block].range.clone()];
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
        text.match_indices(name).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + name.len()..].chars().next();
            !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
    }

    fn tag_chain(&self, item: &Item) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(item.tag, move |t| self.c.tags[*t].parent)
    }

    /// Groups from the item's own up to, and excluding, the page root. Stops after a displaced
    /// group: what encloses it physically is unrelated to it.
    fn group_chain(&self, item: &Item) -> impl Iterator<Item = usize> + '_ {
        let mut next = Some(item.group);
        std::iter::from_fn(move || {
            let g = next?;
            let info = &self.c.groups[g];
            info.parent?;
            next = if info.displaced { None } else { info.parent };
            Some(g)
        })
    }

    fn is_artifact(&self, item: &Item) -> bool {
        self.tag_chain(item)
            .any(|t| self.c.tags[t].name == "artifact")
    }

    fn is_displaced(&self, item: &Item) -> bool {
        self.tag_chain(item).any(|t| {
            let tag = &self.c.tags[t];
            tag.displaced || tag.name == "place"
        })
    }

    /// Rules 1 to 3.
    fn resolve(&mut self) {
        let c = self.c;
        for (i, item) in c.items.iter().enumerate() {
            let direct = self.owner_of_span(item.span, usize::from(item.offset));
            // The innermost enclosing element that the main file accounts for. Where it
            // disagrees with the item's own span, the element is right about *position*: an
            // outline entry carries the span of the heading it quotes, but sits in the outline.
            let chain: Vec<usize> = self.tag_chain(item).collect();
            let tagged = chain
                .into_iter()
                .find_map(|t| self.owner_of_span(c.tags[t].span, 0));
            self.owner[i] = match (direct, tagged) {
                (Some((d, how)), Some((t, _))) if d == t => Some((d, how)),
                (_, Some((t, How::Include))) => Some((t, How::Include)),
                (_, Some((t, _))) => Some((t, How::Tag)),
                (direct, None) => direct,
            };
        }
    }

    /// Rule 4.
    fn adopt_by_scope(&mut self) {
        let c = self.c;
        let mut tags = vec![Summary::Empty; c.tags.len()];
        let mut groups = vec![Summary::Empty; c.groups.len()];
        for (i, item) in c.items.iter().enumerate() {
            let Some((block, _)) = self.owner[i] else {
                continue;
            };
            for t in self.tag_chain(item) {
                tags[t].add(block);
            }
            for g in self.group_chain(item) {
                groups[g].add(block);
            }
        }

        for (i, item) in c.items.iter().enumerate() {
            if self.owner[i].is_some() {
                continue;
            }
            let from_tags = self
                .tag_chain(item)
                .map(|t| tags[t])
                .find(|s| *s != Summary::Empty);
            let from_groups = self
                .group_chain(item)
                .map(|g| groups[g])
                .find(|s| *s != Summary::Empty);
            let adopted = match (from_tags, from_groups) {
                (Some(Summary::One(b)), _) => Some(b),
                (_, Some(Summary::One(b))) => Some(b),
                _ => None,
            };
            self.owner[i] = adopted.map(|b| (b, How::Scope));
        }
        self.shared_tags = tags.iter().map(|s| *s == Summary::Many).collect();
        self.shared_groups = groups.iter().map(|s| *s == Summary::Many).collect();
    }

    /// Rules 5 and 6.
    fn infer_by_order(&mut self) {
        let c = self.c;
        let n = self.cuts.len();
        let mut has_items = vec![false; n];
        for (block, _) in self.owner.iter().flatten() {
            has_items[*block] = true;
        }

        // Runs of unresolved items between anchors (resolved items in the flow).
        struct Run {
            items: Vec<usize>,
            prev: Option<usize>,
            next: Option<usize>,
        }
        let mut runs: Vec<Run> = Vec::new();
        let mut current: Vec<usize> = Vec::new();
        let mut prev: Option<usize> = None;
        for (i, item) in c.items.iter().enumerate() {
            match self.owner[i] {
                Some((block, _)) => {
                    if self.is_displaced(item) || self.is_artifact(item) {
                        continue;
                    }
                    if !current.is_empty() {
                        runs.push(Run {
                            items: std::mem::take(&mut current),
                            prev,
                            next: Some(block),
                        });
                    }
                    prev = Some(block);
                }
                None => {
                    if !self.is_artifact(item) && !self.is_displaced(item) {
                        current.push(i);
                    }
                }
            }
        }
        if !current.is_empty() {
            runs.push(Run {
                items: current,
                prev,
                next: None,
            });
        }

        for run in runs {
            let lo = run.prev.map_or(0, |p| p + 1);
            let hi = run.next.unwrap_or(n);
            let candidates: Vec<usize> = (lo..hi.max(lo))
                .filter(|b| !self.cuts[*b].kind.is_definition() && !has_items[*b])
                .collect();
            if candidates.is_empty() {
                // No silent block in between: the run is a part of one of its neighbours that
                // holds nothing of the neighbour's own. That happens when a page break splits
                // a component and one fragment has only what the component drew (its box and
                // title). It is the neighbour's if both sides are the same block, or if the
                // neighbour mentions the function that drew the run.
                let mut names: Vec<String> = Vec::new();
                for &i in &run.items {
                    if let Some(name) = self.defined_by(c.items[i].span) {
                        if !names.contains(&name) {
                            names.push(name);
                        }
                    }
                }
                let calls = |b: Option<usize>| {
                    b.filter(|&b| names.iter().any(|name| self.mentions(b, name)))
                };
                let owner = if run.prev.is_some() && run.prev == run.next {
                    run.prev
                } else {
                    calls(run.next).or_else(|| calls(run.prev))
                };
                if let Some(block) = owner {
                    for i in &run.items {
                        self.owner[*i] = Some((block, How::Scope));
                    }
                }
                continue;
            }

            // Units: items sharing their outermost group, else their outermost tag, not
            // counting wrappers that span several blocks (a template's frame around the body).
            let mut units: Vec<(usize, Vec<usize>)> = Vec::new();
            for &i in &run.items {
                let item = &c.items[i];
                let group = self
                    .group_chain(item)
                    .filter(|g| !self.shared_groups[*g])
                    .last();
                let tag = self
                    .tag_chain(item)
                    .filter(|t| !self.shared_tags[*t])
                    .last();
                let key = match (group, tag) {
                    (Some(g), _) => g * 2 + 1,
                    (None, Some(t)) => t * 2,
                    (None, None) => usize::MAX - i,
                };
                match units.last_mut() {
                    Some((k, members)) if *k == key => members.push(i),
                    _ => units.push((key, vec![i])),
                }
            }

            let mut assigned: Vec<Option<usize>> = vec![None; units.len()];
            let mut exact = true;
            if candidates.len() == 1 {
                assigned.fill(Some(candidates[0]));
            } else {
                // Which function drew each unit, where its spans tell: the first `let` name
                // among its items' spans that some candidate mentions.
                let mut by_name: Vec<(String, Vec<usize>)> = Vec::new();
                for (u, (_, members)) in units.iter().enumerate() {
                    let mut names: Vec<String> = Vec::new();
                    for &i in members {
                        let item = &c.items[i];
                        let chain: Vec<usize> = self.tag_chain(item).collect();
                        let spans = std::iter::once(item.span)
                            .chain(chain.into_iter().map(|t| c.tags[t].span));
                        for span in spans {
                            if let Some(name) = self.defined_by(span) {
                                if !names.contains(&name) {
                                    names.push(name);
                                }
                            }
                        }
                    }
                    let name = names
                        .into_iter()
                        .find(|name| candidates.iter().any(|&b| self.mentions(b, name)));
                    if let Some(name) = name {
                        match by_name.iter_mut().find(|(n, _)| *n == name) {
                            Some((_, list)) => list.push(u),
                            None => by_name.push((name, vec![u])),
                        }
                    }
                }

                for (name, list) in &by_name {
                    let callers: Vec<usize> = candidates
                        .iter()
                        .copied()
                        .filter(|&b| self.mentions(b, name))
                        .collect();
                    // As many units as callers: one each. Otherwise spread them evenly, which
                    // is a guess as soon as there is more than one caller.
                    exact &= callers.len() == 1 || callers.len() == list.len();
                    for (k, &u) in list.iter().enumerate() {
                        assigned[u] = Some(callers[k * callers.len() / list.len()]);
                    }
                }

                if by_name.is_empty() {
                    // Nothing to go by but position.
                    exact = candidates.len() == units.len();
                    for (u, slot) in assigned.iter_mut().enumerate() {
                        *slot = Some(candidates[u.min(candidates.len() - 1)]);
                    }
                } else {
                    // Units without a hint of their own go with their neighbour.
                    for u in 0..units.len() {
                        if assigned[u].is_none() {
                            exact = false;
                            assigned[u] = (0..u)
                                .rev()
                                .find_map(|v| assigned[v])
                                .or_else(|| (u..units.len()).find_map(|v| assigned[v]));
                        }
                    }
                }
            }

            for ((_, members), block) in units.iter().zip(assigned) {
                let Some(block) = block else { continue };
                has_items[block] = true;
                self.ambiguous[block] |= !exact;
                for &i in members {
                    self.owner[i] = Some((block, How::Order));
                }
            }
        }

        // Rule 6, for everything still unowned, artifacts included.
        for (i, item) in c.items.iter().enumerate() {
            if self.owner[i].is_none() {
                let mut def = self.definition_of(item.span);
                if def.is_none() {
                    let chain: Vec<usize> = self.tag_chain(item).collect();
                    def = chain
                        .into_iter()
                        .find_map(|t| self.definition_of(c.tags[t].span));
                }
                self.owner[i] = def.map(|b| (b, How::Definition));
            }
        }
    }

    fn finish(mut self, document: &PagedDocument) -> FlowMap {
        let c = self.c;
        let mut blocks: Vec<Block> = self
            .cuts
            .iter()
            .enumerate()
            .map(|(index, source)| Block {
                index,
                source: source.clone(),
                regions: Vec::new(),
                anchor: None,
                via: Via::default(),
                inferred: false,
                ambiguous: self.ambiguous[index],
            })
            .collect();
        let mut unowned = Vec::new();

        for (i, item) in c.items.iter().enumerate() {
            let artifact = self.is_artifact(item);
            let Some((b, how)) = self.owner[i] else {
                let located = self.locate(item.span);
                unowned.push(Unowned {
                    page: item.page,
                    rect: item.rect,
                    kind: item.kind,
                    artifact,
                    text: item.text.clone(),
                    file: located
                        .as_ref()
                        .map(|(id, _)| id.vpath().get_without_slash().to_string()),
                    range: located.map(|(_, r)| r),
                });
                continue;
            };
            let role = if artifact {
                Role::Artifact
            } else if self.is_displaced(item) {
                Role::Displaced
            } else {
                Role::Flow
            };
            let block = &mut blocks[b];
            match how {
                How::Direct => block.via.direct += 1,
                How::Include => block.via.include += 1,
                How::Tag => block.via.tag += 1,
                How::Scope => block.via.scope += 1,
                How::Order => block.via.order += 1,
                How::Definition => block.via.definition += 1,
            }
            block.inferred |= how == How::Order;
            match block
                .regions
                .iter_mut()
                .find(|r| r.page == item.page && r.role == role)
            {
                Some(region) => {
                    region.rect = region.rect.union(item.rect);
                    region.items += 1;
                }
                None => block.regions.push(Region {
                    page: item.page,
                    role,
                    rect: item.rect,
                    items: 1,
                }),
            }
        }

        for block in &mut blocks {
            block.regions.sort_by(|a, b| {
                (a.page, a.role != Role::Flow, a.rect.y0)
                    .partial_cmp(&(b.page, b.role != Role::Flow, b.rect.y0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }

        for block in &mut blocks {
            block.anchor = block
                .regions
                .iter()
                .find(|r| r.role == Role::Flow)
                .map(|r| Anchor {
                    page: r.page,
                    y: r.rect.y0,
                });
        }
        for t in 0..c.tags.len() {
            let tag = &c.tags[t];
            let in_flow = std::iter::successors(Some(t), |t| c.tags[*t].parent)
                .all(|t| !c.tags[t].displaced && c.tags[t].name != "artifact");
            if !in_flow {
                continue;
            }
            if let Some((b, _)) = self.owner_of_span(tag.span, 0) {
                let block = &mut blocks[b];
                if block.anchor.is_none() && block.is_visible() {
                    block.anchor = Some(Anchor {
                        page: tag.page,
                        y: tag.y,
                    });
                }
            }
        }

        FlowMap {
            pages: document
                .pages()
                .iter()
                .map(|p| PageSize {
                    width: p.frame.width().to_pt(),
                    height: p.frame.height().to_pt(),
                })
                .collect(),
            blocks,
            unowned,
            items: c.items.len(),
        }
    }
}
