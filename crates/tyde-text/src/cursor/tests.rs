use super::*;
use crate::{Indent, TrackedRange};
use std::time::Duration;

/// A buffer and a cursor from `text`, where `|` marks the head and `^` the
/// anchor (the head alone for a bare caret).
fn setup(text: &str) -> (Buffer, Cursor) {
    let head = text.find('|').expect("a caret");
    let anchor = text.find('^');
    let strip = |at: usize, other: Option<usize>| match other {
        Some(o) if o < at => at - 1,
        _ => at,
    };
    let (h, a) = (strip(head, anchor), anchor.map(|a| strip(a, Some(head))));
    let plain: String = text.chars().filter(|c| *c != '|' && *c != '^').collect();
    let mut buffer = Buffer::new(&plain);
    buffer.indent = Indent::spaces(2);
    let mut cursor = Cursor::new(&buffer);
    cursor.set_selection(&buffer, Selection::new(a.unwrap_or(h), h));
    (buffer, cursor)
}

/// The text with the cursor's markers put back.
fn show(buffer: &Buffer, cursor: &Cursor) -> String {
    let mut text = buffer.text();
    let sel = cursor.selection();
    let mut marks = vec![(sel.head, '|')];
    if !sel.is_empty() {
        marks.push((sel.anchor, '^'));
    }
    marks.sort_by_key(|m| std::cmp::Reverse(m.0));
    for (at, mark) in marks {
        text.insert(at, mark);
    }
    text
}

fn check(text: &str, f: impl FnOnce(&mut Buffer, &mut Cursor), expected: &str) {
    let (mut buffer, mut cursor) = setup(text);
    f(&mut buffer, &mut cursor);
    assert_eq!(show(&buffer, &cursor), expected, "from {text:?}");
}

// ----- typing and undo --------------------------------------------------------

#[test]
fn typing_is_one_undo_step_and_undo_restores_the_caret() {
    let (mut buf, mut cur) = setup("x|");
    for c in ["a", "b", "c"] {
        cur.insert(&mut buf, c);
    }
    assert_eq!(show(&buf, &cur), "xabc|");
    assert!(buf.is_dirty());
    assert!(cur.undo(&mut buf));
    assert_eq!(show(&buf, &cur), "x|");
    assert!(!buf.is_dirty());
    assert!(!cur.undo(&mut buf));
    assert!(cur.redo(&mut buf));
    assert_eq!(show(&buf, &cur), "xabc|");
}

#[test]
fn a_pause_ends_the_typing_step() {
    let (mut buf, mut cur) = setup("|");
    buf.set_group_interval(Duration::ZERO);
    cur.insert(&mut buf, "a");
    std::thread::sleep(Duration::from_millis(2));
    cur.insert(&mut buf, "b");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "a|");
}

#[test]
fn moving_the_caret_ends_the_typing_step() {
    let (mut buf, mut cur) = setup("|");
    cur.insert(&mut buf, "a");
    cur.insert(&mut buf, "b");
    cur.motion(&buf, Motion::Left, false);
    cur.insert(&mut buf, "x");
    assert_eq!(show(&buf, &cur), "ax|b");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "a|b");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "|");
}

#[test]
fn saving_ends_the_typing_step() {
    let (mut buf, mut cur) = setup("|");
    cur.insert(&mut buf, "a");
    buf.mark_saved();
    cur.insert(&mut buf, "b");
    assert!(buf.is_dirty());
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "a|");
    assert!(!buf.is_dirty());
}

#[test]
fn typing_over_a_selection_and_pasting_are_steps_of_their_own() {
    let (mut buf, mut cur) = setup("^abc| d");
    cur.insert(&mut buf, "x");
    cur.insert(&mut buf, "y");
    assert_eq!(show(&buf, &cur), "xy| d");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "x| d");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "^abc| d");
    let clip = Clip {
        text: "p\r\nq".into(),
        whole_line: false,
    };
    cur.paste(&mut buf, &clip);
    assert_eq!(show(&buf, &cur), "p\nq| d");
}

#[test]
fn backspaces_group_apart_from_typing() {
    let (mut buf, mut cur) = setup("abc|");
    cur.backspace(&mut buf);
    cur.backspace(&mut buf);
    assert_eq!(show(&buf, &cur), "a|");
    cur.insert(&mut buf, "z");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "a|");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "abc|");
}

