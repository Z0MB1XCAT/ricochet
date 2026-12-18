//! One terminal session: the screen, plus knowledge of where the prompt is and
//! what has been typed at it.

#![forbid(unsafe_code)]

mod links;
mod marks;
mod search;

pub use alacritty_terminal as alacritty;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor};

pub use links::{Link, link_at};
use marks::{Mark, Scanner};
pub use search::{Search, Seek};

/// How long after a key such as Up or Tab the screen is trusted to have caught up.
const SETTLE: Duration = Duration::from_millis(30);
/// CMD accepts at most this many characters.
const MAX_LINE: usize = 8191;

#[derive(Debug, Clone, Copy)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKind {
    Block,
    Bar,
    Underline,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// The prompt currently waiting for input.
struct Prompt {
    /// Text on the prompt's last row, left of the input.
    prefix: String,
    /// Exactly what was typed, or `None` once a key we cannot model was used.
    typed: Option<String>,
    last_key: Instant,
}

pub struct Session<L: EventListener> {
    scrollback: usize,
    term: Term<L>,
    parser: Processor,
    scanner: Scanner,
    prompt: Option<Prompt>,
    cwd: Option<PathBuf>,
    last_exit: Option<i32>,
}

impl<L: EventListener> Session<L> {
    pub fn new(size: Size, scrollback: usize, listener: L) -> Self {
        // Programs may set the clipboard but not read it.
        let config = Config { scrolling_history: scrollback, ..Config::default() };
        Self {
            scrollback,
            term: Term::new(config, &size, listener),
            parser: Processor::new(),
            scanner: Scanner::default(),
            prompt: None,
            cwd: None,
            last_exit: None,
        }
    }

    /// Sets the cursor shown when the program has not chosen one.
    pub fn set_cursor(&mut self, kind: CursorKind) {
        let shape = match kind {
            CursorKind::Block => CursorShape::Block,
            CursorKind::Bar => CursorShape::Beam,
            CursorKind::Underline => CursorShape::Underline,
        };
        self.term.set_options(Config {
            scrolling_history: self.scrollback,
            default_cursor_style: CursorStyle { shape, blinking: false },
            ..Config::default()
        });
    }

    pub fn term(&self) -> &Term<L> {
        &self.term
    }

    pub fn term_mut(&mut self) -> &mut Term<L> {
        &mut self.term
    }

