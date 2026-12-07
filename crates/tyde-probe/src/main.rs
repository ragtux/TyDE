//! `tyde-probe <file.typ>`: compile a Typst file, cut it into Flow blocks and report.
//!
//! Prints the block list as JSON on stdout and timings on stderr. With `--out <dir>` it also
//! writes an inspection page: each page rendered to PNG and an `index.html` that overlays every
//! block's regions, so the cut can be judged by eye.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use serde::Serialize;
use tyde_flow::{BlockKind, CutReport, FlowMap, Role};
use tyde_world::{Level, PageMode, ProjectWorld, WorldOptions};

const USAGE: &str = "\
usage: tyde-probe <file.typ> [options]

  --root <dir>        project root (default: the file's directory)
  --mode <mode>       forced (default): one endless page, enforced
                      endless: page height defaults to auto, the document may override
                      paged: the document's own pages
  --out <dir>         write page PNGs and index.html with the block overlay
  --no-system-fonts   only the fonts embedded in Typst (reproducible)
  --dump-frames       print the frame tree with resolved spans instead of JSON
  --summary           print a one-line summary instead of JSON
  --clicks            cross-check against typst-ide's click jump on a 6 pt grid
                      (quadratic in document length; for short documents)
  --edits <n>         warm recompiles to time (default 5)
  --edit-at <0..1>    where the timed edit goes: 0 first paragraph, 1 last (default 1)";

struct Args {
    file: PathBuf,
    root: Option<PathBuf>,
    mode: PageMode,
    out: Option<PathBuf>,
    system_fonts: bool,
    dump_frames: bool,
    summary: bool,
    clicks: bool,
    edits: usize,
    edit_at: f64,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        file: PathBuf::new(),
        root: None,
        mode: PageMode::EndlessForced,
        out: None,
        system_fonts: true,
        dump_frames: false,
        summary: false,
        clicks: false,
        edits: 5,
        edit_at: 1.0,
    };
    let mut file = None;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--root" => args.root = Some(value("--root")?.into()),
            "--out" => args.out = Some(value("--out")?.into()),
            "--mode" => {
                args.mode = match value("--mode")?.as_str() {
                    "forced" => PageMode::EndlessForced,
                    "endless" => PageMode::EndlessDefault,
                    "paged" => PageMode::Paged,
                    other => return Err(format!("unknown mode `{other}`")),
                }
            }
            "--edits" => {
                args.edits = value("--edits")?
                    .parse()
                    .map_err(|_| "--edits needs a number")?
            }
            "--edit-at" => {
                args.edit_at = value("--edit-at")?
                    .parse::<f64>()
                    .map_err(|_| "--edit-at needs a number")?
                    .clamp(0.0, 1.0)
            }
            "--no-system-fonts" => args.system_fonts = false,
            "--dump-frames" => args.dump_frames = true,
            "--summary" => args.summary = true,
            "--clicks" => args.clicks = true,
            "-h" | "--help" => return Err(String::new()),
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`")),
            other => file = Some(PathBuf::from(other)),
        }
    }
    args.file = file.ok_or("no input file")?;
    Ok(args)
}

#[derive(Serialize)]
struct Timings {
    font_discovery_ms: f64,
    cold_compile_ms: f64,
    /// Median over the timed one-character edits.
    warm_recompile_ms: f64,
    warm_recompile_all_ms: Vec<f64>,
    /// Cutting the source into blocks, syntax only.
    cut_ms: f64,
    /// Cutting plus locating every block in the document.
    map_ms: f64,
}

#[derive(Serialize)]
struct Output<'a> {
    file: String,
    mode: &'static str,
    timings: &'a Timings,
    report: &'a CutReport,
    /// Cross-check against `typst_ide::jump_from_click` on a 6 pt grid (`--clicks`).
    #[serde(skip_serializing_if = "Option::is_none")]
    click_agreement: Option<&'a tyde_flow::ClickAgreement>,
    #[serde(flatten)]
    map: &'a FlowMap,
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1e5).round() / 100.0
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("error: {message}\n");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args) -> Result<(), String> {
    let file = args
        .file
        .canonicalize()
        .map_err(|e| format!("{}: {e}", args.file.display()))?;
    let root = match &args.root {
        Some(root) => root.clone(),
        None => file
            .parent()
            .ok_or("file has no parent directory")?
            .to_path_buf(),
    };

    let start = Instant::now();
    let fonts = tyde_world::Fonts::discover(args.system_fonts);
    let font_discovery = start.elapsed();

    let options = WorldOptions {
        page_mode: args.mode,
        system_fonts: args.system_fonts,
        inputs: Vec::new(),
    };
    let mut world = ProjectWorld::with_fonts(&root, &file, options, fonts)
        .map_err(|e| format!("cannot open project: {e}"))?;

    let cold = world.compile();
    for d in &cold.diagnostics {
        let level = if d.level == Level::Error {
            "error"
        } else {
            "warning"
        };
        let place = match (&d.file, &d.range) {
            (Some(file), Some(range)) => format!(" [{file}:{}..{}]", range.start, range.end),
            _ => String::new(),
        };
        eprintln!("{level}: {}{place}", d.message);
        for hint in &d.hints {
            eprintln!("  hint: {hint}");
        }
    }
    let Some(document) = cold.document else {
        return Err("compilation failed".into());
    };
    let source = world.main_source().map_err(|e| e.to_string())?;

    if args.dump_frames {
        print!("{}", tyde_flow::dump_frames(&world, &document));
        return Ok(());
    }

    let start = Instant::now();
    let cuts = tyde_flow::cut(&source);
    let cut_time = start.elapsed();
    let start = Instant::now();
    let map = tyde_flow::map_blocks(&world, &source, &document);
    let map_time = start.elapsed();
    let report = map.report();
    let clicks = args
        .clicks
        .then(|| tyde_flow::click_agreement(&world, &document, &map, 6.0));

    // Warm recompiles: type one character at the end of a paragraph, again and again.
    let original = source.text().to_string();
    let paragraphs: Vec<usize> = cuts
        .iter()
        .filter(|b| b.kind == BlockKind::Paragraph)
        .map(|b| b.range.end)
        .collect();
    let at = match paragraphs.len() {
        0 => original.len(),
        n => paragraphs[((n - 1) as f64 * args.edit_at).round() as usize],
    };
    let mut warm = Vec::new();
    for i in 0..args.edits {
        // A different text every time, so that no compilation is answered from the cache
        // wholesale: one more character typed at the same place.
        let mut edited = original.clone();
        edited.insert_str(at, &"x".repeat(i + 1));
        world.set_override(&file, edited);
        let compiled = world.compile();
        if compiled.document.is_none() {
            return Err("recompilation after an edit failed".into());
        }
        warm.push(ms(compiled.duration));
    }
    world.clear_override(&file);
    let mut sorted = warm.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or(f64::NAN);

    let timings = Timings {
        font_discovery_ms: ms(font_discovery),
        cold_compile_ms: ms(cold.duration),
        warm_recompile_ms: median,
        warm_recompile_all_ms: warm,
        cut_ms: ms(cut_time),
        map_ms: ms(map_time),
    };
    let mode = match args.mode {
        PageMode::Paged => "paged",
        PageMode::EndlessDefault => "endless",
        PageMode::EndlessForced => "forced",
    };

    eprintln!(
        "timings: fonts {} ms, cold compile {} ms, warm recompile {} ms (median of {}), cut {} ms, map {} ms",
        timings.font_discovery_ms,
        timings.cold_compile_ms,
        timings.warm_recompile_ms,
        timings.warm_recompile_all_ms.len(),
        timings.cut_ms,
        timings.map_ms,
    );

    if let Some(out) = &args.out {
        write_inspection(out, &file, &document, &map, &report, source.text(), mode)?;
        eprintln!("wrote {}", out.join("index.html").display());
    }

    if args.summary {
        let clicks = match &clicks {
            Some(c) => format!(
                "; clicks: {} hits, {} agree, {} disagree, {} in definitions",
                c.hits, c.agree, c.disagree, c.in_definition
            ),
            None => String::new(),
        };
        println!("{}{clicks}", summary_line(&file, &report));
    } else {
        let output = Output {
            file: file.display().to_string(),
            mode,
            timings: &timings,
            report: &report,
            click_agreement: clicks.as_ref(),
            map: &map,
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&output).map_err(|e| e.to_string())?
        );
    }
    Ok(())
}

fn summary_line(file: &Path, r: &CutReport) -> String {
    format!(
        "{}: pages {}, blocks {} ({} visible, {} inferred, {} ambiguous), items {}/{} owned, unowned content {}, artifacts {}, displaced regions {}, overlaps {}, disorders {}, max gap {:.1} pt, tiles: {}",
        file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        r.pages,
        r.blocks,
        r.visible_blocks,
        r.inferred_blocks,
        r.ambiguous_blocks,
        r.owned_items,
        r.items,
        r.unowned_content,
        r.unowned_artifacts,
        r.displaced_regions,
        r.overlaps.len(),
        r.disorders.len(),
        r.max_gap,
        r.tiles,
    )
}

/// CSS pixels per point in the inspection page.
const ZOOM: f64 = 1.5;

fn write_inspection(
    out: &Path,
    file: &Path,
    document: &tyde_world::PagedDocument,
    map: &FlowMap,
    report: &CutReport,
    text: &str,
    mode: &str,
) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;

    let options = typst_render::RenderOptions::default();
    for (i, page) in document.pages().iter().enumerate() {
        let pixmap = typst_render::render(page, &options);
        let png = pixmap.encode_png().map_err(|e| e.to_string())?;
        let path = out.join(format!("page-{}.png", i + 1));
        std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    }

    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let excerpt = |range: &std::ops::Range<usize>| {
        let slice = text.get(range.clone()).unwrap_or("");
        let mut short: String = slice.chars().take(160).collect();
        if short.len() < slice.len() {
            short.push('…');
        }
        short
    };

    let mut html = String::new();
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _ = write!(
        html,
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<title>tyde-probe: {name}</title>
<style>
  :root {{ color-scheme: light; }}
  body {{ margin: 0; font: 13px/1.4 system-ui, sans-serif; background: #e6e9ee; color: #1b1f27; display: flex; align-items: flex-start; }}
  main {{ padding: 16px; flex: none; }}
  aside {{ position: sticky; top: 0; height: 100vh; overflow: auto; flex: 1; min-width: 380px; background: #f6f7f9; border-left: 1px solid #c9ced8; }}
  h1 {{ font-size: 14px; margin: 12px; }}
  .verdict {{ margin: 0 12px 12px; padding: 8px 10px; border-radius: 4px; background: #fff; border: 1px solid #c9ced8; }}
  .verdict b.ok {{ color: #18794e; }} .verdict b.bad {{ color: #c1272d; }}
  .page {{ position: relative; margin-bottom: 16px; background: #fff; box-shadow: 0 1px 4px #0003; }}
  .page img {{ display: block; width: 100%; height: 100%; }}
  .r {{ position: absolute; box-sizing: border-box; border: 1px solid; }}
  .r span {{ position: absolute; left: 100%; top: 0; margin-left: 2px; font: 10px/1.2 ui-monospace, monospace; white-space: nowrap; padding: 0 3px; color: #fff; }}
  .r.flow {{ border-color: #1f4fd8; background: #1f4fd814; }} .r.flow span {{ background: #1f4fd8; }}
  .r.flow.odd {{ border-color: #0b7a75; background: #0b7a7514; }} .r.flow.odd span {{ background: #0b7a75; }}
  .r.displaced {{ border-color: #b45309; border-style: dashed; background: #b4530914; }} .r.displaced span {{ background: #b45309; }}
  .r.artifact {{ border-color: #6b7280; border-style: dotted; background: #6b728014; }} .r.artifact span {{ background: #6b7280; }}
  .r.inferred {{ border-width: 2px; border-style: double; }}
  .r.unowned {{ border-color: #c1272d; background: repeating-linear-gradient(45deg, #c1272d33 0 4px, transparent 4px 8px); }}
  .band {{ position: absolute; left: 0; right: 0; border-top: 1px dashed #1f4fd866; pointer-events: none; }}
  .hot {{ outline: 3px solid #f59e0b; z-index: 5; }}
  table {{ border-collapse: collapse; width: 100%; }}
  td, th {{ padding: 3px 8px; border-top: 1px solid #dde1e8; vertical-align: top; text-align: left; }}
  tr.invisible {{ color: #7a8290; }}
  tr.hot-row {{ background: #fde68a; }}
  code {{ font: 11px/1.3 ui-monospace, monospace; white-space: pre-wrap; word-break: break-word; }}
  .legend span {{ display: inline-block; margin: 0 8px 4px 0; padding: 0 5px; border: 1px solid; font-size: 11px; }}
</style></head><body><main>
"#
    );

    for (p, size) in map.pages.iter().enumerate() {
        let _ = write!(
            html,
            r#"<div class="page" style="width:{:.1}px;height:{:.1}px"><img src="page-{}.png" alt="page {}">"#,
            size.width * ZOOM,
            size.height * ZOOM,
            p + 1,
            p + 1
        );
        for band in map.bands(p) {
            let _ = write!(
                html,
                r#"<div class="band" style="top:{:.1}px"></div>"#,
                band.y1 * ZOOM
            );
        }
        for block in &map.blocks {
            for region in block.regions.iter().filter(|r| r.page == p) {
                let role = match region.role {
                    Role::Flow => "flow",
                    Role::Displaced => "displaced",
                    Role::Artifact => "artifact",
                };
                let r = region.rect;
                let _ = write!(
                    html,
                    r#"<div class="r {role}{}{}" data-b="{}" style="left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{:.1}px" title="{}"><span>{} {}</span></div>"#,
                    if block.index % 2 == 1 { " odd" } else { "" },
                    if block.inferred { " inferred" } else { "" },
                    block.index,
                    r.x0 * ZOOM,
                    r.y0 * ZOOM,
                    (r.width() * ZOOM).max(1.0),
                    (r.height() * ZOOM).max(1.0),
                    esc(&excerpt(&block.source.range)),
                    block.index,
                    kind_name(block.source.kind),
                );
            }
        }
        for u in map.unowned.iter().filter(|u| u.page == p) {
            let what = match (&u.file, &u.range) {
                (Some(file), Some(range)) => format!("{file}:{}..{}", range.start, range.end),
                _ => "detached span".to_string(),
            };
            let _ = write!(
                html,
                r#"<div class="r unowned" style="left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{:.1}px" title="unowned {:?}{}: {} {}"></div>"#,
                u.rect.x0 * ZOOM,
                u.rect.y0 * ZOOM,
                (u.rect.width() * ZOOM).max(1.0),
                (u.rect.height() * ZOOM).max(1.0),
                u.kind,
                if u.artifact { " (artifact)" } else { "" },
                esc(&what),
                esc(u.text.as_deref().unwrap_or("")),
            );
        }
        html.push_str("</div>\n");
    }

    let _ = write!(
        html,
        r#"</main><aside><h1>{name} <small>({mode})</small></h1>
<div class="verdict">Tiles: <b class="{}">{}</b> · {} blocks, {} visible, {} inferred, {} ambiguous<br>
items {}/{} owned · unowned content {} · unowned artifacts {} · displaced regions {}<br>
overlaps {} · disorders {} · max gap {:.1} pt</div>
<div class="verdict legend"><span style="border-color:#1f4fd8">flow</span><span style="border-color:#b45309;border-style:dashed">displaced</span><span style="border-color:#6b7280;border-style:dotted">artifact</span><span style="border-style:double;border-width:2px">inferred</span><span style="border-color:#c1272d">unowned</span></div>
<table><tr><th>#</th><th>kind</th><th>bytes</th><th>regions</th><th>via</th><th>source</th></tr>
"#,
        if report.tiles { "ok" } else { "bad" },
        if report.tiles { "yes" } else { "no" },
        report.blocks,
        report.visible_blocks,
        report.inferred_blocks,
        report.ambiguous_blocks,
        report.owned_items,
        report.items,
        report.unowned_content,
        report.unowned_artifacts,
        report.displaced_regions,
        report.overlaps.len(),
        report.disorders.len(),
        report.max_gap,
    );
    for block in &map.blocks {
        let regions: Vec<String> = block
            .regions
            .iter()
            .map(|r| {
                format!(
                    "p{} {:.0}–{:.0}{}",
                    r.page + 1,
                    r.rect.y0,
                    r.rect.y1,
                    match r.role {
                        Role::Flow => "",
                        Role::Displaced => " displaced",
                        Role::Artifact => " artifact",
                    }
                )
            })
            .collect();
        let v = block.via;
        let mut via = Vec::new();
        for (n, label) in [
            (v.direct, "direct"),
            (v.include, "include"),
            (v.tag, "tag"),
            (v.scope, "scope"),
            (v.order, "order"),
            (v.definition, "definition"),
        ] {
            if n > 0 {
                via.push(format!("{label} {n}"));
            }
        }
        let _ = writeln!(
            html,
            r#"<tr data-b="{}" class="{}"><td>{}</td><td>{}{}</td><td>{}..{}</td><td>{}</td><td>{}{}</td><td><code>{}</code></td></tr>"#,
            block.index,
            if block.is_visible() { "" } else { "invisible" },
            block.index,
            kind_name(block.source.kind),
            block
                .source
                .callee
                .as_ref()
                .map(|c| format!(" <i>{}</i>", esc(c)))
                .unwrap_or_default(),
            block.source.range.start,
            block.source.range.end,
            if regions.is_empty() {
                "—".to_string()
            } else {
                regions.join("<br>")
            },
            via.join(", "),
            if block.ambiguous {
                " <b>ambiguous</b>"
            } else {
                ""
            },
            esc(&excerpt(&block.source.range)),
        );
    }
    html.push_str(
        r#"</table></aside>
<script>
  const all = sel => [...document.querySelectorAll(sel)];
  function light(b, on) {
    all(`.r[data-b="${b}"]`).forEach(e => e.classList.toggle('hot', on));
    all(`tr[data-b="${b}"]`).forEach(e => e.classList.toggle('hot-row', on));
  }
  all('[data-b]').forEach(e => {
    e.addEventListener('mouseenter', () => light(e.dataset.b, true));
    e.addEventListener('mouseleave', () => light(e.dataset.b, false));
    e.addEventListener('click', () => {
      const t = document.querySelector((e.tagName === 'TR' ? '.r' : 'tr') + `[data-b="${e.dataset.b}"]`);
      if (t) t.scrollIntoView({ block: 'center', behavior: 'smooth' });
    });
  });
</script></body></html>
"#,
    );

    let path = out.join("index.html");
    std::fs::write(&path, html).map_err(|e| format!("{}: {e}", path.display()))
}

fn kind_name(kind: BlockKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{kind:?}"))
}
