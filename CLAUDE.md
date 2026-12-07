# TyDE

A dedicated desktop IDE for [Typst](https://typst.app), native Rust on GPUI, Linux first.
Independent project, not affiliated with Typst.

## Decisions (2026-12-06)

- **GPUI "for now".** Pinned to the same Zed commit as the sibling projects `../11.14-weep.cc/weep`
  and `../11.11-scoria.cc/scoria`; bump the three together. Everything that is not drawing lives in
  gpui-free crates so the framework stays replaceable.
- **Three modes.** *Source* (code editor), *Flow* (WYSIWYG: every block typeset, the block under
  the caret expands to its Typst source, as scoria's Live Preview does for Markdown), *Page* (the
  true paged output; the caret's block shows its source in an overlay).
- **Assisted, not mandated, structure.** Any `.typ` file opens in Source and Page. Flow and the
  Inspector switch on inside a *TyDE project* (content files of markup plus calls to known
  components, `components/*.typ`, a theme file reading a tokens dictionary, assets, bibliography).
  Outside one, the app offers "Set up as project".
- **Look: direction A, "Desk".** Light cool-grey chrome, the white page on a desk, one cobalt
  accent, docked panels, a status bar. The mockups in `docs/design/*.dc.html` are the reference for
  colours, sizes and layout (document tree left, Inspector right). TyDE has its own identity: not
  Fleet's look, not Typst's teal.
- **Typst in-process.** The compiler is a library (`tyde-world`); Tinymist over LSP comes later for
  language features. HTML export is experimental upstream: an export target at most, not a basis.

## Crates

| Crate | What |
|---|---|
| `tyde` | The app: GPUI window, panels, views. The only crate that may depend on gpui. |
| `tyde-world` | Typst `World`, compilation, frozen world snapshots. |
| `tyde-engine` | Background compilation: a worker that owns the World and hands out document snapshots, page and band bitmaps, the Flow block map. |
| `tyde-text` | The editor's text model: rope buffer, cursor, undo, soft wrap. |
| `tyde-flow` | A compiled document cut into blocks mapped to source ranges; the outline. |
| `tyde-probe` | CLI over the two above, for experiments and regression fixtures. |
| `tyde-project` | Detecting, reading and scaffolding the project structure; reading and rewriting component calls. |
| `tyde-highlight` | Typst syntax highlighting for the source editor. |
| `ztracing` | No-op stand-in for Zed's GPL crate (see root `Cargo.toml`). |

## Working rules

- NixOS: gpui builds and runs inside `nix-shell` (`nix-shell --run 'just check'`). Library crates
  need no shell: `just test`.
- To see the app without a desktop: `just shot` (`tools/shot.sh`) runs it under Xvfb and takes
  screenshots; `TYDE_PROBE` scripts keys and clicks (`crates/tyde/src/probe.rs`), `TYDE_TIMING=1`
  prints timings. Work on a scratch copy of `docs/tyde-demo`: saving and exporting write files.
- All text changes go through `OpenFile`'s edit methods (`crates/tyde/src/model`), never the
  `Buffer` directly, so the parser, the engine and the revision log stay in step.
- All Typst crates share one version, set in the root `Cargo.toml`.
- Reuse from weep and scoria is welcome (same owner, MIT); read their `CLAUDE.md` first. Zed's own
  crates other than gpui are GPL-3.0 and stay out.
- Commit only when asked.
