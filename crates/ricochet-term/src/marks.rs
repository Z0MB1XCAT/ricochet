//! Finds shell-integration marks (OSC 133 and OSC 9;9) in raw output.
//!
//! The emulator ignores these, and their position matters, so the stream is
//! split right after each one.

use std::path::PathBuf;

/// Longest mark kept. Longer OSC strings, such as images, are passed through.
const MAX_BODY: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum Mark {
    PromptStart,
    InputStart,
    OutputStart,
    Finished(Option<i32>),
    Cwd(PathBuf),
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Escape,
    Body,
    BodyEscape,
}

#[derive(Default)]
pub struct Scanner {
    state: State,
    body: Vec<u8>,
}

impl Scanner {
    /// Returns how many bytes to pass on, and the mark that ends there, if any.
    pub fn scan(&mut self, bytes: &[u8]) -> (usize, Option<Mark>) {
        let mut i = 0;
        while i < bytes.len() {
            if self.state == State::Ground {
                match bytes[i..].iter().position(|&b| b == 0x1b) {
                    Some(offset) => i += offset + 1,
                    None => break,
                }
                self.state = State::Escape;
                continue;
            }
            let byte = bytes[i];
            i += 1;
            self.state = match (self.state, byte) {
                (State::Escape, b']') => {
                    self.body.clear();
                    State::Body
                }
                (State::Escape, 0x1b) => State::Escape,
                (State::Body, 0x07) | (State::BodyEscape, b'\\') => {
                    self.state = State::Ground;
                    if let Some(mark) = parse(&self.body) {
                        return (i, Some(mark));
                    }
                    continue;
                }
                (State::Body, 0x1b) => State::BodyEscape,
                (State::Body, 0x18 | 0x1a) => State::Ground,
                (State::Body, _) => {
                    if self.body.len() <= MAX_BODY {
                        self.body.push(byte);
                    }
                    State::Body
                }
                (State::BodyEscape, b']') => {
                    self.body.clear();
                    State::Body
                }
                _ => State::Ground,
            };
        }
        (bytes.len(), None)
    }
}

fn parse(body: &[u8]) -> Option<Mark> {
    if body.len() > MAX_BODY {
        return None;
    }
    let body = std::str::from_utf8(body).ok()?;
    if let Some(path) = body.strip_prefix("9;9;") {
        let path = path.trim_matches('"');
        return (!path.is_empty()).then(|| Mark::Cwd(path.into()));
    }
    let mut fields = body.strip_prefix("133;")?.split(';');
    match fields.next()? {
        "A" => Some(Mark::PromptStart),
        "B" => Some(Mark::InputStart),
        "C" => Some(Mark::OutputStart),
        "D" => Some(Mark::Finished(fields.next().and_then(|c| c.parse().ok()))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(chunks: &[&[u8]]) -> Vec<Mark> {
        let mut scanner = Scanner::default();
        let mut found = Vec::new();
        for mut chunk in chunks.iter().copied() {
            while !chunk.is_empty() {
                let (used, mark) = scanner.scan(chunk);
                assert!(used > 0);
                found.extend(mark);
                chunk = &chunk[used..];
            }
        }
        found
    }

    #[test]
    fn split_anywhere() {
        let stream = b"a\x1b[1m\x1b]133;D;1\x07\x1b]0;title\x07\x1b]133;A\x1b\\b\x1b]133;B\x1b\\";
        let want = [Mark::Finished(Some(1)), Mark::PromptStart, Mark::InputStart];
        for i in 0..stream.len() {
            assert_eq!(all(&[&stream[..i], &stream[i..]]), want, "split at {i}");
        }
        let bytes: Vec<&[u8]> = stream.chunks(1).collect();
        assert_eq!(all(&bytes), want);
    }

    #[test]
    fn overlong_is_ignored() {
        let mut stream = b"\x1b]9;9;".to_vec();
        stream.extend(vec![b'x'; 1 << 20]);
        stream.extend(b"\x07\x1b]133;A\x07");
        let mut scanner = Scanner::default();
        assert_eq!(scanner.scan(&stream).1, Some(Mark::PromptStart));
        assert!(scanner.body.len() <= MAX_BODY + 1);
    }
}
