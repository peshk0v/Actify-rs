param(
    [Parameter(Mandatory = $true)]
    [string[]]$Files
)

$ErrorActionPreference = 'Stop'

$certificate = $env:WINDOWS_CERTIFICATE
$password = $env:WINDOWS_CERTIFICATE_PASSWORD

if ([string]::IsNullOrWhiteSpace($certificate)) {
    Write-Host 'WINDOWS_CERTIFICATE is not configured; skipping code signing.'
    exit 0
}

$signtool = Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Filter 'signtool.exe' -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
    Sort-Object FullName -Descending |
    Select-Object -First 1

if (-not $signtool) {
    throw 'signtool.exe not found. Install the Windows SDK signing tools.'
}

$pfx = Join-Path $env:RUNNER_TEMP 'actify-code-signing.pfx'
try {
    [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($certificate))
    foreach ($file in $Files) {
        $path = [IO.Path]::GetFullPath((Join-Path (Get-Location) $file))
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "File to sign not found: $path"
        }
        & $signtool.FullName sign /fd SHA256 /f $pfx /p $password /tr 'http://timestamp.digicert.com' /td SHA256 $path
        if ($LASTEXITCODE -ne 0) {
            throw "signtool failed for $path with exit code $LASTEXITCODE"
        }
        Write-Host "Signed: $path"
    }
}
finally {
    if (Test-Path -LiteralPath $pfx) {
        Remove-Item -LiteralPath $pfx -Force
    }
}
