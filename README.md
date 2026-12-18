<h1 align="center">
  <img src="docs/banner.png" alt="Ricochet: a Windows terminal that finds the right shell for you" width="100%">
</h1>

<p align="center">
  <a href="#smart-run"><b>Smart Run</b></a>
  &nbsp;·&nbsp;
  <a href="#speed">Speed</a>
  &nbsp;·&nbsp;
  <a href="#customise">Customise</a>
  &nbsp;·&nbsp;
  <a href="#install">Install</a>
  &nbsp;·&nbsp;
  <a href="#keys">Keys</a>
  &nbsp;·&nbsp;
  <a href="#contributing">Contributing</a>
</p>

<p align="center">
  Type PowerShell in a CMD tab and it still works. Written in Rust, for Windows.
</p>

![Typing a PowerShell command into CMD. Ricochet adds "inps" to the front and it runs.](docs/smart-run.gif)

I kept forgetting which shell I had open. I'd run a PowerShell script in CMD and it would just fail. I wanted that to be seamless, in a terminal that isn't laggy.

So I made my own. Ricochet works out which shell your command was written for and runs it there. You stay in the same tab, in the same folder.

> [!NOTE]
> This is an early version and I've only used it on my own PC. If something breaks on yours, please [open an issue](../../issues).

## Smart Run

| You're in | You type | What runs it |
| --- | --- | --- |
| CMD | `Get-ChildItem \| Sort-Object Length` | PowerShell |
| CMD | `.\build.ps1` | PowerShell |
| CMD | `export X=1 && ls -la` | Git Bash, if you have it |
| PowerShell | `dir /s /b` or `echo %PATH%` | CMD |
| PowerShell 5.1 | `npm i && npm start` | PowerShell, as `npm i; if ($?) { npm start }` |
| PowerShell | `curl -I example.com` | the real `curl.exe` |

When you press Enter on a line like that, Ricochet puts the fixed version at your prompt. Press Enter again to run it, or change it first. If the command moves to another folder or sets an environment variable, your tab keeps that.

If you'd rather not press Enter twice, `Ctrl+Shift+A` turns on Auto and fixed lines run straight away. Anything that looks like it deletes or overwrites files still asks first.

<details>
<summary>When it gets a line wrong</summary>

Clear the suggestion and enter your line again. It runs exactly as you typed it.

Then please [tell me about it](../../issues/new?template=smart-run.yml), because a line that already worked should never be touched.

PowerShell variables, functions and aliases are lost after each line you run from CMD. Folders and environment variables are kept.

</details>

## Speed

![Ricochet opens in 59 ms, Alacritty in 304 ms and the CMD window in 73 ms. Key press to screen takes 4.4, 4.6 and 7.2 ms. Printing a 1 MB file takes 0.77, 0.94 and 2.07 seconds. Memory is 114, 147 and 3 MB.](docs/speed.svg)

I measured these on my PC. Typing is about level with Alacritty, and the old CMD window beats everyone on memory. It's also the quickest to get a program running: 86 ms, where Ricochet takes 175 and Alacritty 399.

Windows Terminal isn't in the chart because I tested it on a separate run. It prints huge amounts of text faster than Ricochet does, and Ricochet is quicker to show what you type. All the numbers, and how to run the tests yourself, are in [docs/benchmarks.md](docs/benchmarks.md).

## Customise

![The same code in Catppuccin, Gruvbox, Tokyo Night and the light theme](docs/themes.png)

Click **▾** next to the tabs and open **Customise**. You can pick from ten themes and any fixed-width font on your PC. The text size, cursor, margin and colours are in there too. Changes show up straight away and stay saved.

Each shell has its own symbol on the tab, and its own colour there and on the cursor. Orange `C:` is CMD, blue `>_` is PowerShell and green `$` is Bash.

<details>
<summary>The settings file</summary>

`Ctrl+,` opens `%APPDATA%\Ricochet\config.toml`. Every setting has a comment explaining it. Save the file, click back into Ricochet and it's applied.

If you make a typo, Ricochet tells you what's wrong and carries on with the settings it had.

</details>

## Install

You need Windows 10 1809 or newer.

1. Download the x64 zip from [the latest release](../../releases/latest). If your PC has an ARM processor, take the arm64 one.
2. Extract all of it. Ricochet needs the files next to it.
3. Open `ricochet.exe`.

Windows might warn you the first time, because I haven't paid for a certificate to sign it with. You can check your download against `SHA256SUMS.txt`, which is on the same page.

To add Ricochet to the Start menu and to the right-click menu for folders, open a terminal in the extracted folder and run this. It doesn't need admin.

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1
```

<details>
<summary>Build it yourself</summary>

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
dist\Ricochet\ricochet.exe
```

The first line also downloads Microsoft's ConPTY and checks its hash.

</details>

<details>
<summary>Make it your default terminal, or uninstall it</summary>

Add `-DefaultTerminal` and console programs you start from Explorer or the Run box open in Ricochet. You need Windows Terminal installed for this to work.

Smart Run is off in those windows, because Windows starts the shell before Ricochet gets to see it. Programs you run as administrator might still open in the old console.

`-Uninstall` removes everything and puts your old default terminal back. Your settings file is left alone.

</details>

<details>
<summary>Command line options</summary>

| Option | What it opens |
| --- | --- |
| `--powershell` | PowerShell 7 if you have it, otherwise 5.1. This is the default |
| `--cmd` | CMD |
| `--bash` | Git Bash |
| `-d <folder>` | A tab in that folder |
| `-e <program> [arguments]` | Any program |

</details>

## Keys

| Key | What it does |
| --- | --- |
| `Ctrl+Shift+T` | New tab, in the folder you're in |
| `Ctrl+Shift+W` or middle click | Close the tab. It asks first if something is still running |
| `Ctrl+Tab` | Next tab. Add Shift to go back |
| `Ctrl+Shift+F` | Find |
| `Ctrl+click` | Open a link |
| `Ctrl+Shift+A` | Smart Run: suggest or auto |
| `Ctrl+,` | Settings |

<details>
<summary>The rest of them</summary>

| Key | What it does |
| --- | --- |
| `Ctrl+C` | Copy if you've selected text, otherwise stop the program |
| `Ctrl+V`, `Shift+Insert` or right click | Paste |
| `Enter` and `Shift+Enter` while finding | Older match, newer match |
| `Ctrl+Plus`, `Ctrl+Minus`, `Ctrl+0` | Text size |
| `Shift+Page Up`, `Shift+Page Down` | Scroll |
| `F11` | Full screen |

Some programs use the mouse themselves, like vim. Hold Shift to select text in those.

</details>

## What's missing

Split panes aren't built yet. I also haven't tried it over SSH, with a Japanese keyboard, or on two monitors with different scaling. The full list is in [PLAN.md](PLAN.md).

## Contributing

Forks and pull requests are welcome. A new Smart Run rule is a good first one, because they're small and easy to test. [CONTRIBUTING.md](CONTRIBUTING.md) has the setup.

Found a security problem? Please read [SECURITY.md](SECURITY.md) first.

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. Other people's work in here is listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

<sub>Not affiliated with Microsoft or Alacritty.</sub>
