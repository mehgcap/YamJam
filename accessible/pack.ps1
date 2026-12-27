# Builds YamJam and packs the portable download, target\accessible-release\YamJam.zip.
# release.ps1 and GitHub (.github/workflows/yamjam.yml) both use it.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
    cargo build --release --locked --features wx-ui --config .cargo/share.toml
    if ($LASTEXITCODE) { throw 'The build failed.' }

    $out = "$root\target\accessible-release"
    if (Test-Path $out) { Remove-Item -Recurse -Force $out }
    $files = (New-Item -ItemType Directory "$out\files").FullName
    Copy-Item 'target\share\release\ytm-rs.exe' "$files\YamJam.exe"
    Copy-Item "$PSScriptRoot\portable.txt", 'README.md', 'LICENSE' $files
    # At the top of the zip, not in a folder: an update is unpacked over the app's own.
    Compress-Archive "$files\*" "$out\YamJam.zip"
} finally {
    Pop-Location
}
