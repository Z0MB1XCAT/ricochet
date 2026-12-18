# Ricochet integration for Windows PowerShell 5.1 and PowerShell 7.
# Loaded after your profile. Marks the prompt and checks each line on Enter.

# --- Prompt marks -----------------------------------------------------------

$global:__RicochetPrompt = $function:prompt
$global:__RicochetShown = $null

function global:prompt {
    $ok = $?
    $native = $global:LASTEXITCODE
    $code = if ($ok) { 0 } elseif ($native) { $native } else { 1 }
    $text = & $global:__RicochetPrompt
    $esc = [char]27
    $cwd = (Get-Location -PSProvider FileSystem).ProviderPath
    $global:LASTEXITCODE = $native
    "$esc]133;D;$code$esc\$esc]133;A$esc\$esc]9;9;$cwd$esc\$($text -join '')$esc]133;B$esc\"
}

# --- Running lines in other shells ------------------------------------------

function global:__RicochetRun([string]$File, [string]$Arguments) {
    # Process is used directly because PowerShell 5.1 mangles quotes in arguments.
    $psi = New-Object Diagnostics.ProcessStartInfo $File, $Arguments
    $psi.UseShellExecute = $false
    $psi.WorkingDirectory = (Get-Location -PSProvider FileSystem).ProviderPath
    $p = [Diagnostics.Process]::Start($psi)
    $p.WaitForExit()
    $p.ExitCode
}

function global:__RicochetApply([string]$Cwd, [hashtable]$Changed, [string[]]$Removed) {
    foreach ($k in $Changed.Keys) { [Environment]::SetEnvironmentVariable($k, $Changed[$k]) }
    foreach ($k in $Removed) { [Environment]::SetEnvironmentVariable($k, $null) }
    if ($Cwd -and (Test-Path -LiteralPath $Cwd)) { Set-Location -LiteralPath $Cwd }
}

# Runs a CMD line and keeps the folder and variables it sets.
function global:incmd([Parameter(Mandatory)][string]$Line) {
    $dir = $env:RICOCHET_SESSION
    Remove-Item "$dir\env.txt", "$dir\cwd.txt" -ErrorAction Ignore
    # `if` and `for` would otherwise swallow the second command.
    $body = if ($Line -match '^\s*@?(if|for)\b') { "($Line)" } else { $Line }
    $code = __RicochetRun $env:ComSpec "/d /s /c `"$body & call `"$env:RICOCHET_SHELL\dump.cmd`"`""
    if (Test-Path "$dir\env.txt") {
        $now = @{}
        foreach ($row in [IO.File]::ReadAllLines("$dir\env.txt", [Text.Encoding]::Unicode)) {
            $at = $row.IndexOf('=', [Math]::Min(1, $row.Length))
            if ($at -gt 0) { $now[$row.Substring(0, $at)] = $row.Substring($at + 1) }
        }
        $old = @{}
        foreach ($e in [Environment]::GetEnvironmentVariables().GetEnumerator()) { $old[$e.Key] = $e.Value }
        $skip = { param($k) $k[0] -eq '=' -or $k -in 'PROMPT', 'RICOCHET_CODE' }
        $changed = @{}
        foreach ($k in $now.Keys) { if (-not (& $skip $k) -and $old[$k] -cne $now[$k]) { $changed[$k] = $now[$k] } }
        $removed = @($old.Keys | Where-Object { -not $now.ContainsKey($_) })
        __RicochetApply ([IO.File]::ReadAllText("$dir\cwd.txt", [Text.Encoding]::Unicode).Trim()) $changed $removed
        Remove-Item "$dir\env.txt", "$dir\cwd.txt" -ErrorAction Ignore
    }
    $global:LASTEXITCODE = $code
}