#[test]
fn deletes_group_too() {
    let (mut buf, mut cur) = setup("|abc");
    cur.delete(&mut buf);
    cur.delete(&mut buf);
    assert_eq!(show(&buf, &cur), "|c");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "|abc");
}

#[test]
fn edits_at_the_ends_of_the_buffer() {
    check("|", |b, c| assert!(!c.backspace(b)), "|");
    check("|", |b, c| assert!(!c.delete(b)), "|");
    check("|ab", |b, c| assert!(!c.backspace(b)), "|ab");
    check("ab|", |b, c| assert!(!c.delete(b)), "ab|");
    check(
        "ab|",
        |b, c| {
            c.insert(b, "c");
        },
        "abc|",
    );
    check(
        "|ab",
        |b, c| {
            c.insert(b, "c");
        },
        "c|ab",
    );
}

// ----- graphemes and words ----------------------------------------------------

#[test]
fn backspace_and_delete_take_whole_graphemes() {
    check(
        "e\u{301}👨‍👩‍👧|",
        |b, c| {
            c.backspace(b);
        },
        "e\u{301}|",
    );
    check(
        "a|e\u{301}b",
        |b, c| {
            c.delete(b);
        },
        "a|b",
    );
    check("|🇫🇷x", |b, c| c.motion(b, Motion::Right, false), "🇫🇷|x");
}

#[test]
fn backspace_in_an_indentation_goes_back_to_the_last_stop() {
    check(
        "    |x",
        |b, c| {
            c.backspace(b);
        },
        "  |x",
    );
    check(
        "   |x",
        |b, c| {
            c.backspace(b);
        },
        "  |x",
    );
    check(
        "a   |",
        |b, c| {
            c.backspace(b);
        },
        "a  |",
    );
}

#[test]
fn word_deletion_stops_at_line_boundaries() {
    check(
        "a\n  foo bar|",
        |b, c| {
            c.delete_word_left(b);
        },
        "a\n  foo |",
    );
    check(
        "a\n|foo",
        |b, c| {
            c.delete_word_left(b);
        },
        "a|foo",
    );
    check(
        "foo|\nbar",
        |b, c| {
            c.delete_word_right(b);
        },
        "foo|bar",
    );
    check(
        "|foo bar",
        |b, c| {
            c.delete_word_right(b);
        },
        "| bar",
    );
}

// ----- motions ----------------------------------------------------------------

#[test]
fn left_and_right_collapse_a_selection_first() {
    check("a^bc|d", |b, c| c.motion(b, Motion::Left, false), "a|bcd");
    check("a|bc^d", |b, c| c.motion(b, Motion::Right, false), "abc|d");
    check("a^bc|d", |b, c| c.motion(b, Motion::Right, true), "a^bcd|");
}

#[test]
fn smart_home_toggles_between_the_text_and_the_line_start() {
    let (buf, mut cur) = setup("x\n  foo|");
    cur.motion(&buf, Motion::Home, false);
    assert_eq!(show(&buf, &cur), "x\n  |foo");
    cur.motion(&buf, Motion::Home, false);
    assert_eq!(show(&buf, &cur), "x\n|  foo");
    cur.motion(&buf, Motion::Home, false);
    assert_eq!(show(&buf, &cur), "x\n  |foo");
    cur.motion(&buf, Motion::End, true);
    assert_eq!(show(&buf, &cur), "x\n  ^foo|");
    cur.motion(&buf, Motion::LineStart, false);
    assert_eq!(show(&buf, &cur), "x\n|  foo");
}

#[test]
fn up_and_down_keep_the_goal_column() {
    let (buf, mut cur) = setup("abcdef|\nab\nabcdefgh");
    cur.motion(&buf, Motion::Down, false);
    assert_eq!(show(&buf, &cur), "abcdef\nab|\nabcdefgh");
    cur.motion(&buf, Motion::Down, false);
    assert_eq!(show(&buf, &cur), "abcdef\nab\nabcdef|gh");
    cur.motion(&buf, Motion::Down, false);
    assert_eq!(show(&buf, &cur), "abcdef\nab\nabcdefgh|");
    cur.motion(&buf, Motion::Up, false);
    cur.motion(&buf, Motion::Up, false);
    assert_eq!(show(&buf, &cur), "abcdef|\nab\nabcdefgh");
    cur.motion(&buf, Motion::Up, false);
    assert_eq!(show(&buf, &cur), "|abcdef\nab\nabcdefgh");
    // A horizontal motion forgets the goal.
    cur.motion(&buf, Motion::Right, false);
    cur.motion(&buf, Motion::Down, false);
    assert_eq!(show(&buf, &cur), "abcdef\na|b\nabcdefgh");
}

