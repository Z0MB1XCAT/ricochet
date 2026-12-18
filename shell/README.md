# Shell scripts

Ricochet loads these into each shell so it knows where the prompt is. They don't touch your profile, PATH or execution policy.

| File | What it does |
| --- | --- |
| `init.cmd` | Marks the CMD prompt and adds `inps` and `inbash` |
| `ricochet.ps1` | Marks the PowerShell prompt, adds `incmd` and `inbash`, and checks your line when you press Enter |
| `borrow-ps.cmd`, `borrow-bash.cmd` | Run a CMD line in another shell, then bring back the folder and variables |
| `borrow.ps1`, `borrow.sh` | The half of that which runs in the other shell |
| `apply.cmd` | Sets the folder and variables that came back |
| `dump.cmd` | Reports the folder and variables after `incmd` |

Ricochet sets a few variables for them:

| Variable | What's in it |
| --- | --- |
| `RICOCHET_SHELL` | This folder |
| `RICOCHET_SESSION` | A private temp folder for the tab |
| `RICOCHET_PS` | The PowerShell to use |
| `RICOCHET_BASH` | The Bash to use. Not set if you don't have one |

The Smart Run mode is in `%RICOCHET_SESSION%\mode` and is `suggest`, `auto` or `off`.
