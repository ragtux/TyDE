# TyDE task runner. `just` lists the recipes.
#
# The app links gpui, which needs the libraries in shell.nix. Recipes that build or run the app
# go through `nix-shell --run` when nix-shell exists and you are not already inside one, so
# `just run` works from a plain terminal on NixOS and unchanged on other systems.

app := `command -v nix-shell >/dev/null 2>&1 && [ -z "${IN_NIX_SHELL:-}" ] && echo "nix-shell --run" || echo "sh -c"`
demo := "docs/tyde-demo"

default:
    @just --list --unsorted

# --- The app -----------------------------------------------------------------------------------

# Open a folder or a .typ file in TyDE (release build)
run path=demo:
    {{app}} 'cargo run --release -p tyde -- {{path}}'

# The same in a debug build: quicker to compile, slower to run
dev path=demo:
    {{app}} 'cargo run -p tyde -- {{path}}'

# Type-check the app crate (pulls gpui; slow the first time)
check:
    {{app}} 'cargo check -p tyde'

# --- Libraries ---------------------------------------------------------------------------------

# Library tests only: every crate but the gpui app (fast, no GPU)
test:
    cargo test --workspace --exclude tyde

# Every test, the app's included
test-all:
    {{app}} 'cargo test --workspace'

# Tests of one crate, e.g. `just test-crate tyde-flow`
test-crate crate:
    cargo test -p {{crate}}

# Rewrite tyde-highlight's snapshots after an intended change
snapshots:
    UPDATE_SNAPSHOTS=1 cargo test -p tyde-highlight

fmt:
    cargo fmt --all

# Formatting as CI would check it
fmt-check:
    cargo fmt --all -- --check

clippy:
    {{app}} 'cargo clippy --workspace --all-targets'

# Lints for the library crates only (no gpui)
clippy-libs:
    cargo clippy --workspace --exclude tyde --all-targets

# What to run before a commit: formatting, library lints, library tests, the demo's structure
ci: fmt-check clippy-libs test demo-check

# --- Flow probe --------------------------------------------------------------------------------

# Compile a .typ file and report its Flow blocks, e.g. `just probe file.typ --summary`
probe *args:
    cargo run --release -p tyde-probe -- {{args}}

# Write the block overlay of a file as HTML and PNGs into a folder, then open index.html there
probe-view file out="target/probe":
    cargo run --release -p tyde-probe -- {{file}} --out {{out}}
    @echo "open {{out}}/index.html"

# --- The demo project (docs/tyde-demo) -----------------------------------------------------------

# Compile the demo handbook to PDF with the `typst` on PATH
demo out="target/tyde-demo.pdf":
    mkdir -p "$(dirname {{out}})"
    typst compile --root {{demo}} {{demo}}/main.typ {{out}}
    @echo "wrote {{out}}"

# What TyDE sees in the demo: components, tokens, and constructs outside the Flow subset
demo-check:
    cargo run -q -p tyde-project --example check -- {{demo}} {{demo}}/main.typ {{demo}}/chapters/*.typ

# The demo through the app's own compiler, as real pages and as Flow's endless page
demo-probe:
    cargo run -q --release -p tyde-probe -- {{demo}}/main.typ --root {{demo}} --mode paged --summary
    cargo run -q --release -p tyde-probe -- {{demo}}/main.typ --root {{demo}} --mode forced --summary

# The same structure check for any project: `just project-check path/to/project file.typ ...`
project-check dir *files:
    cargo run -q -p tyde-project --example check -- {{dir}} {{files}}

# --- Screenshots ---------------------------------------------------------------------------------

# Screenshots on a virtual display, e.g. `TYDE_PROBE='wait:2000,ctrl-3' just shot '5:/tmp/a.png' docs/tyde-demo`
shot shots *args:
    tools/shot.sh '{{shots}}' -- {{args}}
