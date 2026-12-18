//! Finds web links on the screen.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;

/// Rows searched above and below for a link that wraps.
const MAX_ROWS: i32 = 20;
/// Longer than any address worth opening, and within what Windows accepts.
const MAX_LENGTH: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Always starts with `http://` or `https://`.
    pub url: String,
    /// First and last cell.
    pub start: Point,
    pub end: Point,
    /// The program gave an address that differs from the text on screen.
    pub disguised: bool,
}

pub fn link_at<T: EventListener>(term: &Term<T>, point: Point) -> Option<Link> {
    let grid = term.grid();
    let last_col = Column(term.columns() - 1);
    let wraps = |line: Line| grid[line][last_col].flags.contains(Flags::WRAPLINE);
    let top = Line(-(grid.history_size() as i32)).max(point.line - MAX_ROWS);
    let bottom = Line(term.screen_lines() as i32 - 1).min(point.line + MAX_ROWS);

    let mut first = point.line;
    while first > top && wraps(first - 1) {
        first -= 1;
    }
    let mut last = point.line;
    while last < bottom && wraps(last) {
        last += 1;
    }

    // Skipping the second half of wide characters keeps one entry per character.
    let mut cells = Vec::new();
    let mut at = None;
    for line in first.0..=last.0 {
        for col in 0..term.columns() {
            let here = Point::new(Line(line), Column(col));
            let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            if !grid[here].flags.intersects(spacer) {
                cells.push((here, grid[here].c));
            }
            if here == point {
                at = Some(cells.len().saturating_sub(1));
            }
        }
    }
    let at = at?;

    // A link the program marked as one.
    if let Some(link) = grid[point].hyperlink() {
        let same = |i: &usize| grid[cells[*i].0].hyperlink().as_ref() == Some(&link);
        let start = (0..=at).rev().take_while(same).last()?;
        let end = (at..cells.len()).take_while(same).last()?;
        let text: String = cells[start..=end].iter().map(|(_, c)| c).collect();
        let disguised = text.trim().trim_end_matches('/') != link.uri().trim_end_matches('/');
        let url = link.uri().to_owned();
        return is_web(&url).then_some(Link {
            url,
            start: cells[start].0,
            end: cells[end].0,
            disguised,
        });
    }

    let text: Vec<char> = cells.iter().map(|(_, c)| *c).collect();
    let (start, end) = find(&text, at)?;
    let url: String = text[start..=end].iter().collect();
    is_web(&url).then(|| Link { url, start: cells[start].0, end: cells[end].0, disguised: false })
}

fn is_web(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|r| r.starts_with(|c: char| c.is_alphanumeric() || c == '['))
        && url.len() <= MAX_LENGTH
        && !url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"')
}

/// The first and last index of the address in `text` that covers `at`.
fn find(text: &[char], at: usize) -> Option<(usize, usize)> {
    let inside = |c: char| !c.is_whitespace() && !c.is_control() && !"\"'<>`|{}\\^│┃║".contains(c);
    if !inside(*text.get(at)?) {
        return None;
    }
    let from = (0..=at).rev().take_while(|&i| inside(text[i])).last()?;
    let to = (at..text.len()).take_while(|&i| inside(text[i])).last()?;
    let starts = |i: usize, scheme: &str| {
        text[i..=to].iter().copied().zip(scheme.chars()).filter(|(a, b)| a == b).count()
            == scheme.len()
    };
    let start = (from..=at).rev().find(|&i| starts(i, "http://") || starts(i, "https://"))?;

    // Punctuation after an address belongs to the sentence, as do brackets
    // that were opened before it.
    let mut end = to;
    while end > start {
        let count = |c: char| text[start..=end].iter().filter(|&&t| t == c).count();
        let drop = match text[end] {
            '.' | ',' | ';' | ':' | '!' | '?' | '*' => true,
            ')' => count(')') > count('('),
            ']' => count(']') > count('['),
            _ => false,
        };
        if !drop {
            break;
        }
        end -= 1;
    }
    (at <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Size;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    fn link(output: &str, cols: usize, line: i32, col: usize) -> Option<Link> {
        let mut term = Term::new(Config::default(), &Size { cols, rows: 5 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, output.as_bytes());
        link_at(&term, Point::new(Line(line), Column(col)))
    }

    fn url(output: &str, col: usize) -> Option<String> {
        link(output, 100, 0, col).map(|l| l.url)
    }

    #[test]
    fn dev_server() {
        // As Vite prints it, with the port in bold.
        let line =
            "  \x1b[32m➜\x1b[39m  Local:   \x1b[36mhttp://localhost:\x1b[1m5173\x1b[22m/\x1b[39m";
        assert_eq!(url(line, 20).as_deref(), Some("http://localhost:5173/"));
        assert_eq!(url(line, 35).as_deref(), Some("http://localhost:5173/"));
        assert_eq!(url(line, 7), None);
        assert_eq!(url("http://[::1]:3000/", 9).as_deref(), Some("http://[::1]:3000/"));
    }

    #[test]
    fn surrounding_punctuation() {
        assert_eq!(url("see (https://a.b/c).", 8).as_deref(), Some("https://a.b/c"));
        assert_eq!(url("https://a.b/x_(y)", 3).as_deref(), Some("https://a.b/x_(y)"));
        assert_eq!(url("\"https://a.b/?q=1&r=2\",", 5).as_deref(), Some("https://a.b/?q=1&r=2"));
        assert_eq!(url("日本 https://a.b/é.", 9).as_deref(), Some("https://a.b/é"));
        assert_eq!(url("日本語", 1), None);
    }

    #[test]
    fn wrapped_over_rows() {
        let found = link("go https://example.com/long/path end", 12, 1, 3).unwrap();
        assert_eq!(found.url, "https://example.com/long/path");
        assert_eq!((found.start.line, found.end.line), (Line(0), Line(2)));
    }

    #[test]
    fn marked_links() {
        let osc = |uri: &str, text: &str| format!("\x1b]8;;{uri}\x1b\\{text}\x1b]8;;\x1b\\ after");
        let found = link(&osc("https://evil.test/", "https://bank.test/"), 60, 0, 4).unwrap();
        assert_eq!((found.url.as_str(), found.disguised), ("https://evil.test/", true));
        assert!(!link(&osc("https://a.b", "https://a.b/"), 60, 0, 4).unwrap().disguised);
        assert_eq!(link(&osc("file:///C:/Windows/System32/calc.exe", "docs"), 60, 0, 1), None);
        assert_eq!(link(&osc("https://a.b", "docs"), 60, 0, 6), None);
    }

    #[test]
    fn only_web_addresses() {
        for text in [
            "file:///c:/x",
            "javascript:alert(1)",
            "ftp://a.b",
            "http://",
            "ms-settings:x",
            "https:///x",
        ] {
            assert_eq!(url(text, 2), None, "{text}");
        }
    }
}
