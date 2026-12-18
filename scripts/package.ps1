# Builds a release into dist\Ricochet, ready to run or zip.
param([ValidateSet('x64', 'arm64')][string]$Arch = 'x64')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$target = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }[$Arch]

& "$PSScriptRoot\fetch-conpty.ps1"
# The C runtime is linked in, so nothing else needs installing.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --target $target -p ricochet --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE) { throw 'build failed' }

$out = "$root\dist\Ricochet"
New-Item -ItemType Directory -Force "$out\shell" | Out-Null
# Windows does not let a running program be overwritten, but does let it be
# renamed, so an open Ricochet can stay open. It keeps running the old version.
Remove-Item "$out\*.old" -ErrorAction Ignore
foreach ($file in @(Get-Item "$root\target\$target\release\ricochet.exe") + @(Get-ChildItem "$root\vendor\conpty\$Arch" -File)) {
    $to = "$out\$($file.Name)"
    if ((Test-Path $to) -and (Get-FileHash $to).Hash -eq (Get-FileHash $file.FullName).Hash) { continue }
    try { Copy-Item $file.FullName $to } catch {
        Move-Item $to "$to.$([DateTime]::Now.Ticks).old"
        Copy-Item $file.FullName $to
    }
}
Copy-Item "$root\shell\*" "$out\shell"
Get-ChildItem $root -File | Where-Object Name -like 'LICENSE*' | Copy-Item -Destination $out
Get-ChildItem $root -File | Where-Object Name -eq 'THIRD-PARTY-NOTICES.md' | Copy-Item -Destination $out
Copy-Item "$PSScriptRoot\install.ps1" $out
"Built $out"
