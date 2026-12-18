//! Finds text on the screen and in the scrollback.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

/// Matches counted before giving up on an exact number.
const MAX_MATCHES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seek {
    /// The match already selected if it still fits, otherwise an older one.
    Stay,
    Older,
    Newer,
}

/// A search. Capital letters in the text make it case-sensitive.
pub struct Search {
    text: String,
    regex: Option<RegexSearch>,
    status: String,
}

impl Search {
    pub fn new(text: &str) -> Self {
        let mut pattern = String::new();
        for c in text.chars() {
            if c.is_ascii_punctuation() {
                pattern.push('\\');
            }
            pattern.push(c);
        }
        let regex = if text.is_empty() { None } else { RegexSearch::new(&pattern).ok() };
        Self { text: text.to_owned(), regex, status: String::new() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Such as `3 of 12`.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Selects a match and scrolls to it. The selection marks the current match,
    /// so it stays correct while more output arrives.
    pub fn seek<T: EventListener>(&mut self, term: &mut Term<T>, seek: Seek) {
        self.status.clear();
        let Some(regex) = &mut self.regex else { return };
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let matches: Vec<Match> =
            RegexIter::new(start, end, Direction::Right, term, regex).take(MAX_MATCHES).collect();
        if matches.is_empty() {
            self.status = "No matches".into();
            term.selection = None;
            return;
        }
        let current = term.selection.as_ref().and_then(|s| s.to_range(term)).map(|r| r.start);
        let last = matches.len() - 1;
        let index = match current {
            None => last,
            Some(at) => match seek {
                Seek::Stay => matches.iter().rposition(|m| *m.start() <= at).unwrap_or(last),
                Seek::Older => matches.iter().rposition(|m| *m.start() < at).unwrap_or(last),
                Seek::Newer => matches.iter().position(|m| *m.start() > at).unwrap_or(0),
            },
        };
        let found = &matches[index];
        let mut selection = Selection::new(SelectionType::Simple, *found.start(), Side::Left);
        selection.update(*found.end(), Side::Right);
        term.selection = Some(selection);
        term.scroll_to_point(*found.start());
        let more = if matches.len() == MAX_MATCHES { "+" } else { "" };
        self.status = format!("{} of {}{more}", index + 1, matches.len());
    }

    /// The matches on the visible part of the screen.
    pub fn visible<T>(&mut self, term: &Term<T>) -> Vec<Match> {
        let Some(regex) = &mut self.regex else { return Vec::new() };
        let top = -(term.grid().display_offset() as i32);
        let start = Point::new(Line(top), Column(0));
        let end = Point::new(Line(top + term.screen_lines() as i32 - 1), term.last_column());
        RegexIter::new(start, end, Direction::Right, term, regex).take(MAX_MATCHES).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Size;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    fn term(output: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &Size { cols: 30, rows: 4 }, VoidListener);
        feed(&mut term, output);
        term
    }

    fn feed(term: &mut Term<VoidListener>, output: &str) {
        let mut parser: Processor = Processor::new();
        parser.advance(term, output.as_bytes());
    }

    #[test]
    fn steps_through_the_scrollback() {
        let mut term = term("Error one\r\nfine\r\nerror two\r\n\r\n\r\n\r\n\r\nerror three\r\n");
        let mut search = Search::new("error");
        let mut go = |term: &mut _, seek| {
            search.seek(term, seek);
            search.status().to_owned()
        };
        assert_eq!(go(&mut term, Seek::Stay), "3 of 3", "starts with the newest");
        assert_eq!(go(&mut term, Seek::Older), "2 of 3");
        assert!(term.grid().display_offset() > 0, "scrolls to it");
        // Output moves everything up; the place is kept.
        feed(&mut term, "\x1b[4;1H\r\n\r\nerror four\r\n");
        assert_eq!(go(&mut term, Seek::Older), "1 of 4");
        assert_eq!(go(&mut term, Seek::Older), "4 of 4", "goes round");
        assert_eq!(go(&mut term, Seek::Newer), "1 of 4");
        assert_eq!(term.selection_to_string().as_deref(), Some("Error"));
    }

    #[test]
    fn text_is_literal() {
        let mut term = term("a.b axb [x] C:\\dir\r\n50% 日本語");
        for (text, status) in [
            ("a.b", "1 of 1"),
            ("[x]", "1 of 1"),
            ("C:\\d", "1 of 1"),
            ("B ", "No matches"),
            ("b ", "2 of 2"),
            ("本", "1 of 1"),
            ("", ""),
        ] {
            term.selection = None;
            let mut search = Search::new(text);
            search.seek(&mut term, Seek::Stay);
            assert_eq!(search.status(), status, "{text}");
        }
        assert_eq!(Search::new("x").visible(&term).len(), 2);
    }
}