#[test]
fn vertical_motion_counts_display_columns() {
    // A tab is two columns wide here; `é` as e + combining accent is one.
    check(
        "\tx|\ne\u{301}bcd",
        |b, c| c.motion(b, Motion::Down, false),
        "\tx\ne\u{301}bc|d",
    );
}

#[test]
fn page_and_document_motions() {
    let text = "0|\n1\n2\n3\n4\n5";
    check(
        text,
        |b, c| c.motion(b, Motion::PageDown(3), false),
        "0\n1\n2\n3|\n4\n5",
    );
    check(
        text,
        |b, c| c.motion(b, Motion::PageDown(30), true),
        "0^\n1\n2\n3\n4\n5|",
    );
    check(
        "0\n1\n2|",
        |b, c| c.motion(b, Motion::PageUp(2), false),
        "0|\n1\n2",
    );
    check(
        "0\n1|\n2",
        |b, c| c.motion(b, Motion::DocEnd, false),
        "0\n1\n2|",
    );
    check(
        "0\n1|\n2",
        |b, c| c.motion(b, Motion::DocStart, true),
        "|0\n1^\n2",
    );
}

#[test]
fn word_motions() {
    let (buf, mut cur) = setup("|#set-page(x)\nnext");
    let mut stops = Vec::new();
    for _ in 0..6 {
        cur.motion(&buf, Motion::WordRight, false);
        stops.push(cur.head());
    }
    assert_eq!(stops, vec![1, 9, 10, 11, 12, 13]);
    cur.motion(&buf, Motion::WordRight, false);
    assert_eq!(cur.head(), 17);
    cur.motion(&buf, Motion::WordLeft, false);
    assert_eq!(cur.head(), 13);
    cur.motion(&buf, Motion::WordLeft, false);
    assert_eq!(cur.head(), 12);
}

// ----- selections -------------------------------------------------------------

#[test]
fn select_word_line_and_all() {
    check("foo b|ar baz", |b, c| c.select_word(b), "foo ^bar| baz");
    check("a\nb|b\nc", |b, c| c.select_line(b), "a\n^bb\n|c");
    check(
        "a\nb|b\nc",
        |b, c| {
            c.select_line(b);
            c.select_line(b);
        },
        "a\n^bb\nc|",
    );
    check("a\nb|", |b, c| c.select_all(b), "^a\nb|");
}

#[test]
fn double_click_then_drag_selects_by_words() {
    let (buf, mut cur) = setup("|one two three");
    let word = cur.select_word_at(&buf, 5);
    assert_eq!(word, 4..7);
    assert_eq!(show(&buf, &cur), "one ^two| three");
    cur.extend_by_word(&buf, word.clone(), 10);
    assert_eq!(show(&buf, &cur), "one ^two three|");
    cur.extend_by_word(&buf, word, 1);
    assert_eq!(show(&buf, &cur), "|one two^ three");
}

#[test]
fn triple_click_selects_the_line() {
    let (buf, mut cur) = setup("|ab\ncd\nef");
    cur.select_line_at(&buf, 4);
    assert_eq!(show(&buf, &cur), "ab\n^cd\n|ef");
}

// ----- line editing -----------------------------------------------------------

#[test]
fn newline_keeps_the_indentation() {
    check(
        "  foo|",
        |b, c| {
            c.newline(b);
        },
        "  foo\n  |",
    );
    check(
        "a   |b",
        |b, c| {
            c.newline(b);
        },
        "a\n|b",
    );
    check(
        "  |",
        |b, c| {
            c.newline(b);
        },
        "\n  |",
    );
    check(
        "    |x",
        |b, c| {
            c.newline(b);
        },
        "\n    |x",
    );
    check(
        "^ab|c",
        |b, c| {
            c.newline(b);
        },
        "\n|c",
    );
}

