# Changelog

## 0.1.0, 18 December 2026

The first release. I've only used it on my own PC so far, so if something breaks on yours, please open an issue. The ARM64 version builds, but I don't have a PC to try it on.

### Smart Run

- Runs lines in the right shell between CMD, PowerShell and Git Bash
- Suggests the fixed line, or runs it straight away in Auto
- Shows tables from PowerShell properly when you run them from CMD
- Fixed lines being missed when you pressed Enter right after an editing key

### The window

- Tabs with a symbol and a colour for each shell. New ones open in the folder you're in
- Find, a scrollbar and links you can Ctrl+click
- Copy, paste, text size, full screen, emoji and wide characters
- Asks before closing something that's still running
- Fixed the window stuttering when you move or resize it
- Fixed the ▾ and + buttons ignoring a second click if the mouse hadn't moved
- Fixed Ctrl+C doing nothing when another program had started Ricochet with it turned off

### Looks and settings

- Customise menu with ten themes, fonts, text size, cursor, margin and colours
- A settings file that applies while Ricochet is open
- New logo, drawn again for each icon size so the small ones are sharp

### Everything else

- Installer with the Start menu, Explorer and default terminal
- Speed tests against Alacritty, Windows Terminal and the old CMD window
