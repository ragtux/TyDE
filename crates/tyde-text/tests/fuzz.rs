//! Deterministic random edits through the cursor and the buffer, checked against invariants:
//! selections stay on character boundaries (and inside a window), undoing everything gives
//! back the original text (and file bytes), clean, and redoing everything gives back the final one; a wrap map
//! kept in step by edits (with windowed syncs between) matches one computed afresh.
//!
//! A trimmed form of a 40,000-run fuzz from a review; a few hundred seeds keep it fast.

use std::time::Duration;
use tyde_text::*;

/// A small linear congruential generator: the same runs on every machine.
struct Rng(u64);

impl Rng {
    fn n(&mut self, m: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % m.max(1)
    }

    fn piece(&mut self) -> &'static str {
        PIECES[self.n(PIECES.len())]
    }
}

const PIECES: &[&str] = &[
    "a",
    "b",
    " ",
    "\n",
    "\t",
    "é",
    "e\u{301}",
    "漢",
    "👨‍👩‍👧",
    "{",
    "}",
    "(",
    "//",
    "-",
    "  ",
    "\r\n",
    "x y",
];

const MOTIONS: [Motion; 13] = [
    Motion::Left,
    Motion::Right,
    Motion::WordLeft,
    Motion::WordRight,
    Motion::Up,
    Motion::Down,
    Motion::PageUp(3),
    Motion::PageDown(3),
    Motion::Home,
    Motion::LineStart,
    Motion::End,
    Motion::DocStart,
    Motion::DocEnd,
];

fn run(seed: u64, windowed: bool) {
    let mut r = Rng(seed);
    let mut text = String::new();
    for _ in 0..r.n(30) {
        text.push_str(r.piece());
    }
    let mut buf = Buffer::new(&text);
    buf.set_group_interval(Duration::from_secs(if seed.is_multiple_of(2) {
        0
    } else {
        3600
    }));
    let original = buf.text();
    // Mixed line endings included: the file's bytes come back as they were.
    assert_eq!(buf.file_text(), text, "seed {seed}");
    let mut cur = Cursor::new(&buf);
    let mut other = Cursor::new(&buf);
    if windowed && !buf.is_empty() {
        let a = buf.clamp(r.n(buf.len() + 1));
        let b = buf.clamp(r.n(buf.len() + 1));
        cur.set_window(&buf, Some(a.min(b)..a.max(b)));
    }
    for step in 0..60 {
        let k = r.n(30);
        let ctx = format!(
            "seed {seed} windowed {windowed} step {step} op {k} text {:?} sel {:?} win {:?}",
            buf.text(),
            cur.selection(),
            cur.window()
        );
        match k {
            0 => {
                cur.insert(&mut buf, r.piece());
            }
            1 => {
                cur.backspace(&mut buf);
            }
            2 => {
                cur.delete(&mut buf);
            }
            3 => {
                cur.newline(&mut buf);
            }
            4 => {
                cur.indent(&mut buf);
            }
            5 => {
                cur.outdent(&mut buf);
            }
            6 => {
                cur.toggle_comment(&mut buf);
            }
            7 => {
                cur.delete_line(&mut buf);
            }
            8 => {
                cur.duplicate(&mut buf);
            }
            9 => {
                cur.move_lines_up(&mut buf);
            }
            10 => {
                cur.move_lines_down(&mut buf);
            }
            11 => {
                let c = cur.cut(&mut buf);
                cur.paste(&mut buf, &c);
            }
            12 => {
                let c = cur.copy(&buf);
                cur.paste(&mut buf, &c);
            }
            13 => {
                cur.delete_word_left(&mut buf);
            }
            14 => {
                cur.delete_word_right(&mut buf);
            }
            15 => {
                let o = r.n(buf.len() + 3);
                cur.set_caret(&buf, o);
            }
            16 => {
                let o = r.n(buf.len() + 3);
                cur.extend_to(&buf, o);
            }
            17 => {
                let m = MOTIONS[r.n(MOTIONS.len())];
                let extend = r.n(2) == 0;
                cur.motion(&buf, m, extend);
            }
            18 => {
                cur.select_line(&buf);
            }
            19 => {
                let o = r.n(buf.len() + 1);
                cur.select_word_at(&buf, o);
            }
            20 => {
                cur.undo(&mut buf);
            }
            21 => {
                cur.redo(&mut buf);
            }
            22 => {
                other.insert(&mut buf, r.piece());
            }
            23 => {
                let o = r.n(buf.len() + 1);
                other.set_caret(&buf, o);
                other.backspace(&mut buf);
            }
            24 => {
                let o = r.n(buf.len() + 1);
                other.set_caret(&buf, o);
                other.select_line(&buf);
                other.delete_line(&mut buf);
            }
            25 => {
                let c = Clip {
                    text: r.piece().to_string() + "\n",
                    whole_line: true,
                };
                cur.paste(&mut buf, &c);
            }
            26 => {
                cur.select_all(&buf);
            }
            27 => {
                let o = r.n(buf.len() + 1);
                let w = cur.select_word_at(&buf, o);
                let p = r.n(buf.len() + 1);
                cur.extend_by_word(&buf, w, p);
            }
            28 => {
                let mut t = buf.text();
                let a = buf.clamp(r.n(t.len() + 1));
                t.insert_str(a, r.piece());
                buf.set_text(&normalise_line_endings(&t));
            }
            _ => {
                let o = r.n(buf.len() + 1);
                let e = buf.clamp(o);
                let s = buf.clamp(r.n(e + 1));
                cur.replace(&mut buf, s..e, "zz");
            }
        }
        cur.sync(&buf);
        let s = cur.selection();
        let t = buf.text();
        assert!(
            s.anchor <= t.len()
                && s.head <= t.len()
                && t.is_char_boundary(s.anchor)
                && t.is_char_boundary(s.head),
            "selection off a boundary: {ctx}"
        );
        if let Some(w) = cur.window() {
            assert!(
                s.start() >= w.start && s.end() <= w.end,
                "selection outside the window: {ctx}"
            );
        }
    }
    while buf.redo().is_some() {}
    let last = buf.text();
    while buf.undo().is_some() {}
    assert_eq!(buf.text(), original, "undo all, seed {seed}");
    assert_eq!(
        buf.file_text(),
        text,
        "file bytes after undo all, seed {seed}"
    );
    assert!(!buf.is_dirty(), "dirty after undoing all, seed {seed}");
    while buf.redo().is_some() {}
    assert_eq!(buf.text(), last, "redo all, seed {seed}");
}

