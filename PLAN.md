# The plan

Last updated 18 December 2026.

I want a terminal I can use every day without thinking about which shell is open. It has to be fast, and it has to keep working. I don't want something special that breaks two months down the road.

Ricochet is Windows only until 1.0. I'm also leaving out AI features, accounts, telemetry, plugins and a shell language of its own.

## Where it is now

| Version | What's in it | Done when |
| --- | --- | --- |
| 0.0 (done) | Repo, CI, speed tests and a Smart Run prototype in CMD | PowerShell commands run from a real CMD prompt and the folder and variables come back |
| 0.1 | One fast window: colour, Unicode, selecting, copy and paste, scrollback, resizing, typing in other languages | It's fast enough (see [Speed](#speed)), and vim, git, Python, Claude Code and SSH all work |
| 0.2 | Tabs, find, settings, themes, links, installer, default terminal. **Still to do:** split panes you can drag, profiles, `ricochet doctor` | I've used it as my only terminal for two weeks, and the examples below work in CMD and PowerShell |
| 0.3 | Command palette, ligatures, drop-down window, several windows, restoring your tabs, a notification when a long command ends, jumping between prompts | No known crashes or lost data |
| 1.0 | Screen reader support, settings docs, winget and Scoop | It survives hours of heavy use, and the settings file won't change any more |

0.1 and most of 0.2 are built. The code below exists, but nobody has tried it yet:

- SSH and Claude Code
- Input methods, like Japanese
- Selecting with the mouse, copy and paste
- Moving between monitors with different scaling
- Carrying on after the graphics driver restarts

## Smart Run

A terminal only draws text. The shell inside it runs your commands, and each shell has its own language, so a faster terminal wouldn't fix this on its own. These all fail on my PC, which has PowerShell 5.1:

| You type | In | What you get |
| --- | --- | --- |
| `a && b` | PowerShell 5.1 | error |
| `export X=1` | PowerShell 5.1 | not recognised |
| `FOO=1 python -V` | PowerShell 5.1 | not recognised |
| `rm -rf x` | PowerShell 5.1 | no parameter `rf` |
| `curl -I ...` | PowerShell 5.1 | fails, because `curl` there means `Invoke-WebRequest` |
| `Get-ChildItem`, `ls`, `$env:PATH` | CMD | not recognised |

### How it works

1. The shell marks where its prompt ends with the standard OSC 133 codes. PowerShell does it from a small script and CMD from its `PROMPT` setting.
2. When you press Enter, Ricochet checks the line. If it's valid in the shell you're in, it goes through untouched. The only exceptions are a few traps like `echo %PATH%` in PowerShell, which runs but prints the wrong thing.
3. If it belongs somewhere else, Ricochet clears the line and enters one that calls the right shell.
4. Afterwards a helper brings back the folder and environment variables, so `cd` still moves your tab.

PowerShell checks its own lines with its own parser. CMD has nothing like that, so Ricochet checks those lines from outside. It never injects anything into `cmd.exe`.

I thought CMD would be the part that sank this, so I built it first. The tests type into real prompts and cover quotes, accented folder names, scripts, exit codes, history and long lines.

### Rules it has to follow

- Ask before anything that deletes or overwrites, even in Auto
- Always show the command that ran
- If the check fails, run the line as it was typed
- Never change the execution policy, PATH or your profile files
- Stay out of the way in vim, SSH, Python and other programs that take over the screen

Checking takes 1 to 2 ms for normal commands, and about 20 ms in CMD for a name it doesn't know. PowerShell is slower. The first check takes up to 75 ms, and unknown names take 70 ms or more.

### What it can't do

PowerShell variables, functions and aliases are gone after each line you run from CMD. Starting PowerShell from CMD also adds about 250 ms. I might keep one warm in the background to hide that.

### Still to build

- Python typed at a prompt, like `import os`, opens in a Python tab
- A typo suggests the closest command. If a program is installed but isn't on PATH, it tells you where it is
- If you don't have PowerShell 7, offer to install it, once. It understands `&&` and drops the `curl` alias
- `ricochet doctor`, which looks for common problems and only fixes them if you say yes. It would check for a missing PowerShell 7, broken PATH entries, fake Store programs, execution policy trouble and Python commands that don't match

