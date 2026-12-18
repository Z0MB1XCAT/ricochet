# Runs the line saved by Ricochet, then writes a small .cmd file that applies
# the folder and any changed variables to the CMD prompt that asked.
$__r = @{ Env = @{}; Code = 0; Done = $false; Dir = $env:RICOCHET_SESSION }
foreach ($__e in [Environment]::GetEnvironmentVariables().GetEnumerator()) { $__r.Env[$__e.Key] = $__e.Value }
try {
    $global:LASTEXITCODE = 0
    . ([ScriptBlock]::Create([IO.File]::ReadAllText("$($__r.Dir)\line.txt")))
    $__ok = $?
    $__r.Code = if ($LASTEXITCODE) { $LASTEXITCODE } elseif ($__ok) { 0 } else { 1 }
    $__r.Done = $true
} catch {
    $__r.Code = 1
    $__r.Done = $true
    $_ | Out-Default
} finally {
    $out = New-Object Collections.Generic.List[string]
    $out.Add('@echo off')
    # A .cmd file cannot hold these, so such values are left alone.
    $safe = { param($t) $t -notmatch '["\r\n]' }
    $cwd = (Get-Location -PSProvider FileSystem).ProviderPath
    if (& $safe $cwd) { $out.Add('cd /d "' + $cwd.Replace('%', '%%') + '"') }
    $now = [Environment]::GetEnvironmentVariables()
    foreach ($k in $now.Keys) {
        if ($k -notlike 'RICOCHET_*' -and $k -notmatch '[=%]' -and $__r.Env[$k] -cne $now[$k] -and (& $safe $now[$k])) {
            $out.Add('set "' + $k + '=' + $now[$k].Replace('%', '%%') + '"')
        }
    }
    foreach ($k in $__r.Env.Keys) {
        if (-not $now.Contains($k) -and $k -notmatch '[=%"]') { $out.Add('set "' + $k + '="') }
    }
    # An `exit` here would discard a table PowerShell is still laying out, so the
    # code travels in the file. A line that exits by itself sets its own.
    if ($__r.Done) { $out.Add("set RICOCHET_CODE=$($__r.Code)") }
    # Without a byte order mark, which CMD would try to run.
    [IO.File]::WriteAllText("$($__r.Dir)\state.cmd", ($out -join "`r`n") + "`r`n")
}
