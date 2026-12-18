//! How fast output is parsed, without a window or shell:
//! `cargo run --release -p ricochet-term --example parse_speed`
use ricochet_term::alacritty::event::VoidListener;
use ricochet_term::alacritty::vte::ansi::Processor;
use ricochet_term::{Session, Size};
use std::io::Write;
use std::time::Instant;

fn main() {
    let mut plain = Vec::new();
    let mut unicode = Vec::new();
    for i in 0..4000 {
        writeln!(plain, "{i:06} The quick brown fox jumps over the lazy dog 0123456789\r").unwrap();
        writeln!(unicode, "{i:06} naïve café Ελληνικά Русский 日本語 한국어 ──┼── ✓\r").unwrap();
    }
    for (name, block) in [("plain", plain), ("unicode", unicode)] {
        for scrollback in [0, 10_000] {
            let size = Size { cols: 110, rows: 32 };
            let mut session = Session::new(size, scrollback, VoidListener);
            let start = Instant::now();
            for _ in 0..100 {
                for chunk in block.chunks(16 * 1024) {
                    session.advance(chunk);
                }
            }
            let session_rate =
                block.len() as f64 * 100.0 / 1048576.0 / start.elapsed().as_secs_f64();
            let mut parser: Processor = Processor::new();
            let start = Instant::now();
            for _ in 0..100 {
                parser.advance(session.term_mut(), &block);
            }
            let raw = block.len() as f64 * 100.0 / 1048576.0 / start.elapsed().as_secs_f64();
            println!(
                "{name} scrollback {scrollback}: session {session_rate:.0} MB/s, emulator alone {raw:.0} MB/s"
            );
        }
    }
}
