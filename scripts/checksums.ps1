param(
    [string]$Directory = 'dist',
    [string]$Output = 'checksums.txt'
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$source = [IO.Path]::GetFullPath((Join-Path $root $Directory))
$target = [IO.Path]::GetFullPath((Join-Path $source $Output))

if (-not (Test-Path -LiteralPath $source -PathType Container)) {
    throw "Artifact directory not found: $source"
}

$artifacts = Get-ChildItem -LiteralPath $source -File |
    Where-Object { $_.Extension -in @('.exe', '.zip') } |
    Sort-Object Name

if (-not $artifacts) {
    throw "No .exe or .zip artifacts in $source"
}

$lines = foreach ($artifact in $artifacts) {
    $hash = (Get-FileHash -LiteralPath $artifact.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $($artifact.Name)"
}

[IO.File]::WriteAllText($target, ($lines -join "`n") + "`n", (New-Object Text.UTF8Encoding($false)))
Write-Host "Checksums: $target"