#[test]
fn newline_after_an_opening_bracket_indents() {
    check(
        "#let f() = {|}",
        |b, c| {
            c.newline(b);
        },
        "#let f() = {\n  |\n}",
    );
    check(
        "  #figure[|",
        |b, c| {
            c.newline(b);
        },
        "  #figure[\n    |",
    );
    check(
        "#f(|)",
        |b, c| {
            c.newline(b);
        },
        "#f(\n  |\n)",
    );
}

#[test]
fn tab_inserts_to_the_next_stop_or_indents_lines() {
    check(
        "|x",
        |b, c| {
            c.indent(b);
        },
        "  |x",
    );
    check(
        "a|",
        |b, c| {
            c.indent(b);
        },
        "a |",
    );
    check(
        "^ab\n\ncd|",
        |b, c| {
            c.indent(b);
        },
        "^  ab\n\n  cd|",
    );
    check(
        "a|b\ncd^",
        |b, c| {
            c.indent(b);
        },
        "  a|b\n  cd^",
    );
}

#[test]
fn shift_tab_outdents_one_level() {
    check(
        "^    ab\n  cd\nef|",
        |b, c| {
            c.outdent(b);
        },
        "^  ab\ncd\nef|",
    );
    check(
        "   x|",
        |b, c| {
            c.outdent(b);
        },
        " x|",
    );
    let (mut buf, mut cur) = setup("\t\tx|");
    buf.indent = Indent::tabs(4);
    cur.outdent(&mut buf);
    assert_eq!(show(&buf, &cur), "\tx|");
    check("x|", |b, c| assert!(!c.outdent(b)), "x|");
}

#[test]
fn indent_and_outdent_round_trip_through_undo() {
    let (mut buf, mut cur) = setup("^a\nb|");
    cur.indent(&mut buf);
    cur.indent(&mut buf);
    cur.outdent(&mut buf);
    assert_eq!(show(&buf, &cur), "^  a\n  b|");
    cur.undo(&mut buf);
    cur.undo(&mut buf);
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "^a\nb|");
    assert!(!buf.is_dirty());
}

#[test]
fn delete_line() {
    check(
        "a\nb|b\nc",
        |b, c| {
            c.delete_line(b);
        },
        "a\nc|",
    );
    check(
        "a\nbb\nccc|",
        |b, c| {
            c.delete_line(b);
        },
        "a\nbb|",
    );
    check(
        "ab|",
        |b, c| {
            c.delete_line(b);
        },
        "|",
    );
    check(
        "^a\nb|\nc",
        |b, c| {
            c.delete_line(b);
        },
        "c|",
    );
}

#[test]
fn duplicate_lines_and_selections() {
    check(
        "a|b\nc",
        |b, c| {
            c.duplicate(b);
        },
        "ab\na|b\nc",
    );
    check(
        "x\nab|",
        |b, c| {
            c.duplicate(b);
        },
        "x\nab\nab|",
    );
    check(
        "^ab| c",
        |b, c| {
            c.duplicate(b);
        },
        "ab^ab| c",
    );
}

#[test]
fn move_lines_up_and_down() {
    check(
        "a\nb|\nc",
        |b, c| {
            c.move_lines_up(b);
        },
        "b|\na\nc",
    );
    check(
        "a\nb|\nc",
        |b, c| {
            c.move_lines_down(b);
        },
        "a\nc\nb|",
    );
    check("a|\nb", |b, c| assert!(!c.move_lines_up(b)), "a|\nb");
    check("a\nb|", |b, c| assert!(!c.move_lines_down(b)), "a\nb|");
    // A selection of whole lines keeps covering them.
    check(
        "a\n^b\n|c",
        |b, c| {
            c.move_lines_up(b);
        },
        "^b\n|a\nc",
    );
    check(
        "^a\nb\n|c",
        |b, c| {
            c.move_lines_down(b);
        },
        "c\n^a\nb|",
    );
}

#[test]
fn toggle_comment() {
    check(
        "^  a\n\n    b|",
        |b, c| {
            c.toggle_comment(b);
        },
        "^  // a\n\n  //   b|",
    );
    check(
        "^  // a\n\n  //   b|",
        |b, c| {
            c.toggle_comment(b);
        },
        "^  a\n\n    b|",
    );
    check(
        "x|",
        |b, c| {
            c.toggle_comment(b);
        },
        "// x|",
    );
    check(
        "//x|",
        |b, c| {
            c.toggle_comment(b);
        },
        "x|",
    );
    check("  |", |b, c| assert!(!c.toggle_comment(b)), "  |");
}

