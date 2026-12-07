//! `TYDE_PROBE`: input sent to the window once it is up, for screenshots and checks on
//! a machine where no input can be scripted (Wayland). Borrowed from weep's `WEEP_KEYS`.
//!
//! Steps are separated by commas. A keystroke is in gpui's spelling (`ctrl-1`,
//! `ctrl-alt-b`). Mouse steps take window coordinates in logical pixels, split by `;`:
//! `click:x;y`, and `drag:x1;y1;x2;y2`, which presses, moves in steps and releases.
//! `wait:ms` pauses; every other step waits 300 ms after itself. `quit` ends the app.

use gpui::{
    point, px, App, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Window,
};
use std::time::Duration;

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
    let press = |x: f32, y: f32| {
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers,
            click_count: 1,
            first_mouse: false,
        })
    };
    let release = |x: f32, y: f32| {
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers,
            click_count: 1,
        })
    };
    Some(match (kind, n.len()) {
        ("click", 2) => vec![
            hover(n[0], n[1], None),
            press(n[0], n[1]),
            release(n[0], n[1]),
        ],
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

pub fn run(window: &mut Window, cx: &mut App) {
    let Ok(steps) = std::env::var("TYDE_PROBE") else {
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let executor = cx.background_executor().clone();
            let pause = |ms| executor.timer(Duration::from_millis(ms));
            pause(1500).await;
            for step in steps.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(ms) = step.strip_prefix("wait:") {
                    pause(ms.parse().unwrap_or(500)).await;
                } else if step == "quit" {
                    let _ = cx.update(|_, cx| cx.quit());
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
