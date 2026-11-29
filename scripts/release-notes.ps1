param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$Changelog = 'CHANGELOG.md',
    [string]$Output = 'release-notes.md'
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$version = $Version.Trim().TrimStart('v')
if ($version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$') {
    throw "Invalid version: $Version"
}

$changelogPath = [IO.Path]::GetFullPath((Join-Path $root $Changelog))
$outputPath = [IO.Path]::GetFullPath((Join-Path $root $Output))

$body = $null
if (Test-Path -LiteralPath $changelogPath -PathType Leaf) {
    # Явно UTF-8: PowerShell 5.1 иначе читает файл без BOM как ANSI и портит кириллицу.
    $lines = [IO.File]::ReadAllLines($changelogPath, [Text.Encoding]::UTF8)
    $start = -1
    for ($index = 0; $index -lt $lines.Count; $index++) {
        if ($lines[$index] -match "^##\s+\[$([regex]::Escape($version))\]") {
            $start = $index + 1
            break
        }
    }
    if ($start -ge 0) {
        $end = $lines.Count
        for ($index = $start; $index -lt $lines.Count; $index++) {
            if ($lines[$index] -match '^##\s+\[') {
                $end = $index
                break
            }
        }
        $section = $lines[$start..($end - 1)] -join "`n"
        if ($section.Trim().Length -gt 0) {
            $body = $section.Trim()
        }
    }
}

if (-not $body) {
    $body = @"
Changes in this release are documented in the commit history:
https://github.com/peshk0v/Actify-rs/commits/master
"@
}

$downloads = @"

## Downloads

- ``Actify-rs-$version-x64-Setup.exe`` - per-user Windows installer (no administrator rights).
- ``Actify-rs-$version-win-x64-portable.zip`` - portable build (extract and run ``actify-rs.exe``).
- ``checksums.txt`` - SHA-256 checksums for both archives.

> Actify-rs is a Rust rework of Actify by goshkow and is distributed under the MIT License.
"@

$content = "# Actify-rs $version`n`n$body`n$downloads"
[IO.File]::WriteAllText($outputPath, $content, (New-Object Text.UTF8Encoding($false)))
Write-Host "Release notes: $outputPath"
