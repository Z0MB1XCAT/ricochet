# Contributing

Thanks for wanting to help. Here's how to get it running:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\fetch-conpty.ps1
cargo test --workspace
cargo run -p ricochet -- --cmd
```

The tests type into a real CMD and PowerShell, and into Git Bash if you have it. They take a few seconds.

Before you open a pull request, run `cargo fmt`, `cargo clippy --workspace --all-targets` and the tests.

## Where things are

| Crate | What's in it |
| --- | --- |
| `ricochet` | The window, tabs, settings, keyboard and mouse |
| `ricochet-smart` | Works out which shell a CMD line was written for |
| `ricochet-core` | A tab without its window: the shell, the screen and Smart Run |
| `ricochet-term` | The text on screen and where the prompts are, built on `alacritty_terminal` |
| `ricochet-render` | Drawing with Direct2D |
| `ricochet-pty` | Starts shells through ConPTY |
| `ricochet-platform` | Menus, message boxes and being the default terminal |
| `ricochet-bench` | The speed tests |

You can only use `unsafe` in `ricochet-render`, `ricochet-pty`, `ricochet-platform` and `ricochet-bench`. Write a comment on each block saying why it's safe.

## Smart Run rules

CMD lines are checked in `crates/ricochet-smart/src/lib.rs`. PowerShell lines are checked by `__RicochetCheck` in `shell/ricochet.ps1`.

**Never change a line that already works.** If you're not sure about one, leave it alone.

Each new rule needs a test for the lines it should catch, and another for lines that look similar but should be left alone. If the command could delete or overwrite something, check that it counts as destructive so Auto still asks.

## Speed

If your change could make it slower, run `ricochet-bench` before and after and put both results in the pull request.

## Pictures

The logo and icon are drawn by `python scripts/make-icon.py`, and the README banner and chart by `python scripts/make-readme-art.py`. Edit the scripts, because the files get overwritten.

## Making a release

1. Change `version` in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, and give the version a heading in `CHANGELOG.md`.
2. Merge that, then push a tag like `v0.1.0` from `main`.
3. GitHub builds both zips and puts them in a draft release. Try the x64 one, then publish the draft.
