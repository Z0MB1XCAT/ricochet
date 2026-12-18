# Third-party notices

## ConPTY (`conpty.dll`, `OpenConsole.exe`)

These two files come from [microsoft/terminal](https://github.com/microsoft/terminal). I ship them unchanged.

Copyright (c) Microsoft Corporation. All rights reserved.

MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Colour themes

The colours in `crates/ricochet/src/themes.rs` are from [iTerm2-Color-Schemes](https://github.com/mbadolato/iTerm2-Color-Schemes), apart from `ricochet` and `classic`. Each theme belongs to the person who made it.

Copyright (c) 2011 to Present Mark Badolato

The licence is the same MIT text as above.

## Rust crates

Each download has `LICENSES-RUST.txt` in it, with every crate that's built into `ricochet.exe` and its full licence text. `scripts/package.ps1` makes that file from `Cargo.lock`, so it always matches the build.
