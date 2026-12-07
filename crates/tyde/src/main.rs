//! TyDE: a desktop IDE for Typst.
//!
//! `tyde [path] [--mode source|flow|page] [--tab document|components|files] [--size WxH]` opens a
//! folder, or a `.typ` file in its folder, in the shell: the toolbar, the document
//! panel, the centre in one of the three modes, the Inspector, the status bar.
//!
//! This crate is the only one that draws. What it shows comes from the gpui-free crates
//! (`tyde-text`, `tyde-engine`, `tyde-project`, `tyde-highlight`, `tyde-flow`) through
//! the model in `model/` (the window's `Workspace` and its `OpenFile`s); `centre.rs`
//! documents how a view uses it.

mod actions;
mod assets; // the bundled fonts
mod centre; // one view per mode: the seam for the editor, Flow and Page
mod editor; // the code editor: Source mode, Flow's open block, one-line fields
mod goto; // "Go to anything": candidates and fuzzy ranking (no gpui)
mod model; // the workspace, the open files, the engine: what the views read and edit
mod probe; // TYDE_PROBE: scripted input for screenshots
mod session; // the command line, the folder's listing, small decisions (no gpui)
mod shell; // the window's root view
mod theme;
mod ui;

use gpui::{px, size, App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use session::{LeftTab, Mode};
use std::path::PathBuf;
use theme::{metrics as m, Fonts, Theme};

const USAGE: &str =
    "usage: tyde [path] [--mode source|flow|page] [--tab document|components|files] [--size WxH]";

struct Args {
    path: Option<PathBuf>,
    mode: Option<Mode>,
    tab: Option<LeftTab>,
    /// The window's size in logical pixels.
    size: (f32, f32),
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        path: None,
        mode: None,
        tab: None,
        size: (m::WINDOW_WIDTH, m::WINDOW_HEIGHT),
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--mode" => {
                let value = it.next().unwrap_or_default();
                args.mode = Some(
                    Mode::ALL
                        .into_iter()
                        .find(|m| m.label().eq_ignore_ascii_case(&value))
                        .ok_or(format!("unknown mode {value:?}"))?,
                );
            }
            "--tab" => {
                let value = it.next().unwrap_or_default();
                args.tab = Some(
                    LeftTab::ALL
                        .into_iter()
                        .find(|t| t.label().eq_ignore_ascii_case(&value))
                        .ok_or(format!("unknown tab {value:?}"))?,
                );
            }
            "--size" => {
                let value = it.next().unwrap_or_default();
                args.size = value
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .ok_or(format!("--size takes WIDTHxHEIGHT, not {value:?}"))?;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ if args.path.is_some() => return Err("one path at a time".into()),
            _ => args.path = Some(PathBuf::from(a)),
        }
    }
    Ok(args)
}

fn main() {
    probe::mark(|| "start".into());
    let args = match parse_args() {
        Ok(args) => args,
        Err(e) => {
            eprintln!("tyde: {e}\n{USAGE}");
            std::process::exit(2);
        }
    };
    let mut opened = session::resolve(args.path.as_deref());
    if let Some(mode) = args.mode {
        opened.mode = mode;
    }
    let tab = args.tab;
    let (width, height) = args.size;

    gpui_platform::application().run(move |cx: &mut App| {
        if let Err(error) = cx.text_system().add_fonts(assets::fonts()) {
            eprintln!("tyde: the bundled fonts could not be registered: {error}");
        }
        cx.set_global(Theme::light(Fonts::resolve(cx)));
        actions::bind_keys(cx);
        editor::bind_keys(cx);
        centre::page::bind_keys(cx);
        centre::flow::bind_keys(cx);

        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("TyDE".into()),
                    ..Default::default()
                }),
                // The compositor ties the window to its desktop entry through this id.
                app_id: Some("tyde".into()),
                window_min_size: Some(size(px(m::WINDOW_MIN_WIDTH), px(m::WINDOW_MIN_HEIGHT))),
                ..Default::default()
            },
            |window, cx| {
                probe::run(window, cx);
                probe::timed("the shell", || {
                    cx.new(|cx| shell::Shell::new(opened, tab, window, cx))
                })
            },
        );
        if let Err(e) = result {
            eprintln!("tyde: cannot open a window: {e:#}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
