# Signs and publishes a release of YamJam that GitHub has built.
#
#   pwsh accessible\release.ps1 [-Key <file>] [-Local]
#
# Before it: put the new version in accessible\version.txt and what's new in
# accessible\notes.md, commit, push, and push a tag of "v" and the version, "v1.0.1".
# GitHub then tests it, builds it and makes a draft release (.github/workflows/yamjam.yml).
# This gets the download from there, signs it, and publishes it once you say so.
#
# -Local builds and signs it on this computer instead, for when GitHub can't, and leaves
# the files to be attached to a release by hand.
#
# The files keep their names in every release, as the app's updater looks for them by name.
param(
    # The private key: never in this repository, and nobody else's to have.
    [string]$Key = (Join-Path $HOME '.minisign\minisign2.key'),
    [switch]$Local
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$repo = 'mehgcap/YamJam'

function Assert-Ran([string]$What) { if ($LASTEXITCODE) { throw "$What failed." } }

$version = (Get-Content "$PSScriptRoot\version.txt" -Raw).Trim()
$tag = "v$version"
$public = "$(Get-Content "$PSScriptRoot\update-key.txt" -Raw)".Trim()
if (-not (Test-Path $Key)) { throw "There's no private key at $Key." }
if (-not (Get-Command minisign -ErrorAction SilentlyContinue)) { throw 'minisign is not installed: winget install jedisct1.minisign' }
if (-not $Local) {
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { throw "GitHub's gh is not installed: winget install GitHub.cli" }
    gh auth status *> $null
    if ($LASTEXITCODE) { throw 'gh is not signed in to GitHub: gh auth login' }
}

Push-Location $root
try {
    $out = "$root\target\accessible-release"
    $zip = "$out\YamJam.zip"
    if ($Local) {
        # What's released has to be what's in the repository: the license asks for its source.
        if (git status --porcelain) { throw 'There are uncommitted changes.' }
        git fetch --quiet origin
        Assert-Ran 'git fetch'
        if (-not (git branch --remotes --contains HEAD --list 'origin/*')) { throw "The last commit isn't on GitHub yet: push it first." }
        & "$PSScriptRoot\pack.ps1"
    } else {
        # The commit the tag is on here, not what GitHub says it is.
        $commit = git rev-parse --verify --quiet "refs/tags/$tag^{commit}"
        if (-not $commit) { throw "There's no tag $tag here. Tag the version and push the tag first." }
        $release = gh release view $tag --repo $repo --json isDraft,body 2>$null | ConvertFrom-Json
        if (-not $release) { throw "GitHub has no draft of $tag. It may still be building, or have failed: https://github.com/$repo/actions" }
        if (-not $release.isDraft) { throw "$tag is published already." }

        if (Test-Path $out) { Remove-Item -Recurse -Force $out }
        $null = New-Item -ItemType Directory $out
        Write-Host "Downloading $tag."
        gh release download $tag --repo $repo --pattern YamJam.zip --dir $out
        Assert-Ran 'The download'
        # Signing vouches for the file to every copy out there, so it has to be the one the
        # workflow built, from that commit, and not one put in the draft since.
        gh attestation verify $zip --repo $repo --signer-workflow "$repo/.github/workflows/yamjam.yml" --source-ref "refs/tags/$tag" --source-digest $commit *> "$out\origin.txt"
        if ($LASTEXITCODE) { throw "This file can't be shown to come from the commit tagged $tag, so it was not signed. What gh said is in $out\origin.txt" }
        Write-Host "GitHub built this file from the commit tagged $tag."
    }

    Write-Host 'Signing. Type the password of your key when asked.'
    # Named here, as minisign 2 would call it .minisig2, which the app's updater doesn't look for.
    minisign -S -s $Key -x "$zip.minisig" -m $zip -t "YamJam $version"
    Assert-Ran 'Signing'
    # As the app will check it: another key's signature would leave every copy unable to update.
    minisign -V -q -P $public -x "$zip.minisig" -m $zip
    Assert-Ran 'Checking the signature against accessible\update-key.txt'

    if ($Local) {
        Write-Host "Version $version is ready. Attach both of these to a release tagged $tag`:"
        Write-Host "  $zip"
        Write-Host "  $zip.minisig"
        return
    }

    gh release upload $tag "$zip.minisig" --repo $repo --clobber
    Assert-Ran 'Uploading the signature'
    Write-Host "YamJam $version is signed. Its notes:"
    Write-Host $release.body
    Write-Host "To try it first, unzip $zip into a new folder."
    # Asked again after anything else: a key pressed too many at the password is no answer.
    do { $answer = "$(Read-Host 'Publish it now? Type yes to publish, or no to leave it as a draft')".Trim() } until ($answer -in 'yes', 'y', 'no', 'n')
    if ($answer -notin 'yes', 'y') {
        Write-Host "Not published. Run this again when you're ready, or publish the draft at https://github.com/$repo/releases"
        return
    }
    gh release edit $tag --repo $repo --draft=false --latest
    Assert-Ran 'Publishing'
    Write-Host "Published: https://github.com/$repo/releases/tag/$tag"
} finally {
    Pop-Location
}