#[test]
fn cut_copy_and_paste_whole_lines() {
    let (mut buf, mut cur) = setup("a\nb|\nc");
    let clip = cur.cut(&mut buf);
    assert_eq!(
        clip,
        Clip {
            text: "b\n".into(),
            whole_line: true
        }
    );
    assert_eq!(show(&buf, &cur), "a\nc|");
    cur.paste(&mut buf, &clip);
    assert_eq!(show(&buf, &cur), "a\nb\nc|");
    let (buf, mut cur) = setup("last|");
    assert_eq!(cur.copy(&buf).text, "last\n");
    let (buf, mut cur) = setup("a^bc|d");
    assert_eq!(
        cur.copy(&buf),
        Clip {
            text: "bc".into(),
            whole_line: false
        }
    );
}

#[test]
fn replace_applies_a_completion() {
    let (mut buf, mut cur) = setup("#fig|");
    cur.replace(&mut buf, 1..4, "figure[]");
    assert_eq!(show(&buf, &cur), "#figure[]|");
    cur.undo(&mut buf);
    assert_eq!(show(&buf, &cur), "#fig|");
}

#[test]
fn crlf_files_keep_their_endings_through_editing() {
    let mut buf = Buffer::new("a\r\nb\r\n");
    let mut cur = Cursor::new(&buf);
    cur.set_caret(&buf, 3);
    cur.newline(&mut buf);
    cur.insert(&mut buf, "c");
    assert_eq!(buf.text(), "a\nb\nc\n");
    assert_eq!(buf.file_text(), "a\r\nb\r\nc\r\n");
}

#[test]
fn many_edits_undo_back_to_the_original() {
    let original = "= Title\n\n#let f(x) = {\n  x\n}\nThé café 👨‍👩‍👧 ok\n";
    let mut buf = Buffer::new(original);
    let mut cur = Cursor::new(&buf);
    buf.set_group_interval(Duration::ZERO);
    let ops: Vec<fn(&mut Cursor, &mut Buffer)> = vec![
        |c, b| c.motion(b, Motion::DocEnd, false),
        |c, b| c.motion(b, Motion::Up, false),
        |c, b| {
            c.backspace(b);
        },
        |c, b| {
            c.insert(b, "ü");
        },
        |c, b| {
            c.newline(b);
        },
        |c, b| {
            c.duplicate(b);
        },
        |c, b| {
            c.move_lines_up(b);
        },
        |c, b| {
            c.toggle_comment(b);
        },
        |c, b| c.select_all(b),
        |c, b| {
            c.indent(b);
        },
        |c, b| {
            c.delete_line(b);
        },
    ];
    let mut texts = vec![buf.text()];
    for op in &ops {
        let before = buf.revision();
        op(&mut cur, &mut buf);
        if buf.revision() != before {
            texts.push(buf.text());
        }
    }
    assert!(texts.len() > 5);
    while cur.undo(&mut buf) {
        texts.pop();
        assert_eq!(&buf.text(), texts.last().unwrap());
    }
    assert_eq!(buf.text(), original);
    assert!(!buf.is_dirty());
}

// ----- shared buffers and windows ---------------------------------------------

#[test]
fn a_second_view_follows_the_first_ones_edits() {
    let mut buf = Buffer::new("alpha beta");
    let mut a = Cursor::new(&buf);
    let mut b = Cursor::new(&buf);
    b.set_caret(&buf, 8);
    a.set_caret(&buf, 0);
    a.insert(&mut buf, "> ");
    b.sync(&buf);
    assert_eq!(b.head(), 10);
    assert_eq!(buf.slice(b.head()..buf.len()), "ta");
    // B's undo takes back A's step, the newest; A catches up.
    b.undo(&mut buf);
    a.sync(&buf);
    assert_eq!(buf.text(), "alpha beta");
    assert_eq!(a.head(), 0);
}

