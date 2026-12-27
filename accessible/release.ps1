# Makes a release of YamJam: builds it, packs the portable download and signs it,
# into target\accessible-release. With GitHub's gh installed, -Draft also puts them in a
# draft release, to be looked over and published on the website.
#
#   pwsh accessible\release.ps1 [-Key <file>] [-Draft]
#
# Before it: put the new version in accessible\version.txt, commit, and push.
#
# A release is tagged with its version alone, "1.0.1": tags that start with a "v" set off
# the original's release workflow. Its files keep their names in every release, as the
# app's updater looks for them by name.
param(
    # The private key: never in this repository, and nobody else's to have.
    [string]$Key = (Join-Path $HOME '.minisign\minisign2.key'),
    [switch]$Draft
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$name = 'YamJam'
$repo = 'mehgcap/YamJam'

function Assert-Ran([string]$What) { if ($LASTEXITCODE) { throw "$What failed." } }

$version = (Get-Content "$PSScriptRoot\version.txt" -Raw).Trim()
$public = "$(Get-Content "$PSScriptRoot\update-key.txt" -Raw)".Trim()
if (-not $public) { throw 'accessible\update-key.txt is empty: put the public key in it first.' }
if (-not (Test-Path $Key)) { throw "There's no private key at $Key." }
# Last.fm's API key goes into the program, from the environment or from the user's own
# variables, which a window opened before they were set doesn't have. Without one, which
# takes a paid Last.fm subscription to get, the app doesn't show Last.fm at all.
foreach ($var in 'YTM_LASTFM_API_KEY', 'YTM_LASTFM_API_SECRET') {
    if (-not [Environment]::GetEnvironmentVariable($var)) { [Environment]::SetEnvironmentVariable($var, [Environment]::GetEnvironmentVariable($var, 'User')) }
}
if (-not ($env:YTM_LASTFM_API_KEY -and $env:YTM_LASTFM_API_SECRET)) { Write-Host 'No Last.fm key: this release leaves Last.fm out.' }
if (-not (Get-Command minisign -ErrorAction SilentlyContinue)) { throw 'minisign is not installed: winget install jedisct1.minisign' }

Push-Location $root
try {
    # What's released has to be what's in the repository: the license asks for its source.
    if (git status --porcelain) { throw 'There are uncommitted changes.' }
    git fetch --quiet origin
    Assert-Ran 'git fetch'
    if (-not (git branch --remotes --contains HEAD --list 'origin/*')) { throw "The last commit isn't on GitHub yet: push it first." }

    cargo build --release --locked --features wx-ui
    Assert-Ran 'The build'

    $out = "$root\target\accessible-release"
    if (Test-Path $out) { Remove-Item -Recurse -Force $out }
    $files = (New-Item -ItemType Directory "$out\files").FullName
    Copy-Item 'target\release\ytm-rs.exe' "$files\$name.exe"
    Copy-Item "$PSScriptRoot\portable.txt", 'README.md', 'LICENSE' $files
    # At the top of the zip, not in a folder: an update is unpacked over the app's own.
    $zip = "$out\$name.zip"
    Compress-Archive "$files\*" $zip

    Write-Host 'Signing. Type the password of your key when asked.'
    # Named here, as minisign 2 would call it .minisig2, which the app's updater doesn't look for.
    minisign -S -s $Key -x "$zip.minisig" -m $zip -t "$name $version"
    Assert-Ran 'Signing'
    # As the app will check it: another key's signature would leave every copy unable to update.
    minisign -V -q -P $public -x "$zip.minisig" -m $zip
    Assert-Ran "Checking the signature against accessible\update-key.txt"

    if ($Draft) {
        gh release create $version $zip "$zip.minisig" --repo $repo --target (git rev-parse HEAD) --title "YamJam $version" --generate-notes --draft
        Assert-Ran 'Making the draft release'
        Write-Host "Draft made. Write what's new in it and publish it: https://github.com/$repo/releases"
    } else {
        Write-Host "Version $version is ready. Attach both of these to a release tagged $version`:"
        Write-Host "  $zip"
        Write-Host "  $zip.minisig"
    }
} finally {
    Pop-Location
}
