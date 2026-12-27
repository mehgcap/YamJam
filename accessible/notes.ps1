# Gives the notes of the version in version.txt, from notes.md: what the release says, and
# what people are shown when the app offers it. Fails if they're for another version, or if
# the tag given is.
param([string]$Tag)
$ErrorActionPreference = 'Stop'
$version = (Get-Content "$PSScriptRoot\version.txt" -Raw).Trim()
if ($Tag -and $Tag -cne "v$version") { throw "The tag is $Tag, but accessible\version.txt says $version." }
$first, $rest = Get-Content "$PSScriptRoot\notes.md"
if ($first.Trim() -cne "# $version") { throw "accessible\notes.md starts with '$first', not '# $version': write this version's notes." }
$notes = ($rest -join "`n").Trim()
if (-not $notes) { throw 'accessible\notes.md has no notes in it.' }
$notes
