# Installs Ricochet for the current user. Needs no administrator rights.
#
#   install.ps1                     Start menu, "Open in Ricochet" in Explorer
#   install.ps1 -DefaultTerminal    Also shows console programs started elsewhere
#   install.ps1 -Uninstall          Undoes all of it. Your settings are kept.
param([switch]$DefaultTerminal, [switch]$Uninstall)
$ErrorActionPreference = 'Stop'

$target = "$env:LOCALAPPDATA\Programs\Ricochet"
$exe = "$target\ricochet.exe"
$shortcut = "$([Environment]::GetFolderPath('Programs'))\Ricochet.lnk"
$classes = 'HKCU:\Software\Classes'
$verbs = "$classes\Directory\shell\Ricochet", "$classes\Directory\Background\shell\Ricochet", "$classes\Drive\shell\Ricochet"
# Must match crates/ricochet-platform/src/handoff.rs.
$class = '{7B0C3E52-9D4F-4E0B-A6A1-52C0C1E7A9D3}'
$appPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\ricochet.exe'
$listing = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Ricochet'
$saved = 'HKCU:\Software\Ricochet'
$startup = 'HKCU:\Console\%%Startup'
# Windows Terminal's console host. It comes with Windows 11.
$console = '{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}'

function Set-Key([string]$Path, [hashtable]$Values) {
    if (-not (Test-Path -LiteralPath $Path)) { New-Item -Path $Path -Force | Out-Null }
    foreach ($name in $Values.Keys) { Set-ItemProperty -LiteralPath $Path -Name $name -Value $Values[$name] }
}

function Get-Value([string]$Path, [string]$Name) {
    if (Test-Path -LiteralPath $Path) { (Get-Item -LiteralPath $Path).GetValue($Name) }
}

# Gives back the default terminal, unless something else was chosen since.
function Restore-DefaultTerminal {
    if ((Get-Value $startup 'DelegationTerminal') -eq $class) {
        foreach ($name in 'DelegationConsole', 'DelegationTerminal') {
            $old = Get-Value $saved $name
            if ($old) { Set-ItemProperty -LiteralPath $startup -Name $name -Value $old }
            else { Remove-ItemProperty -LiteralPath $startup -Name $name -ErrorAction Ignore }
        }
    }
}

$running = Get-Process ricochet, OpenConsole -ErrorAction Ignore | Where-Object { $_.Path -like "$target\*" }
if ($running) { throw 'Ricochet is running. Close all its windows and try again.' }

if ($Uninstall) {
    Restore-DefaultTerminal
    foreach ($path in $verbs + "$classes\CLSID\$class", $appPath, $listing, $saved, $shortcut) {
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Recurse -Force }
    }
    if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Recurse -Force }
    'Ricochet is uninstalled.'
    return
}

# Beside this script in a download, and in dist after a build.
$source = @($PSScriptRoot, "$(Split-Path $PSScriptRoot)\dist\Ricochet") |
    Where-Object { Test-Path "$_\ricochet.exe" } | Select-Object -First 1
if (-not $source) { throw 'ricochet.exe was not found. Run scripts\package.ps1 first.' }
if ($DefaultTerminal -and -not (Test-Path "Registry::HKEY_CLASSES_ROOT\PackagedCom\ClassIndex\$console")) {
    throw 'Being the default terminal needs Windows Terminal installed. Run this again without -DefaultTerminal.'
}

if ((Resolve-Path $source).Path -ne $target) {
    New-Item -ItemType Directory -Force $target | Out-Null
    Copy-Item "$source\*" $target -Recurse -Force -Exclude *.old
}

$link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
$link.TargetPath = $exe
$link.WorkingDirectory = $env:USERPROFILE
$link.Description = 'Terminal'
$link.Save()

foreach ($verb in $verbs) {
    Set-Key $verb @{ '(default)' = 'Open in Ricochet'; Icon = $exe }
    Set-Key "$verb\command" @{ '(default)' = "`"$exe`" -d `"%V`"" }
}
Set-Key $appPath @{ '(default)' = $exe }
Set-Key $listing @{
    DisplayName = 'Ricochet'; DisplayIcon = $exe; InstallLocation = $target; Publisher = 'Ricochet contributors'
    DisplayVersion = (Get-Item $exe).VersionInfo.ProductVersion; NoModify = 1; NoRepair = 1
    # Copied away first, because it deletes the folder it is in.
    UninstallString = "powershell.exe -NoProfile -ExecutionPolicy Bypass -Command `"Copy-Item '$target\install.ps1' '$env:TEMP\ricochet-uninstall.ps1'; & '$env:TEMP\ricochet-uninstall.ps1' -Uninstall; Start-Sleep 2`""
}

if ($DefaultTerminal) {
    Set-Key "$classes\CLSID\$class" @{ '(default)' = 'Ricochet' }
    Set-Key "$classes\CLSID\$class\LocalServer32" @{ '(default)' = "`"$exe`"" }
    if ((Get-Value $startup 'DelegationTerminal') -ne $class) {
        Set-Key $saved @{}
        foreach ($name in 'DelegationConsole', 'DelegationTerminal') {
            Remove-ItemProperty -LiteralPath $saved -Name $name -ErrorAction Ignore
            $old = Get-Value $startup $name
            if ($old) { Set-ItemProperty -LiteralPath $saved -Name $name -Value $old }
        }
    }
    Set-Key $startup @{ DelegationConsole = $console; DelegationTerminal = $class }
}
"Ricochet is installed. Find it in the Start menu$(if ($DefaultTerminal) { '. It is now the default terminal' })."
