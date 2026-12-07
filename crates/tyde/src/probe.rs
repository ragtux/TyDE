//! `TYDE_PROBE`: input sent to the window once it is up, for screenshots and checks on
//! a machine where no input can be scripted (Wayland). Borrowed from weep's `WEEP_KEYS`.
//!
//! Steps are separated by commas. A keystroke is in gpui's spelling (`ctrl-1`,
//! `ctrl-alt-b`). Mouse steps take window coordinates in logical pixels, split by `;`:
//! `click:x;y`, and `drag:x1;y1;x2;y2`, which presses, moves in steps and releases.
//! `dblclick:x;y` clicks twice; `scroll:x;y;dy` turns the wheel at a point by `dy` logical
//! pixels (positive scrolls up, as a wheel turned away), `ctrlscroll:x;y;dy` with ctrl held.
//! `hover:x;y` moves the pointer there. `type:text` types text a key at a time into the focused view (`{,}` is a comma, `{sp}`
//! a space); `ime:text` sends it as one input, as an input method commits it.
//! `action:name` dispatches an action by its name (`action:tyde::CheckDisk`) to the focused
//! element, as a key bound to it would. `wait:ms` pauses; every other step waits 300 ms after
//! itself. `quit` ends the app.
//!
//! `TYDE_TIMING=1` prints timestamps since start to stderr ([`mark`], [`timed`]): the shell's
//! creation, the first frame, each scripted key's handling, off-thread panel cuts, and any
//! shell render slower than 8 ms. It is how a slow start or slow typing is found.

use gpui::{
    point, px, App, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, ScrollDelta, ScrollWheelEvent, TouchPhase, Window,
};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static START: OnceLock<Instant> = OnceLock::new();

/// `TYDE_TIMING=1`: prints `what` with the time since the app started, to find where a slow
/// start or a slow keystroke goes. Costs nothing without the variable.
pub fn mark(what: impl FnOnce() -> String) {
    static ON: OnceLock<bool> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    if *ON.get_or_init(|| std::env::var_os("TYDE_TIMING").is_some()) {
        eprintln!("tyde: {:>9.3}s {}", start.elapsed().as_secs_f64(), what());
    }
}

/// Runs `f`, and with `TYDE_TIMING` prints how long it took.
pub fn timed<R>(what: &str, f: impl FnOnce() -> R) -> R {
    let t = Instant::now();
    let r = f();
    mark(|| format!("{what}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.));
    r
}

/// A mouse step as the events a real pointer would send.
fn mouse(step: &str) -> Option<Vec<PlatformInput>> {
    let (kind, args) = step.split_once(':')?;
    let n: Vec<f32> = args
        .split(';')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    let modifiers = Modifiers::default();
    let hover = |x: f32, y: f32, pressed_button| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button,
            modifiers,
        })
    };
    let press_n = |x: f32, y: f32, click_count| {
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers,
            click_count,
            first_mouse: false,
        })
    };
    let release_n = |x: f32, y: f32, click_count| {
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers,
            click_count,
        })
    };
    let press = |x, y| press_n(x, y, 1);
    let release = |x, y| release_n(x, y, 1);
    let wheel = |x: f32, y: f32, dy: f32, control| {
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: point(px(x), px(y)),
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers {
                control,
                ..Modifiers::default()
            },
            touch_phase: TouchPhase::Moved,
        })
    };
    Some(match (kind, n.len()) {
        ("hover", 2) => vec![hover(n[0], n[1], None)],
        ("click", 2) => vec![
            hover(n[0], n[1], None),
            press(n[0], n[1]),
            release(n[0], n[1]),
        ],
        ("dblclick", 2) => vec![
            hover(n[0], n[1], None),
            press(n[0], n[1]),
            release(n[0], n[1]),
            press_n(n[0], n[1], 2),
            release_n(n[0], n[1], 2),
        ],
        ("scroll", 3) => vec![hover(n[0], n[1], None), wheel(n[0], n[1], n[2], false)],
        ("ctrlscroll", 3) => vec![hover(n[0], n[1], None), wheel(n[0], n[1], n[2], true)],
        ("drag", 4) => {
            let mut events = vec![hover(n[0], n[1], None), press(n[0], n[1])];
            for i in 1..=8 {
                let t = i as f32 / 8.;
                let (x, y) = (n[0] + (n[2] - n[0]) * t, n[1] + (n[3] - n[1]) * t);
                events.push(hover(x, y, Some(MouseButton::Left)));
            }
            events.push(release(n[2], n[3]));
            events
        }
        _ => return None,
    })
}

/// A `type:text` or `ime:text` step: whether it goes in whole, and the text, with `{,}`
/// for a comma and `{sp}` for a space (steps are split at commas and trimmed).
fn typed(step: &str) -> Option<(bool, String)> {
    let (whole, text) = match (step.strip_prefix("type:"), step.strip_prefix("ime:")) {
        (Some(text), _) => (false, text),
        (_, Some(text)) => (true, text),
        _ => return None,
    };
    Some((whole, text.replace(COMMA, ",").replace("{sp}", " ")))
}

/// What `{,}` stands as while the steps are split at commas.
const COMMA: &str = "\u{1}";

pub fn run(window: &mut Window, cx: &mut App) {
    let Ok(steps) = std::env::var("TYDE_PROBE") else {
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let executor = cx.background_executor().clone();
            let pause = |ms| executor.timer(Duration::from_millis(ms));
            pause(1500).await;
            // `{,}` is a comma inside a step: kept out of the split, put back by `typed`.
            let steps = steps.replace("{,}", COMMA);
            for step in steps.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(ms) = step.strip_prefix("wait:") {
                    pause(ms.parse().unwrap_or(500)).await;
                } else if step == "quit" {
                    let _ = cx.update(|_, cx| cx.quit());
                } else if let Some(name) = step.strip_prefix("action:") {
                    let _ = cx.update(|window, cx| match cx.build_action(name, None) {
                        Ok(action) => window.dispatch_action(action, cx),
                        Err(e) => eprintln!("tyde: TYDE_PROBE: {step}: {e}"),
                    });
                    pause(300).await;
                } else if let Some((whole, text)) = typed(step) {
                    // Each character as a key with its text, as a keyboard sends it; `ime:`
                    // sends the whole text as one input (an input method's commit).
                    let chunks: Vec<String> = if whole {
                        vec![text]
                    } else {
                        text.chars().map(String::from).collect()
                    };
                    for chunk in chunks {
                        let key = Keystroke {
                            modifiers: Modifiers::default(),
                            key: if chunk == " " {
                                "space".into()
                            } else {
                                chunk.to_lowercase()
                            },
                            key_char: Some(chunk),
                        };
                        let t = Instant::now();
                        let _ = cx.update(|window, cx| window.dispatch_keystroke(key, cx));
                        mark(|| {
                            format!(
                                "K key handled in {:.1} ms",
                                t.elapsed().as_secs_f64() * 1000.
                            )
                        });
                        pause(20).await;
                    }
                    pause(300).await;
                } else if let Some(events) = mouse(step) {
                    for event in events {
                        let _ = cx.update(|window, cx| window.dispatch_event(event, cx));
                        pause(30).await;
                    }
                    pause(300).await;
                } else {
                    match Keystroke::parse(step) {
                        Ok(key) => {
                            let _ = cx.update(|window, cx| window.dispatch_keystroke(key, cx));
                        }
                        Err(e) => eprintln!("tyde: TYDE_PROBE: {step}: {e}"),
                    }
                    pause(300).await;
                }
            }
        })
        .detach();
}
