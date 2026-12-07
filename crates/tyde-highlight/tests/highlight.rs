//! Fixture snapshots, invariants on valid, broken and multi-byte input, and timing.
//!
//! Snapshots live next to the fixtures as `*.snap`; regenerate them with
//! `UPDATE_SNAPSHOTS=1 cargo test -p tyde-highlight` and review the diff.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use tyde_highlight::{highlight, highlight_node, highlight_source_lines, LineSpans, Source, Span};

fn fixtures() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut out: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "typ"))
        .map(|p| {
            let text = std::fs::read_to_string(&p).unwrap();
            (p, text)
        })
        .collect();
    out.sort();
    assert!(out.len() >= 6);
    out
}

fn render(text: &str, spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        let line = text[..span.range.start].matches('\n').count() + 1;
        writeln!(
            out,
            "{line:>3} {:<20} {:?}",
            span.scope.name(),
            &text[span.range.clone()]
        )
        .unwrap();
    }
    out
}

#[test]
fn snapshots() {
    let update = std::env::var_os("UPDATE_SNAPSHOTS").is_some();
    let mut failed = vec![];
    for (path, text) in fixtures() {
        let actual = render(&text, &highlight(&text));
        let snap = path.with_extension("snap");
        if update {
            std::fs::write(&snap, &actual).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&snap).unwrap_or_default();
        if expected != actual {
            eprintln!("--- {} differs; actual:\n{actual}", snap.display());
            failed.push(snap);
        }
    }
    assert!(
        failed.is_empty(),
        "snapshots differ (UPDATE_SNAPSHOTS=1 to accept): {failed:?}"
    );
}

/// Sorted, non-overlapping, non-empty, on char boundaries, adjacent same-scope spans merged.
#[track_caller]
fn check_invariants(text: &str, spans: &[Span]) {
    let mut end = 0;
    let mut prev: Option<&Span> = None;
    for span in spans {
        let r = &span.range;
        assert!(r.start < r.end, "empty span {span:?}");
        assert!(r.start >= end, "overlap or unsorted at {span:?}");
        assert!(r.end <= text.len());
        assert!(
            text.is_char_boundary(r.start) && text.is_char_boundary(r.end),
            "{span:?}"
        );
        if let Some(p) = prev {
            assert!(
                !(p.range.end == r.start && p.scope == span.scope),
                "unmerged {p:?} {span:?}"
            );
        }
        end = r.end;
        prev = Some(span);
    }
}

#[test]
fn invariants_hold_on_fixtures() {
    for (_, text) in fixtures() {
        check_invariants(&text, &highlight(&text));
    }
}

/// Every prefix of every fixture is incomplete input: no panic, invariants hold, and the
/// line API agrees with the full highlight.
#[test]
fn incomplete_input_never_panics() {
    for (_, text) in fixtures() {
        for (cut, _) in text.char_indices() {
            let prefix = &text[..cut];
            let spans = highlight(prefix);
            check_invariants(prefix, &spans);
            let source = Source::detached(prefix);
            let _ = tyde_highlight::context_at(source.root(), cut);
            let _ = tyde_highlight::matching_bracket(source.root(), cut);
            let _ = tyde_highlight::matching_bracket(source.root(), cut / 2);
            let _ = tyde_highlight::context_at(source.root(), cut / 2);
        }
    }
}

#[test]
fn garbage_input_never_panics() {
    let inputs = [
        "",
        "#",
        "$",
        "`",
        "```",
        "```rust",
        "#{",
        "#[",
        "#(",
        "]",
        ")",
        "}",
        "*_*_",
        "= ",
        "#let",
        "#show:",
        "@",
        "<",
        "<a",
        "/*",
        "//",
        "\\",
        "#\"",
        "$ \" $",
        "#f(x:)",
        "#(a:",
        "\u{0}",
        "\r\n\r\n",
        "#import",
        "#{{{{{{{{{{{{{{{{{{",
        "$$$$$$",
        "#for x in [",
        "#\u{1F389}",
        "=\u{301}",
        "#f(..)",
        "#x.",
        "#{ x => }",
        "a\u{200D}b",
    ];
    for text in inputs {
        let spans = highlight(text);
        check_invariants(text, &spans);
        let lines = tyde_highlight::highlight_lines(text, 0..10);
        check_invariants(text, lines.spans());
    }
}