#[test]
fn random_cursor_edits_keep_selections_and_undo_sound() {
    for seed in 0..400 {
        run(seed, false);
        run(seed, true);
    }
}

fn rows(map: &WrapMap) -> Vec<usize> {
    map.lines().map(|l| map.rows_of(l)).collect()
}

#[test]
fn a_wrap_map_kept_in_step_matches_a_fresh_one() {
    const WRAP_PIECES: &[&str] = &["a", "bb ", " ", "\n", "\t", "é", "漢字", "word ", "\n\n"];
    for seed in 0..400u64 {
        let mut r = Rng(seed);
        let mut buf = Buffer::new("");
        let mut map = WrapMap::new();
        for _ in 0..30 {
            for _ in 0..r.n(3) {
                let a = buf.clamp(r.n(buf.len() + 1));
                let b = buf.clamp(r.n(buf.len() + 1));
                let t = if r.n(3) == 0 {
                    String::new()
                } else {
                    WRAP_PIECES[r.n(WRAP_PIECES.len())].repeat(1 + r.n(4))
                };
                buf.edit(a.min(b)..a.max(b), &t);
                if r.n(5) == 0 {
                    buf.undo();
                }
            }
            // Now and then a window (Flow's open block), from the start or not.
            let bounds = if r.n(4) == 0 {
                let a = if r.n(2) == 0 {
                    0
                } else {
                    buf.clamp(r.n(buf.len() + 1))
                };
                a..buf.clamp(a + r.n(buf.len() + 1 - a))
            } else {
                0..buf.len()
            };
            map.sync(&buf, bounds.clone(), 6, 4);
            let mut fresh = WrapMap::new();
            fresh.sync(&buf, bounds.clone(), 6, 4);
            assert_eq!(
                rows(&map),
                rows(&fresh),
                "seed {seed} bounds {bounds:?} {:?}",
                buf.text()
            );
            assert_eq!(map.lines(), fresh.lines());
        }
    }
}