That last one is real. On my PC `pip3` belongs to Python 3.14 and `python3` is 3.12 from the Store, so `pip3 install foo` and then `python3 app.py` can't find `foo`.

## Speed

Every speed claim has to come from a test in this repo. The results are in [docs/benchmarks.md](docs/benchmarks.md).

| What I want by 1.0 | So far |
| --- | --- |
| Key press to screen faster than Alacritty, and well ahead of Windows Terminal | Ahead of Windows Terminal. Level with Alacritty, or slightly ahead |
| Window open in under 100 ms | Yes, 59 ms |
| Less memory than Alacritty | Yes, 114 MB against 147 |
| No CPU use when nothing is happening | Yes |
| Output at least as fast as Windows Terminal and Alacritty | **No.** It beats Alacritty but not Windows Terminal |
| Pasting 1 MB doesn't freeze it | Haven't tested it |

I changed two of these after measuring. I wanted to be 20% ahead of Alacritty on key presses, but both are already close to the limit of the screen. I also wanted 40 MB of memory, before I knew how much Alacritty uses here.

Output is the one left to solve. The emulator library tops out at 78 MB/s for plain text. I could add a shortcut for plain text, improve `alacritty_terminal` itself or switch to another emulator.

Some things I can't fix. Every Windows terminal has to go through Microsoft's ConPTY, so nobody is going to be ten times faster at output. Windows PowerShell takes about 250 ms to start, and CMD 20 to 40 ms. Ricochet shows its window first and lets you type while the shell loads.

## What people ask for

These are upvotes on GitHub issues, counted on 18 December 2026. They only show what people who open issues want.

| Request | Votes | Version |
| --- | --- | --- |
| Ligatures | Alacritty #50: 1031 | 0.3 |
| Drop-down window | Windows Terminal #653: 805 (done there), WezTerm #1751: 265 | 0.3 |
| "Open here" in Explorer | Windows Terminal #1060: 673 (done there) | built |
| Images | Alacritty #910: 550, Windows Terminal #448: 524 (done there) | after 1.0 |
| New tab keeps the folder | Windows Terminal #3158: 535 (done there) | built |
| tmux control mode | Ghostty #1935: 525, Windows Terminal #3656: 224 | after 1.0 |
| Several windows | Alacritty #607: 492 (done there) | 0.3 |
| Restore your tabs | Windows Terminal #766: 254 (done there) | 0.3 |
| Sideways scrollbar | Windows Terminal #1860: 252 | after 1.0 |
| No slowdown with G-Sync or FreeSync | Windows Terminal #649: 214 | not tested |
| Scrollbar | Alacritty #775: 208 | built |
| Less typing delay | Alacritty #673: 186 | built |
| Drag to resize panes | Windows Terminal #992: 99 | 0.2 |
| Notification when a command ends | Windows Terminal #6372: 59 | 0.3 |
| Fast big pastes | Windows Terminal #9232: 32 | not tested |

Alacritty leaves out tabs and splits on purpose. Windows Terminal has them, but it feels heavier. I want to sit between the two and add Smart Run.

## How it's built

```
key press -> UI thread -> ConPTY -> shell
                                      |
screen <- UI thread <- grid <- reader thread (one per tab)
```

| Part | What I use | Why |
| --- | --- | --- |
| Terminal emulation | `alacritty_terminal` 0.26 | It's been used for years, and Zed ships a fork of it. Writing my own would be the easiest way to add bugs |
| Running shells | ConPTY, with Microsoft's own `conpty.dll` and `OpenConsole.exe` 1.25 | It behaves the same on every PC and has their faster rewrite |
| Drawing | Direct2D and DirectWrite on Direct3D 11 | Text looks native and colour emoji work, without much code |
| Window and input | `winit` 0.30 | Alacritty uses it. 0.31 is still in beta |
| Settings | TOML | Easy to read and share |