/// "head\n" then the window over "= Block\nbody text", then "\ntail".
fn windowed() -> (Buffer, Cursor) {
    let mut buf = Buffer::new("head\n= Block\nbody text\ntail");
    buf.indent = Indent::spaces(2);
    let cur = Cursor::with_window(&buf, 5..22);
    (buf, cur)
}

#[test]
fn a_window_bounds_motions() {
    let (buf, mut cur) = windowed();
    assert_eq!(cur.head(), 5);
    cur.motion(&buf, Motion::Left, false);
    assert_eq!(cur.head(), 5);
    cur.motion(&buf, Motion::Up, false);
    assert_eq!(cur.head(), 5);
    cur.motion(&buf, Motion::DocEnd, false);
    assert_eq!(cur.head(), 22);
    cur.motion(&buf, Motion::Right, false);
    cur.motion(&buf, Motion::Down, false);
    cur.motion(&buf, Motion::WordRight, false);
    assert_eq!(cur.head(), 22);
    cur.select_all(&buf);
    assert_eq!(cur.selection().range(), 5..22);
    cur.set_caret(&buf, 0);
    assert_eq!(cur.head(), 5);
    cur.set_caret(&buf, 100);
    assert_eq!(cur.head(), 22);
}

#[test]
fn a_window_bounds_edits_and_grows_with_typing() {
    let (mut buf, mut cur) = windowed();
    assert!(!cur.backspace(&mut buf));
    cur.motion(&buf, Motion::DocEnd, false);
    assert!(!cur.delete(&mut buf));
    cur.insert(&mut buf, "!");
    assert_eq!(cur.window(), Some(5..23));
    cur.motion(&buf, Motion::DocStart, false);
    cur.insert(&mut buf, "=");
    assert_eq!(cur.window(), Some(5..24));
    assert_eq!(buf.text(), "head\n== Block\nbody text!\ntail");
    // Delete word and select all stay inside.
    cur.motion(&buf, Motion::DocStart, false);
    assert!(!cur.delete_word_left(&mut buf));
    cur.select_all(&buf);
    cur.insert(&mut buf, "x");
    assert_eq!(buf.text(), "head\nx\ntail");
    assert_eq!(cur.window(), Some(5..6));
    cur.undo(&mut buf);
    assert_eq!(buf.text(), "head\n== Block\nbody text!\ntail");
    assert_eq!(cur.window(), Some(5..24));
    assert_eq!(cur.selection().range(), 5..24);
}

#[test]
fn line_commands_stay_inside_a_window() {
    let (mut buf, mut cur) = windowed();
    // The first line cannot move up out of the window, nor the last down.
    assert!(!cur.move_lines_up(&mut buf));
    cur.motion(&buf, Motion::DocEnd, false);
    assert!(!cur.move_lines_down(&mut buf));
    cur.move_lines_up(&mut buf);
    assert_eq!(buf.text(), "head\nbody text\n= Block\ntail");
    cur.select_all(&buf);
    cur.toggle_comment(&mut buf);
    assert_eq!(buf.text(), "head\n// body text\n// = Block\ntail");
    cur.motion(&buf, Motion::DocEnd, false);
    cur.delete_line(&mut buf);
    assert_eq!(buf.text(), "head\n// body text\ntail");
    assert_eq!(cur.window(), Some(5..17));
    cur.duplicate(&mut buf);
    assert_eq!(buf.text(), "head\n// body text\n// body text\ntail");
    assert_eq!(cur.window(), Some(5..30));
}

#[test]
fn a_window_follows_edits_from_another_view() {
    let (mut buf, mut cur) = windowed();
    let mut other = Cursor::new(&buf);
    other.insert(&mut buf, "new ");
    other.set_caret(&buf, buf.len());
    other.insert(&mut buf, " end");
    cur.sync(&buf);
    assert_eq!(cur.window(), Some(9..26));
    assert_eq!(buf.slice(9..26), "= Block\nbody text");
    assert_eq!(cur.head(), 9);
}

#[test]
fn a_tracked_range_follows_the_text() {
    let mut buf = Buffer::new("aaa\nblock\nccc");
    let mut range = TrackedRange::new(&buf, 4..9);
    buf.edit(0..0, "xx");
    buf.edit(11..11, "!");
    buf.edit(13..16, "");
    assert!(range.update(&buf));
    assert_eq!(buf.slice(range.range()), "block!");
}
