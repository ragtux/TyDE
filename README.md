# TyDE

A dedicated desktop IDE for [Typst](https://typst.app), written in Rust on
[GPUI](https://gpui.rs). Linux first.

TyDE is an independent project and is not affiliated with Typst.

## Status

**An early scaffold, not yet an editor.** The window opens and the pieces underneath it are
built and tested, but they are not connected: the Flow and Page views show sample content, and
there is no text editing yet. Do not expect to write a document in it today.

What exists:

- **The shell** (`tyde`): the window in its own look, with the Source / Flow / Page switch, a
  document panel, an Inspector panel, a status bar, a real file list and key bindings. Source
  mode shows a file's text, read only.
- **The Typst core** (`tyde-world`): the compiler embedded as a library, with unsaved-edit
  overrides and a mode that lays a document out on one endless page.
- **The Flow prototype** (`tyde-flow`, `tyde-probe`): a compiled document cut into blocks that
  map back to source ranges, the basis of the planned WYSIWYG view.
- **Projects** (`tyde-project`): the `tyde.toml` manifest, an index of a project's components
  and theme tokens, and a check for content the visual editor cannot handle.
- **Highlighting** (`tyde-highlight`): Typst syntax highlighting on Typst's own parser.
- **A demo document** (`docs/tyde-demo`): a short handbook of page design, written as a TyDE
  project.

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
just run path/to     # open a folder or a .typ file
just test            # library tests (no GPU needed)
just ci              # formatting, lints, tests and the demo's structure
just demo            # compile the demo handbook to PDF (needs the typst CLI)
just probe file.typ --summary    # how a document cuts into Flow blocks
```

`just` alone lists every recipe. Without `just`, `cargo run --release -p tyde -- <path>` does
the same as `just run`.

## Layout

| Path | What |
|---|---|
| `crates/tyde` | The app. The only crate that depends on GPUI. |
| `crates/tyde-world` | Typst `World`, compilation. |
| `crates/tyde-flow` | Blocks of a compiled document, mapped to source. |
| `crates/tyde-probe` | Command-line probe over the two above. |
| `crates/tyde-project` | Project manifest, discovery, component index, scaffolding. |
| `crates/tyde-highlight` | Typst syntax highlighting. |
| `docs/tyde-demo` | The demo handbook. |
| `docs/design` | Reference mockups of the three views. |

## Licence

MIT, see [LICENSE](LICENSE).

The app bundles Inter, JetBrains Mono and Source Serif 4, each under the SIL Open Font License
1.1; their licences are in `crates/tyde/assets/fonts`. The Typst compiler is Apache-2.0. GPUI
is Apache-2.0.
