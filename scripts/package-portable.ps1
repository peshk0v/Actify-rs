param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$BinaryDir = 'target\release',
    [string]$OutputDir = 'dist'
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$version = $Version.Trim().TrimStart('v')
if ($version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$') {
    throw "Invalid version: $Version"
}

$binary = [IO.Path]::GetFullPath((Join-Path $root $BinaryDir))
$output = [IO.Path]::GetFullPath((Join-Path $root $OutputDir))
$stage = Join-Path $output "Actify-rs-$version-win-x64-portable"
$archive = Join-Path $output "Actify-rs-$version-win-x64-portable.zip"

$files = @(
    @{ Source = (Join-Path $binary 'actify-rs.exe'); Name = 'actify-rs.exe' },
    @{ Source = (Join-Path $binary 'actify-updater.exe'); Name = 'actify-updater.exe' },
    @{ Source = (Join-Path $root 'LICENSE'); Name = 'LICENSE' },
    @{ Source = (Join-Path $root 'README.md'); Name = 'README.md' }
)

foreach ($file in $files) {
    if (-not (Test-Path -LiteralPath $file.Source -PathType Leaf)) {
        throw "Required file not found: $($file.Source)"
    }
}

New-Item -ItemType Directory -Path $output -Force | Out-Null
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive -Force }
New-Item -ItemType Directory -Path $stage -Force | Out-Null

foreach ($file in $files) {
    Copy-Item -LiteralPath $file.Source -Destination (Join-Path $stage $file.Name)
}

Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $archive -CompressionLevel Optimal
Remove-Item -LiteralPath $stage -Recurse -Force

Write-Host "Portable ZIP: $archive"
