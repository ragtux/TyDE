//! "Go to anything" (Ctrl+P), the part without gpui: what can be gone to, and how a query ranks
//! it.
//!
//! The candidates are the Typst files of the folder, the headings of the project's files as the
//! Document tab has read them, and the project's components. A query matches a candidate when
//! its characters appear in the candidate's label in order, case ignored (a subsequence, as in
//! most editors' file finders); the path is searched too, so `ch2` finds `chapters/02-line.typ`.
//! Matches are ranked by how tightly the characters sit: runs of consecutive characters and
//! characters at the start of a word count most, a match in the label beats one only in the
//! path, and a shorter label wins a tie.

use std::path::{Path, PathBuf};

/// What a candidate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    /// A heading of this level, from 1.
    Heading(usize),
    Component,
}

impl Kind {
    /// The short tag shown beside it, as the trees show kinds.
    pub fn tag(self) -> String {
        match self {
            Kind::File => "typ".into(),
            Kind::Heading(level) => format!("H{level}"),
            Kind::Component => "fn".into(),
        }
    }
}

/// Something "Go to anything" can open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub kind: Kind,
    /// What is matched first and shown: a file's name, a heading's text, a component's name.
    pub label: String,
    /// The file it is in, relative to the folder: shown muted, and matched too.
    pub detail: String,
    pub path: PathBuf,
    /// Where in the file to put the caret.
    pub offset: usize,
}

/// The candidates' indices that match `query`, best first, at most `limit`. An empty query
/// keeps the given order.
pub fn rank(query: &str, candidates: &[Candidate], limit: usize) -> Vec<usize> {
    let query: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if query.is_empty() {
        return (0..candidates.len().min(limit)).collect();
    }
    let mut scored: Vec<(i64, usize)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let in_label = score(&query, &c.label).map(|s| s + 1000);
            let in_path = score(&query, &format!("{} {}", c.detail, c.label));
            let best = in_label.max(in_path)?;
            Some((best - c.label.chars().count() as i64, i))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(limit).map(|(_, i)| i).collect()
}

/// How well `query` (lower case, no spaces) matches `text` as a subsequence; `None` when it
/// does not. Each matched character scores, more after the previous one matched or at the
/// start of a word.
pub fn score(query: &[char], text: &str) -> Option<i64> {
    let chars: Vec<char> = text.chars().collect();
    let mut total = 0;
    let mut at = 0;
    let mut previous: Option<usize> = None;
    for &q in query {
        let found = (at..chars.len()).find(|&i| chars[i].to_lowercase().eq(std::iter::once(q)))?;
        let word_start = found == 0 || !chars[found - 1].is_alphanumeric();
        total += 10;
        if previous == Some(found.wrapping_sub(1)) {
            total += 15;
        }
        if word_start {
            total += 20;
        }
        previous = Some(found);
        at = found + 1;
    }
    Some(total)
}

/// The Typst files under `folder`, at most `limit`, as candidates: hidden folders and build
/// output left out, as in the Files tab.
pub fn files(folder: &Path, limit: usize) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut stack = vec![(folder.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        for entry in crate::session::read_dir(&dir) {
            if out.len() >= limit {
                return out;
            }
            if entry.is_dir {
                if depth < 8 {
                    stack.push((entry.path, depth + 1));
                }
            } else if crate::session::is_typst(&entry.path) {
                out.push(Candidate {
                    kind: Kind::File,
                    label: entry.name.clone(),
                    detail: relative(folder, &entry.path),
                    path: entry.path,
                    offset: 0,
                });
            }
        }
    }
    out
}

/// `path` relative to `folder` when it is inside, as text.
pub fn relative(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(kind: Kind, label: &str, detail: &str) -> Candidate {
        Candidate {
            kind,
            label: label.into(),
            detail: detail.into(),
            path: PathBuf::from(detail),
            offset: 0,
        }
    }

    #[test]
    fn a_query_matches_as_a_subsequence_ignoring_case() {
        let q: Vec<char> = "mrg".chars().collect();
        assert!(score(&q, "Margins and the text block").is_some());
        assert!(score(&q, "Paper and proportion").is_none());
    }

    #[test]
    fn tight_matches_and_labels_come_first() {
        let list = vec![
            c(
                Kind::Heading(2),
                "Margins and the text block",
                "chapters/01-paper.typ",
            ),
            c(Kind::File, "02-line.typ", "chapters/02-line.typ"),
            c(Kind::Component, "margin-note", "components/margin-note.typ"),
            c(
                Kind::Heading(1),
                "Paper and proportion",
                "chapters/01-paper.typ",
            ),
        ];
        let found = rank("margin", &list, 10);
        assert_eq!(found.len(), 2);
        // The shorter label with the same tight match first.
        assert_eq!(found[0], 2);
        // The path is searched too.
        assert_eq!(rank("ch02", &list, 10), vec![1]);
        // Empty: everything, in order, up to the limit.
        assert_eq!(rank(" ", &list, 3), vec![0, 1, 2]);
        assert!(rank("zzz", &list, 10).is_empty());
    }

    #[test]
    fn kinds_have_the_trees_tags() {
        assert_eq!(Kind::Heading(2).tag(), "H2");
        assert_eq!(Kind::File.tag(), "typ");
        assert_eq!(Kind::Component.tag(), "fn");
    }
}