I looked at `libghostty-vt`, but its Rust bindings are only at 0.2. `wgpu` adds weight for other systems I don't support yet. Electron and Tauri are too heavy.

These made the biggest difference to speed:

- Drawing as soon as output arrives, and only ever queueing one frame. That took key presses from 7.9 ms to 3.1
- Opening the window and the shell while the graphics driver loads in the background. That took opening from 303 ms to 53
- Never making Windows wait while the window is moved or resized
- Holding the lock on the screen only briefly, so a program that prints a lot can't block drawing
- Limiting every buffer, so it can't eat all your memory either

ConPTY has a few traps. Closing it can hang unless something is still reading its output. Its two files have to be a matching pair, so I pin both by version and hash. Closing a tab ends the console programs in it, but a Windows app you started from it, like an editor, stays open.

[CONTRIBUTING.md](CONTRIBUTING.md) lists the crates. `alacritty_terminal` sits behind `ricochet-term`, so I can swap it out later without rewriting the app.

## Keeping it working

What's there today:

- Unit tests, plus tests that type into a real CMD, PowerShell and Bash
- Lists of commands Smart Run must change and commands it must leave alone
- `Cargo.lock` is committed, and updates come once a month in one batch
- CI is set to run every week on the newest Windows image, so I find out about breakage early. It also checks licences and known security problems
- It asks before pasting several lines, since each one runs straight away
- The settings file has a version number so old ones keep loading. A typo shows an error and keeps the last settings that worked

What I want to add:

- Recorded terminal sessions compared with how the screen should look
- Random input thrown at the parser and Smart Run
- Hours of output, resizing and opening tabs while watching memory
- A crash log that stays on your PC

## Before it goes public

1. Push to a private repository and get CI passing. It has never run.
2. Use GitHub's private email for commits if I don't want my real one public.
3. Try everything on the untested list above.
4. Put the full licence texts of the Rust libraries in `THIRD-PARTY-NOTICES.md`.
5. Set up releases: a tag should build x64 and ARM64 zips and an installer, with checksums.
6. Try it on another PC without Rust on it, ideally Windows 10 with a different graphics card.
7. Check Smart Run and links for security, because both turn text into something that runs.
8. Decide about signing. Windows may warn people about an unsigned download.
9. Check the name for trademarks. Other projects use it, including a messenger with about 3,900 stars. `ricochet` is taken on crates.io, but `ricochet-term` is free.

## What could go wrong

| Problem | What I'll do |
| --- | --- |
| Smart Run changes a command it shouldn't | It only suggests by default, and Auto never runs anything destructive without asking. Every mistake becomes a test |
| Smart Run in CMD turns out to be unreliable | Give CMD tabs an input line of Ricochet's own |
| It clashes with someone's PowerShell profile | It loads after the profile and keeps existing key bindings. One setting turns it off |
| Antivirus doesn't like the scripts | They're plain files you can read. Signing the releases should help too |
| I keep adding things | If it isn't in the table at the top, it waits until after 1.0 |

## Sources

- [Windows Terminal latency](https://chadaustin.me/2024/02/windows-terminal-latency/) by Chad Austin, 2024, and [Windows Terminal #5590](https://github.com/microsoft/terminal/issues/5590). He measured the CMD window at 33 ms, Alacritty at 62.5 and Windows Terminal at 66.7. A later fix got Windows Terminal down to about 33
- [The ConPTY rewrite](https://github.com/microsoft/terminal/pull/17510)
- [ConPTY pitfalls](https://docs.rs/crate/conpty-oxide/0.1.2/source/docs/conpty-pitfalls.md) from conpty-oxide
- [Waitable swap chains](https://learn.microsoft.com/it-it/previous-versions/windows/apps/dn448914(v=win.10)) and [shell integration](https://learn.microsoft.com/en-us/windows/terminal/tutorials/shell-integration) from Microsoft
- Issues for [Windows Terminal](https://github.com/microsoft/terminal/issues), [Alacritty](https://github.com/alacritty/alacritty/issues), [WezTerm](https://github.com/wezterm/wezterm/issues) and [Ghostty](https://github.com/ghostty-org/ghostty/issues)