# Runs a Bash line and keeps the folder and variables it sets.
function global:inbash([Parameter(Mandatory)][string]$Line) {
    if (-not $env:RICOCHET_BASH) { Write-Error 'inbash: Bash was not found'; return }
    $dir = $env:RICOCHET_SESSION
    Remove-Item "$dir\state.txt" -ErrorAction Ignore
    [IO.File]::WriteAllText("$dir\line.txt", $Line)
    $code = __RicochetRun $env:RICOCHET_BASH "`"$env:RICOCHET_SHELL\borrow.sh`""
    if (Test-Path "$dir\state.txt") {
        $cwd, $rest = [IO.File]::ReadAllText("$dir\state.txt").TrimEnd([char]0).Split([char]0)
        $changed = @{}
        foreach ($row in $rest) {
            $at = $row.IndexOf('=')
            if ($at -gt 0) { $changed[$row.Substring(0, $at)] = $row.Substring($at + 1) }
        }
        __RicochetApply $cwd $changed @()
    }
    Remove-Item "$dir\state.txt", "$dir\line.txt", "$dir\state.cmd" -ErrorAction Ignore
    $global:LASTEXITCODE = $code
}

# --- Checking a line ---------------------------------------------------------

function global:__RicochetCommand([string]$Name) {
    # Without this, a missing name makes PowerShell search every module.
    $PSModuleAutoLoadingPreference = 'None'
    $ExecutionContext.InvokeCommand.GetCommand($Name, 'All')
}

# Returns a replacement line, or nothing to leave the line alone.
function global:__RicochetCheck([string]$Line) {
    $text = $Line.Trim()
    if (-not $text -or $text.Contains("`n")) { return }
    $quote = { param($s) "'" + $s.Replace("'", "''") + "'" }
    $toCmd = { 'incmd ' + (& $quote $text) }
    # Bash would eat the backslashes in a Windows path.
    $toBash = { if ($env:RICOCHET_BASH -and -not $text.Contains('\')) { 'inbash ' + (& $quote $text) } }

    $tokens = $null; $errors = $null
    $ast = [Management.Automation.Language.Parser]::ParseInput($text, [ref]$tokens, [ref]$errors)

    # Setting variables the Bash or CMD way.
    if ($text -match '^(?:export|set)\s+([A-Za-z_]\w*)=(.*)$') {
        $name = $Matches[1]; $value = $Matches[2].Trim()
        if ($value -match '^(["''])(.*)\1$') { $value = $Matches[2] }
        if ($value -notmatch '[$%`"&|;]') { return "`$env:$name = " + (& $quote $value) }
        if ($text -match '^set') { return & $toCmd }
        return & $toBash
    }
    if ($text -match '^([A-Za-z_]\w*)=(\S*)\s+(\S.*)$') {
        $name = $Matches[1]; $value = $Matches[2]; $rest = $Matches[3]
        if ($value -match '^[\w./:,@+-]*$' -and -not (Test-Path "Env:$name") -and $rest -notmatch '[|&;<>]') {
            return "`$env:$name = '$value'; $rest; Remove-Item Env:$name"
        }
        return & $toBash
    }

    # %NAME% in PowerShell prints the text instead of the value.
    foreach ($m in [regex]::Matches(($text -replace "'[^']*'", ''), '%([A-Za-z_][\w()]*)%')) {
        if (Test-Path "Env:$($m.Groups[1].Value)") { return & $toCmd }
    }

    if ($text -match '^(?:import\s+[\w.]+(?:\s+as\s+\w+)?(?:\s*,\s*[\w.]+)*|from\s+[\w.]+\s+import\s+.+|print\(.*\))$') {
        return 'python -i -c ' + (& $quote $text.Replace('"', '\"'))
    }

    $first = if ($text -match '^@?([^\s/(]+)') { $Matches[1] } else { '' }
    $rest = $text.Substring($text.IndexOf($first) + $first.Length).Trim()

    # Built into CMD: never valid here, or valid only without CMD's switches.
    if ($first -in 'assoc', 'ftype', 'mklink', 'ver', 'vol', 'rem' -and -not (__RicochetCommand $first)) { return & $toCmd }
    if ($text -match '^if\s+(/i\s+)?(not\s+)?(exist|defined|errorlevel|"|%)' -or $text -match '^for\s+(/[dflr]\s+)?.*%%?\w\s+in\s*\(') { return & $toCmd }
    if ($first -in 'dir', 'del', 'erase', 'rd', 'rmdir', 'copy', 'move', 'md', 'mkdir', 'type', 'cls', 'start', 'ren', 'cd', 'chdir', 'date', 'time' -and
        $rest -match '^(\S+\s+)*/[A-Za-z](:\S*)?(\s|/|$)') { return & $toCmd }
    if ($text -eq 'set') { return & $toCmd }

    # `a && b` needs PowerShell 7.
    if ($errors.Count -and $PSVersionTable.PSVersion.Major -lt 7) {
        $ops = @($tokens | Where-Object { $_.Kind -in 'AndAnd', 'OrOr' })
        if ($ops.Count) {
            # Mixing the two needs care about order, which CMD already takes.
            if (@($ops.Kind | Select-Object -Unique).Count -gt 1) { return & $toCmd }
            $parts = @(); $from = 0
            foreach ($op in $ops) {
                $parts += $text.Substring($from, $op.Extent.StartOffset - $from).Trim()
                $from = $op.Extent.EndOffset
            }
            $parts += $text.Substring($from).Trim()
            if ($parts -contains '') { return }
            $test = if ($ops[0].Kind -eq 'AndAnd') { '$?' } else { '-not $?' }
            return ($parts -join "; if ($test) { ") + (' }' * $ops.Count)
        }
    }

    # Commands that only exist in Unix shells, and Unix flags on PowerShell aliases.
    $commands = @($ast.FindAll({ param($n) $n -is [Management.Automation.Language.CommandAst] }, $true))
    if (-not $commands.Count) { return }
    $name = $commands[0].GetCommandName()
    if (-not $name) { return }
    $found = __RicochetCommand $name
    if (-not $found) {
        if ($name -in 'awk', 'basename', 'chmod', 'cut', 'df', 'diff', 'dirname', 'du', 'env', 'file', 'grep', 'head', 'less', 'ln',
            'md5sum', 'nl', 'printf', 'sed', 'seq', 'sha256sum', 'source', 'tail', 'tr', 'touch', 'uname', 'uniq', 'wc', 'which', 'xargs') {
            return & $toBash
        }
        return
    }
    if ($found.CommandType -eq 'Alias' -and $name -in 'ls', 'cat', 'cp', 'mv', 'rm', 'ps', 'curl', 'wget', 'sort', 'tee', 'diff', 'kill', 'sleep') {
        $known = @($found.ResolvedCommand.Parameters.Values | ForEach-Object { $_.Name; $_.Aliases })
        foreach ($e in $commands[0].CommandElements) {
            if ($e -isnot [Management.Automation.Language.CommandParameterAst]) { continue }
            $p = $e.ParameterName
            if (($name -eq 'ls' -and $p -cin 'a', 'l') -or ($name -in 'curl', 'wget' -and $p.Length -eq 1) -or -not ($known -like ([Management.Automation.WildcardPattern]::Escape($p) + '*'))) {
                if ($name -in 'curl', 'wget') {
                    if (__RicochetCommand "$name.exe") { return "$name.exe" + $text.Substring($name.Length) }
                    return
                }
                return & $toBash
            }
        }
    }
}

# Whether a replacement could delete or overwrite something. Errs towards yes.
function global:__RicochetRisky([string]$Line) {
    $Line -match '>|(^|[\s|;&({''"])(rm|del|erase|rd|rmdir|mv|move|cp|copy|ren|dd|shred|tee|format|mklink|kill|clear-\S+|remove-item(?! env:)|set-\S+|stop-\S+|move-\S+|copy-\S+)($|[\s;&|)''"/])|--force|--hard|-delete'
}

# --- Enter --------------------------------------------------------------------

function global:__RicochetMode {
    try { [IO.File]::ReadAllText("$env:RICOCHET_SESSION\mode").Trim() } catch { 'suggest' }
}

if (Get-Module PSReadLine) {
    $global:__RicochetBound = Get-PSReadLineKeyHandler | Where-Object { $_.Key -eq 'Enter' } | Select-Object -First 1
    # A custom Enter key from your profile wins.
    if (-not $global:__RicochetBound -or $global:__RicochetBound.Function -in 'AcceptLine', 'ValidateAndAcceptLine') {
        Set-PSReadLineKeyHandler -Key Enter -BriefDescription RicochetEnter -Description 'Run the line, checking first that it belongs to this shell' -ScriptBlock {
            param($key, $arg)
            try {
                $mode = __RicochetMode
                if ($mode -ne 'off') {
                    $line = $null; $cursor = $null; $new = $null
                    [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$cursor)
                    # Bringing the original back and pressing Enter again runs it as typed.
                    if ($line -cne $global:__RicochetShown) { $new = __RicochetCheck $line }
                    if ($new) {
                        $global:__RicochetShown = $line
                        [Microsoft.PowerShell.PSConsoleReadLine]::Replace(0, $line.Length, $new)
                        if ($mode -ne 'auto' -or (__RicochetRisky $new)) { return }
                    }
                }
            } catch { }
            $global:__RicochetShown = $null
            if ($global:__RicochetBound.Function -eq 'ValidateAndAcceptLine') {
                [Microsoft.PowerShell.PSConsoleReadLine]::ValidateAndAcceptLine($key, $arg)
            } else {
                [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine($key, $arg)
            }
        }
    }
}

# Marks the moment a line starts to run, so Ricochet knows the shell is busy.
if (Test-Path Function:\PSConsoleHostReadLine) {
    $global:__RicochetReadLine = $function:PSConsoleHostReadLine
    function global:PSConsoleHostReadLine {
        # Must come first: PSReadLine looks at whether the last command worked.
        $line = & $global:__RicochetReadLine
        [Console]::Write("$([char]27)]133;C$([char]27)\")
        $line
    }
}