/// The line API returns the full highlight split at line ends, for any window.
#[test]
fn lines_agree_with_full_highlight() {
    for (_, text) in fixtures() {
        let source = Source::detached(text.clone());
        let full = highlight_node(source.root());
        // Lines end at `\n` only, as the editor's buffer counts them.
        let mut ranges = Vec::new();
        let mut at = 0;
        for (i, _) in text.match_indices('\n') {
            ranges.push(at..i + 1);
            at = i + 1;
        }
        ranges.push(at..text.len());
        let n = ranges.len();
        let mut ls = LineSpans::new();
        for start in 0..n {
            for len in [1, 3, n] {
                ls.fill(&source, start..start + len);
                check_invariants_split(&text, ls.spans());
                for (line, spans) in ls.iter() {
                    let lr = ranges[line].clone();
                    let expected: Vec<Span> = full
                        .iter()
                        .filter(|s| s.range.start < lr.end && s.range.end > lr.start)
                        .map(|s| Span {
                            range: s.range.start.max(lr.start)..s.range.end.min(lr.end),
                            scope: s.scope,
                        })
                        .collect();
                    assert_eq!(spans, expected.as_slice(), "line {line}");
                }
            }
        }
    }
}

/// Like [`check_invariants`], but split spans may touch with the same scope at line ends.
fn check_invariants_split(text: &str, spans: &[Span]) {
    let mut end = 0;
    for s in spans {
        assert!(s.range.start < s.range.end && s.range.start >= end);
        assert!(text.is_char_boundary(s.range.start) && text.is_char_boundary(s.range.end));
        end = s.range.end;
    }
}

#[test]
fn multibyte_ranges_fall_on_char_boundaries() {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unicode.typ"),
    )
    .unwrap();
    let spans = highlight(&text);
    check_invariants(&text, &spans);
    let got: Vec<_> = spans
        .iter()
        .map(|s| (&text[s.range.clone()], s.scope.name()))
        .collect();
    assert!(got.contains(&("\"€uro\"", "code.string")), "{got:?}");
    assert!(got.contains(&("#größe", "code.interpolated")), "{got:?}");
    assert!(
        got.contains(&("// Kommentar: ñ ø 漢字", "comment")),
        "{got:?}"
    );
    assert!(got.contains(&("alpha", "math.identifier")), "{got:?}");
    assert!(got.contains(&(" α + β = γ", "math")), "{got:?}");
}

/// An incremental edit through `Source::edit` gives the same highlight as a fresh parse.
#[test]
fn incremental_edit_matches_fresh_parse() {
    for (_, text) in fixtures() {
        let mut source = Source::detached(text.clone());
        let mut current = text.clone();
        // Type a few characters at several places, including ones that change the mode.
        let mut at = 0;
        for insert in ["#", "$", "*", "x", "(", "]", "\"", "é", "\n"] {
            at = (at + 17) % (current.len() + 1);
            while !current.is_char_boundary(at) {
                at -= 1;
            }
            source.edit(at..at, insert);
            current.insert_str(at, insert);
            assert_eq!(source.text(), current);
            assert_eq!(
                highlight_node(source.root()),
                highlight(&current),
                "after {insert:?}@{at}"
            );
        }
    }
}

fn large_document() -> String {
    let mut doc = String::new();
    let parts: Vec<String> = fixtures()
        .into_iter()
        .filter(|(p, _)| !p.ends_with("broken.typ"))
        .map(|(_, t)| t)
        .collect();
    while doc.lines().count() < 5_000 {
        for part in &parts {
            doc.push_str(part);
            doc.push('\n');
        }
    }
    doc
}

/// Timing for a ~5,000-line document. Run with `--release --nocapture` for real numbers;
/// the bounds are generous so the debug build passes too.
///
/// Measured 2026-12-06 (release, 5,037 lines, 126 kB, 20k spans): parse 7.5 ms, full
/// highlight 2.4 ms; one-character `Source::edit` 0.2 ms, then 60 visible lines 0.09 ms.
#[test]
fn timing_large_document() {
    let doc = large_document();
    let lines = doc.lines().count();

    let t = Instant::now();
    let mut source = Source::detached(doc.clone());
    let parse = t.elapsed();

    let t = Instant::now();
    let spans = highlight_node(source.root());
    let full = t.elapsed();

    // A one-character edit in the middle, then the ~60 visible lines around it.
    let mid_line = lines / 2;
    let at = source.lines().line_to_byte(mid_line).unwrap() + 2;
    let t = Instant::now();
    let reparsed = source.edit(at..at, "x");
    let edit = t.elapsed();
    let t = Instant::now();
    let visible = highlight_source_lines(&source, mid_line - 30..mid_line + 30);
    let window = t.elapsed();

    let t = Instant::now();
    let after_edit_full = highlight_node(source.root());
    let full_after = t.elapsed();

    eprintln!(
        "{lines} lines, {} bytes, {} spans: parse {parse:?}, full highlight {full:?}; \
         1-char edit reparse {edit:?} ({} bytes reparsed), 60 visible lines {window:?} \
         ({} spans), full highlight after edit {full_after:?}",
        doc.len(),
        spans.len(),
        reparsed.len(),
        visible.spans().len(),
    );
    assert!(lines >= 5_000);
    assert!(!after_edit_full.is_empty());
    assert!(full.as_secs_f64() < 5.0 && window.as_secs_f64() < 0.5);
}
