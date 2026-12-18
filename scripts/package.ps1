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

# The licence texts of the Rust libraries in the program, each text once.
$manifest = "$root\Cargo.toml"
$used = cargo tree --locked --manifest-path $manifest -p ricochet -e normal --target $target --prefix none --format '{p}' |
    ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
if ($LASTEXITCODE) { throw 'cargo tree failed' }
$packages = (cargo metadata --locked --format-version 1 --manifest-path $manifest --filter-platform $target | ConvertFrom-Json).packages |
    Where-Object { $_.source -and $used -contains "$($_.name) v$($_.version)" } | Sort-Object name, version
if (-not $packages) { throw 'no libraries found' }
$texts = [ordered]@{}
foreach ($package in $packages) {
    foreach ($file in Get-ChildItem (Split-Path $package.manifest_path) -File | Where-Object Name -match '^(licen[sc]e|copying|notice|unlicense)') {
        $text = ([IO.File]::ReadAllText($file.FullName) -replace "`r`n", "`n").Trim()
        if (-not $texts.Contains($text)) { $texts[$text] = @() }
        $texts[$text] += "$($package.name) $($package.version)"
    }
}
$parts = @("Rust libraries in ricochet.exe. The standard library is also in there: https://github.com/rust-lang/rust`n")
$parts += $packages | ForEach-Object { "$($_.name) $($_.version), $($_.license), $($_.repository)" }
$parts += foreach ($text in $texts.Keys) { "`n$('-' * 78)`n$(($texts[$text] | Select-Object -Unique) -join ', ')`n`n$text" }
[IO.File]::WriteAllText("$out\LICENSES-RUST.txt", ($parts -join "`n") + "`n")
"Built $out"
