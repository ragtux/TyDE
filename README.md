# TyDE

A dedicated desktop IDE for [Typst](https://typst.app), written in Rust on
[GPUI](https://gpui.rs). Linux first.

TyDE is an independent project and is not affiliated with Typst.

## Status

**Early software, usable for small documents, not yet for important ones.** You can open a
Typst file or folder, write in all three views, save, and export a PDF. It has been used in
tests and scripted sessions more than for real writing; expect rough edges, and keep the files
under version control.

What works:

- **Source**: a code editor with Typst highlighting, soft wrap, undo, find, bracket pairs,
  comment toggling, line moves, the clipboard, input methods, and the compiler's errors as
  squiggles.
- **Page**: the true pages, compiled in the background as you type, with zoom and fit modes.
  A click puts the caret on the clicked word and shows that block's source in an overlay;
  Enter or a double click goes to Source there.
- **Flow** (inside a TyDE project): the open file typeset block by block. Click a block to
  open it into its source in place, type, and the page reflows around it; arrows move to the
  next block, Backspace and Delete join blocks, Escape closes. Definitions (imports, set and
  show rules) are slim chips that open the same way.
- **Panels**: the document tree across `#include`s, the project's components (click + to
  insert a call), the folder's files; an Inspector that edits a component call's arguments
  and the theme's tokens with fields, switches, steppers and swatches.
- **Go to anything** (Ctrl+P): files, headings and components, fuzzy matched.
- **Files**: line endings and a byte order mark are kept as they were; saving replaces a
  file whole (written beside it, then renamed); a file changed by another program is
  reloaded when the window comes back to the front, unless it has unsaved edits; a deleted
  file is reported and kept as unsaved. Quitting with unsaved edits asks first.

What does not, yet:

- No Typst language server: no completion, hover or go to definition. Errors come from the
  compiler only.
- No tabs or split views; one file shows at a time (the others keep their unsaved edits).
- Flow and the Inspector work only inside a TyDE project, and "Set up as project" writes only
  `tyde.toml`: components and a theme have to be written by hand (see the demo).
- Only the view on screen is compiled, so Page shows nothing new while you work in Flow
  until you switch to it.
- No preferences, no dark theme, no spell checking, no bibliography tools.
- Linux only so far.

## The idea

Three views of one document:

- **Source**: a code editor.
- **Flow**: every block typeset as it will print; the block under the caret opens into its
  Typst source, and closes again when you leave it.
- **Page**: the true paged output.

Any `.typ` file opens in Source and Page. Flow and the Inspector switch on inside a *TyDE
project*, a folder laid out so the IDE can understand it: content files of markup and calls to
components, the components in `components/`, and a theme that reads its values from one
dictionary of tokens. The structure is assisted, not required.

## Building

You need a stable Rust toolchain and, for the app, the libraries GPUI links against (xcb,
xkbcommon, wayland, vulkan, fontconfig, freetype). On NixOS, `shell.nix` provides them and the
`just` recipes enter it for you.

```sh
just run             # open the demo project in TyDE
just run path/to     # open a folder or a .typ file (a file inside a project opens the project)
just test            # library tests (no GPU needed)
just test-all        # every test, the app's included
just ci              # formatting, lints, tests and the demo's structure
just demo            # compile the demo handbook to PDF (needs the typst CLI)
just probe file.typ --summary    # how a document cuts into Flow blocks
TYDE_PROBE='wait:2000,ctrl-3' just shot '5:/tmp/page.png' docs/tyde-demo
                     # a screenshot on a virtual X display (see tools/shot.sh)
```

`just` alone lists every recipe. Without `just`, `cargo run --release -p tyde -- <path>` does
the same as `just run`.

## Keys worth knowing

| Keys | What |
|---|---|
| Ctrl+1, Ctrl+2, Ctrl+3 (Ctrl+Tab) | Source, Flow, Page (the next view) |
| Ctrl+P | Go to anything |
| Ctrl+S | save the open file (and a theme edited from the Inspector) |
| Ctrl+E | export the PDF beside the main file |
| Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y | undo, redo, in any view |
| Ctrl+F, F3, Shift+F3 | find in Source |
| Ctrl+B, Ctrl+Alt+B | show or hide the left panel, the Inspector |
| Ctrl+Shift+D, Ctrl+Shift+C, Ctrl+Shift+E | the Document, Components and Files tabs |
| Ctrl+= / Ctrl+-, Ctrl+0, Ctrl+9 | zoom in Flow and Page: in, out, 100 %, fit width |
| Enter, Escape (Flow) | open the caret's block, close it |
| Ctrl+Q | quit (asks first when something is unsaved) |

The editor's own keys follow JetBrains and VS Code on Linux; the table is in
`crates/tyde/src/editor/commands.rs`.

## Layout

| Path | What |
|---|---|
| `crates/tyde` | The app. The only crate that depends on GPUI. |
| `crates/tyde-text` | The editor's text model: buffer, cursor, undo, soft wrap. |
| `crates/tyde-engine` | Background compilation, page and band bitmaps, the Flow map. |
| `crates/tyde-world` | Typst `World`, compilation. |
| `crates/tyde-flow` | Blocks of a compiled document, mapped to source. |
| `crates/tyde-probe` | Command-line probe over the two above. |
| `crates/tyde-project` | Project manifest, discovery, component index, scaffolding. |
| `crates/tyde-highlight` | Typst syntax highlighting. |
| `docs/tyde-demo` | The demo handbook. |
| `docs/design` | Reference mockups of the three views. |
| `tools/shot.sh` | Screenshots of the app on a virtual display, with scripted input. |

## Licence

MIT, see [LICENSE](LICENSE).

The app bundles Inter, JetBrains Mono and Source Serif 4, each under the SIL Open Font License
1.1; their licences are in `crates/tyde/assets/fonts`. The Typst compiler is Apache-2.0. GPUI
is Apache-2.0.
