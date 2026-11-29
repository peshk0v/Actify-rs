<#
Восстанавливает кириллицу в UTF-8 файлах, дважды испорченных проходом через cp1251→UTF-8.

Повреждение идемпотентно: каждая кириллическая буква превращалась в 2–3 символизма
(«С» → «РЎ» → «Р ВЎ» → …), причём байты мусора случайно сложились в валидный UTF-8
разной глубины. Поэтому для каждой строки подбирается такой порядок декодирования
(UTF-8 → cp1252 → cp1251) повторно N раз, который даёт больше осмысленной кириллицы
и меньше «мусорных» символов.

Запуск: powershell -ExecutionPolicy Bypass -File scripts\repair-mojibake.ps1 -Paths ui\app.slint [-DryRun]
#>
param(
    [string[]]$Paths,
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"

$utf8 = [System.Text.UTF8Encoding]::new($false, $true)
$cp1251 = [System.Text.Encoding]::GetEncoding(1251)
$cp1252 = [System.Text.Encoding]::GetEncoding(1252)

function Measure-Quality([string]$text) {
    $cyrillic = 0
    $noise = 0
    foreach ($ch in $text.ToCharArray()) {
        $c = [int]$ch
        if ($c -ge 0x0410 -and $c -le 0x044F) { $cyrillic++ }
        elseif ($c -eq 0x0401 -or $c -eq 0x0451) { $cyrillic++ }
        elseif ($c -eq 0x2116) { }
        elseif ($c -eq 0x20AC -or $c -eq 0x2122 -or $c -eq 0x2026 -or $c -eq 0x2030 -or $c -eq 0x2039 -or $c -eq 0x203A) { $noise += 2 }
        elseif ($c -ge 0x2013 -and $c -le 0x201E) { $noise += 2 }
        elseif ($c -eq 0x00AB -or $c -eq 0x00BB -or $c -eq 0x2014) { }
        elseif ($c -ge 0x80 -and $c -le 0xFF) { $noise++ }
        elseif ($c -gt 0xFF) { $noise += 3 }
    }
    return @{ Cyrylic = $cyrillic; Noise = $noise }
}

function Decode-Chain([string]$text) {
    try {
        $bytes = $utf8.GetBytes($text)
        $raw = [System.Text.Encoding]::GetEncoding(28591).GetString($bytes)
        $asCp1251 = $cp1251.GetString($bytes)
        $asCp1252 = $cp1252.GetString($bytes)
    } catch {
        return $null
    }
    return @($asCp1251, $asCp1252)
}

function Repair-Line([string]$line) {
    $best = $line
    $bestScore = Measure-Quality $line
    $current = $line
    for ($round = 1; $round -le 4; $round++) {
        $next = @()
        foreach ($candidate in (Decode-Chain $current)) {
            if ($null -ne $candidate) { $next += $candidate }
        }
        if ($next.Count -eq 0) { break }
        $improved = $false
        foreach ($candidate in $next) {
            $score = Measure-Quality $candidate
            if (($score.Cyrylic - $score.Noise) -gt ($bestScore.Cyrylic - $bestScore.Noise)) {
                $best = $candidate
                $bestScore = $score
                $current = $candidate
                $improved = $true
            }
        }
        if (-not $improved) { break }
    }
    if ($best -ne $line) {
        $after = Measure-Quality $best
        return @{ Text = $best; Score = ($after.Cyrylic - $after.Noise); Changed = $true }
    }
    return @{ Text = $line; Score = ($bestScore.Cyrylic - $bestScore.Noise); Changed = $false }
}

foreach ($path in $Paths) {
    $full = (Resolve-Path $path).Path
    $lines = [System.IO.File]::ReadAllLines($full, [System.Text.Encoding]::UTF8)
    $changed = 0
    for ($i = 0; $i -lt $lines.Length; $i++) {
        $line = $lines[$i]
        $hasHigh = $false
        foreach ($ch in $line.ToCharArray()) { if ([int][char]$ch -ge 0x80) { $hasHigh = $true; break } }
        if (-not $hasHigh) { continue }
        $result = Repair-Line $line
        if ($result.Changed) {
            $lines[$i] = $result.Text
            $changed++
        }
    }
    if ($DryRun) {
        Write-Output ("WOULD FIX {0} lines in {1}" -f $changed, $path)
        continue
    }
    $text = ($lines -join "`n") + "`n"
    [System.IO.File]::WriteAllText($full, $text, [System.Text.UTF8Encoding]::new($false))
    Write-Output ("FIXED {0} lines in {1}" -f $changed, $path)
}
