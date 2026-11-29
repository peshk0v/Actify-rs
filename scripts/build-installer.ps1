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
$setup = Join-Path $output "Actify-rs-$version-x64-Setup.exe"

foreach ($name in @('actify-rs.exe', 'actify-updater.exe')) {
    $candidate = Join-Path $binary $name
    if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) {
        throw "Required binary not found: $candidate (run cargo build --release --bins)"
    }
}

$makensis = @(
    (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'),
    (Join-Path $env:ProgramFiles 'NSIS\makensis.exe')
) | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1

if (-not $makensis) {
    $command = Get-Command makensis -ErrorAction SilentlyContinue
    if ($command) { $makensis = $command.Source }
}
if (-not $makensis) {
    throw 'makensis not found. Install NSIS 3.x (choco install nsis) or add it to PATH.'
}

# NSIS требует четыре числовых компонента; prerelease-суффикс не входит.
$numbers = ($version -split '[-+]')[0].Split('.')
$quad = '{0}.{1}.{2}.0' -f $numbers[0], $numbers[1], $numbers[2]

New-Item -ItemType Directory -Path $output -Force | Out-Null
if (Test-Path -LiteralPath $setup) { Remove-Item -LiteralPath $setup -Force }

& $makensis `
    "/DVERSION=$version" `
    "/DVERSION_QUAD=$quad" `
    "/DSOURCE_DIR=$binary" `
    "/DPROJECT_ROOT=$root" `
    "/DOUT_FILE=$setup" `
    (Join-Path $root 'installer\actify-rs.nsi')

if ($LASTEXITCODE -ne 0) {
    throw "makensis failed with exit code $LASTEXITCODE"
}
if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) {
    throw "Setup.exe was not produced: $setup"
}

Write-Host "Installer: $setup"