    /// The shell's folder, if it has reported one.
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }

    /// Exit code of the last command, if the shell reports them.
    pub fn last_exit(&self) -> Option<i32> {
        self.last_exit
    }

    pub fn at_prompt(&self) -> bool {
        self.prompt.is_some() && !self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Handles output from the shell.
    pub fn advance(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let (used, mark) = self.scanner.scan(bytes);
            self.parser.advance(&mut self.term, &bytes[..used]);
            bytes = &bytes[used..];
            match mark {
                Some(Mark::InputStart) => {
                    let cursor = self.term.grid().cursor.point;
                    self.prompt = Some(Prompt {
                        prefix: self.row_text(cursor.line, 0, cursor.column.0),
                        typed: Some(String::new()),
                        last_key: Instant::now(),
                    });
                }
                Some(Mark::OutputStart | Mark::PromptStart) => self.prompt = None,
                Some(Mark::Finished(code)) => self.last_exit = code,
                Some(Mark::Cwd(path)) => self.cwd = Some(path),
                None => {}
            }
        }
    }

    pub fn resize(&mut self, size: Size) {
        self.term.resize(size);
    }

    /// Records text sent to the shell as typing.
    pub fn typed(&mut self, text: &str) {
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        prompt.last_key = Instant::now();
        if text.chars().any(char::is_control) {
            prompt.typed = None;
        } else if let Some(line) = &mut prompt.typed {
            line.push_str(text);
        }
    }

    /// Records a Backspace.
    pub fn typed_backspace(&mut self) {
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        prompt.last_key = Instant::now();
        if let Some(line) = &mut prompt.typed {
            line.pop();
        }
    }

    /// Records any other key, such as an arrow or Tab. From here on the line is
    /// read off the screen.
    pub fn typed_other(&mut self) {
        if let Some(prompt) = &mut self.prompt {
            prompt.last_key = Instant::now();
            prompt.typed = None;
        }
    }

    /// Records Esc, which empties CMD's input line.
    pub fn typed_clear(&mut self) {
        if let Some(prompt) = &mut self.prompt {
            prompt.last_key = Instant::now();
            prompt.typed = Some(String::new());
        }
    }

    /// Call when Enter is sent: from now until the next prompt, a program owns
    /// the keyboard.
    pub fn submitted(&mut self) {
        self.prompt = None;
    }

    /// How long until the screen can be trusted to show the line being edited.
    pub fn settles_in(&self) -> Duration {
        match &self.prompt {
            Some(prompt) if prompt.typed.is_none() => {
                SETTLE.saturating_sub(prompt.last_key.elapsed())
            }
            _ => Duration::ZERO,
        }
    }

    /// The line at the prompt, or `None` if it is not known for certain.
    pub fn input_line(&self) -> Option<String> {
        if !self.at_prompt() {
            return None;
        }
        let prompt = self.prompt.as_ref()?;
        match &prompt.typed {
            Some(line) => Some(line.clone()),
            None if prompt.last_key.elapsed() < SETTLE => None,
            None => self.line_on_screen(&prompt.prefix),
        }
        .filter(|line| line.chars().count() <= MAX_LINE)
    }

    /// Reads the input back off the screen by finding the prompt above the cursor.
    fn line_on_screen(&self, prefix: &str) -> Option<String> {
        let cursor = self.term.grid().cursor.point;
        let cols = self.term.columns();
        let start_col = prefix.chars().count();
        let top = -(self.term.grid().history_size() as i32);
        let lowest = (cursor.line.0 - (MAX_LINE / cols.max(1)) as i32 - 1).max(top);
        let start = (lowest..=cursor.line.0)
            .rev()
            .find(|&row| !prefix.is_empty() && self.row_text(Line(row), 0, start_col) == prefix)?;

        let mut text = String::new();
        let bottom = self.term.screen_lines() as i32;
        for row in start..bottom {
            let from = if row == start { start_col } else { 0 };
            text.push_str(&self.row_text(Line(row), from, cols));
            // A row that is not full ends the input, unless the cursor is further down.
            let last = &self.term.grid()[Line(row)][Column(cols - 1)];
            let full = last.c != ' ' || last.flags.contains(Flags::WRAPLINE);
            if !full && row >= cursor.line.0 {
                break;
            }
        }
        Some(text.trim_end().to_owned())
    }

    fn row_text(&self, line: Line, from: usize, to: usize) -> String {
        let row = &self.term.grid()[line];
        let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        let mut text = String::new();
        for col in from..to.min(self.term.columns()) {
            let cell = &row[Column(col)];
            if !cell.flags.intersects(spacers) {
                text.push(cell.c);
                text.extend(cell.zerowidth().into_iter().flatten());
            }
        }
        text
    }

    /// Visible text, one string per row.
    pub fn screen(&self) -> Vec<String> {
        (0..self.term.screen_lines())
            .map(|row| {
                self.row_text(Line(row as i32), 0, self.term.columns()).trim_end().to_owned()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;

    const PROMPT: &[u8] = b"\x1b]133;A\x1b\\C:\\>\x1b]133;B\x1b\\";

    fn session(cols: usize, rows: usize) -> Session<VoidListener> {
        Session::new(Size { cols, rows }, 100, VoidListener)
    }

    fn settle() {
        std::thread::sleep(SETTLE + Duration::from_millis(10));
    }

    #[test]
    fn tracks_typing() {
        let mut s = session(40, 5);
        assert_eq!(s.input_line(), None);
        s.advance(PROMPT);
        s.typed("dirr");
        s.typed_backspace();
        assert_eq!(s.input_line().as_deref(), Some("dir"));
        s.submitted();
        assert_eq!(s.input_line(), None);
    }

    #[test]
    fn reads_recalled_line_from_screen() {
        let mut s = session(10, 4);
        for _ in 0..6 {
            s.advance(b"noise\r\n");
        }
        s.advance(PROMPT);
        s.typed_other();
        s.advance(b"echo one two three");
        assert_eq!(s.input_line(), None, "not trusted until settled");
        settle();
        assert_eq!(s.input_line().as_deref(), Some("echo one two three"));
    }

    #[test]
    fn wide_characters_survive() {
        let mut s = session(20, 4);
        s.advance(PROMPT);
        s.typed_other();
        s.advance("echo 日本 é".as_bytes());
        settle();
        assert_eq!(s.input_line().as_deref(), Some("echo 日本 é"));
    }

    #[test]
    fn hidden_in_full_screen_programs() {
        let mut s = session(20, 4);
        s.advance(PROMPT);
        s.advance(b"\x1b[?1049h");
        assert!(!s.at_prompt());
    }

    #[test]
    fn reports_folder_and_exit_code() {
        let mut s = session(40, 4);
        s.advance(b"\x1b]133;D;3\x07\x1b]9;9;\"C:\\my dir\"\x1b\\");
        assert_eq!(s.cwd(), Some(Path::new("C:\\my dir")));
        assert_eq!(s.last_exit(), Some(3));
    }
}
