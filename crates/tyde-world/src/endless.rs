//! Compilation onto one endless page, enforced.
//!
//! `typst::compile` cannot do this: `page.height` is an ordinary style property and the innermost
//! `set page` wins, so nothing put in front of the document (library defaults, a wrapper file)
//! overrides a document or template that sets its own paper. The reliable place to intervene is
//! between evaluation and layout: the evaluated content already carries the document's and its
//! template's `set page` rules as plain `Styles` on `StyledElem`s, which can be rewritten.
//!
//! This is `typst::compile_impl` (0.15.1) with that one extra step. It must be re-synced with
//! upstream on every Typst bump; it uses only public API.

use typst::comemo::{Constraint, Track};
use typst::diag::{SourceDiagnostic, SourceResult, Warned};
use typst::ecow::EcoVec;
use typst::engine::{Engine, Route, Sink, Traced};
use typst::foundations::{
    Content, NativeElement, Property, SequenceElem, Smart, Style, StyleChain, StyledElem, Styles,
    Target, TargetElem,
};
use typst::introspection::{analyze, EmptyIntrospector, Introspector, MAX_ITERS};
use typst::layout::{PageElem, PagebreakElem};
use typst::utils::Protected;
use typst::World;
use typst_layout::PagedDocument;

pub(crate) fn compile_endless(world: &dyn World) -> Warned<SourceResult<PagedDocument>> {
    let mut sink = Sink::new();
    let output = compile_impl(world, &mut sink).map_err(deduplicate);
    Warned {
        output,
        warnings: sink.warnings(),
    }
}

fn compile_impl(world: &dyn World, sink: &mut Sink) -> SourceResult<PagedDocument> {
    let world = world.track();
    let traced = Traced::default();
    let traced = traced.track();
    let library = world.library();

    let base = StyleChain::new(&library.styles);
    let target = TargetElem::target.set(Target::Paged).wrap();
    let styles = base.chain(&target);
    let empty_introspector = EmptyIntrospector;

    let main = world.main();
    let main = world.source(main).map_err(|err| {
        let mut diags = EcoVec::new();
        diags.push(SourceDiagnostic::error(
            typst::syntax::Span::detached(),
            err,
        ));
        diags
    })?;

    let content = typst_eval::eval(
        world,
        library,
        traced,
        sink.track_mut(),
        Route::default().track(),
        &main,
    )?
    .content();

    // The one deviation from upstream.
    let content = unpage(&content);

    let mut history: Vec<PagedDocument> = Vec::with_capacity(MAX_ITERS - 1);
    let mut document: PagedDocument;

    loop {
        let introspector: &dyn Introspector = match history.last() {
            Some(doc) => typst::foundations::Output::introspector(doc),
            None => &empty_introspector,
        };
        let constraint = Constraint::new();

        let mut subsink = Sink::new();
        let mut engine = Engine {
            library,
            world,
            introspector: Protected::new(introspector.track_with(&constraint)),
            traced,
            sink: subsink.track_mut(),
            route: Route::default(),
        };

        document =
            <PagedDocument as typst::foundations::Output>::create(&mut engine, &content, styles)?;

        if constraint.validate(typst::foundations::Output::introspector(&document)) {
            sink.extend_from_sink(subsink);
            break;
        }

        if history.len() == MAX_ITERS - 1 {
            let mut introspectors = [&empty_introspector as &dyn Introspector; MAX_ITERS + 1];
            for i in 1..MAX_ITERS {
                introspectors[i] = typst::foundations::Output::introspector(&history[i - 1]);
            }
            introspectors[MAX_ITERS] = typst::foundations::Output::introspector(&document);

            let warnings = analyze(world, introspectors, subsink.introspections());
            sink.extend_from_sink(subsink);
            for warning in warnings {
                sink.warn(warning);
            }
            break;
        }

        history.push(document);
    }

    let delayed = sink.delayed();
    if !delayed.is_empty() {
        return Err(delayed);
    }

    Ok(document)
}

/// Rewrites every `page.height` along the content's spine to `auto` and drops manual page
/// breaks. Only sequences and styled wrappers are descended into: page configuration is not
/// allowed inside containers, so that is everywhere it can be.
fn unpage(content: &Content) -> Content {
    if let Some(styled) = content.to_packed::<StyledElem>() {
        let styles: Styles = styled
            .styles
            .as_slice()
            .iter()
            .map(|style| match &**style {
                Style::Property(p) if p.is(PageElem::ELEM, PageElem::height.index()) => {
                    Style::Property(Property::new(PageElem::height, Smart::Auto)).wrap()
                }
                _ => style.clone(),
            })
            .collect();
        return unpage(&styled.child)
            .styled_with_map(styles)
            .spanned(content.span());
    }

    if let Some(seq) = content.to_packed::<SequenceElem>() {
        return Content::sequence(
            seq.children
                .iter()
                .filter(|c| !c.is::<PagebreakElem>())
                .map(unpage),
        )
        .spanned(content.span());
    }

    content.clone()
}

fn deduplicate(mut diags: EcoVec<SourceDiagnostic>) -> EcoVec<SourceDiagnostic> {
    let mut seen = std::collections::HashSet::new();
    diags.retain(|diag| seen.insert(typst::utils::hash128(&(&diag.span, &diag.message))));
    diags
}
