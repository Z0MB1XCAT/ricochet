# Downloads the pinned Microsoft ConPTY pair into vendor\conpty.
# conpty.dll and OpenConsole.exe must always come from the same package.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$version = '1.25.261109001'
$sha256 = '3d77f535df848e44225c2a8912ac844fecb23f3057732b639f3034b587496f09'

$out = Join-Path $PSScriptRoot '..\vendor\conpty'
$stamp = Join-Path $out 'version.txt'
if ((Test-Path $stamp) -and (Get-Content $stamp) -eq $version) { "ConPTY $version already present"; return }

$id = 'microsoft.windows.console.conpty'
$zip = Join-Path ([IO.Path]::GetTempPath()) "$id.$version.zip"
Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/$id/$version/$id.$version.nupkg" -OutFile $zip -UseBasicParsing
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash
if ($actual -ne $sha256) { throw "ConPTY package hash mismatch: $actual" }

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    foreach ($arch in 'x64', 'arm64') {
        $dir = New-Item -ItemType Directory -Force (Join-Path $out $arch)
        foreach ($name in "runtimes/win-$arch/native/conpty.dll", "build/native/runtimes/$arch/OpenConsole.exe") {
            $entry = $archive.GetEntry($name)
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $dir.FullName $entry.Name), $true)
        }
    }
} finally { $archive.Dispose() }
Remove-Item $zip
Set-Content $stamp $version
"ConPTY $version ready"
