#Requires -Version 5.1
<#
.SYNOPSIS
    Офлайн-нормализация иконок платформ для Actify-rs.

.DESCRIPTION
    Приводит все PNG в assets/platform-icons к единому виду:
      * оригинал каждого файла копируется в assets/platform-icons/originals/;
      * обрезает прозрачные поля по альфа-каналу (bounding box пикселей с A>8);
      * масштабирует глиф с высоким качеством (HighQualityBicubic) в квадрат
        96x96 с внутренним отступом 7% (глиф <= ~83 px);
      * центрирует глиф на прозрачном холсте 96x96 (фон НЕ заливается);
      * сохраняет PNG 32-bit ARGB.

    Фоновую подложку даёт UI (компонент IconTile / PlatformRowView), а не сам PNG:
    иначе тёмная/светлая тема и обложки треков получают «кашу».

    Спец-случаи:
      * ключ `intellij` должен показывать правильную IntelliJ IDEA-иконку:
        в assets перезаписываем intellij.png содержимым intellij-idea.png;
      * intellij-idea.png и jetbrains-fallback.png удаляются из assets, если
        на них не ссылается ни один ключ платформы;
      * trovo.png удаляется (платформа не поддерживается).

.NOTES
    Только Windows PowerShell 5.1 + System.Drawing. Пути считаются от корня
    репозитория (родитель каталога scripts/).

.PARAMETER Verify
    Ничего не меняет — только печатает размеры и alpha bbox текущих PNG.
#>
[CmdletBinding()]
param(
    [switch]$Verify
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing

$root       = Split-Path -Parent $PSScriptRoot
$assetsDir  = Join-Path $root 'assets\platform-icons'
$origDir    = Join-Path $assetsDir 'originals'

# Канонический список ключей платформ: см. src/platform.rs (Platform::key).
# Ключ платформы == имя файла без .png.
$platformKeys = @(
    'browser', 'yandex', 'apple', 'soundcloud', 'youtube', 'youtube-video',
    'vk-video', 'vk-music', 'amazon-music', 'deezer', 'tidal', 'sber-zvuk',
    'spotify', 'rutube', 'disney-plus', 'netflix', 'kinopoisk', 'twitch',
    'kick', 'vscode', 'intellij', 'pycharm', 'webstorm', 'rustrover', 'clion',
    'goland', 'phpstorm', 'rider', 'rubymine', 'datagrip', 'android-studio'
)

$canvas      = 96
$inset       = 0.07              # внутренний отступ 7% с каждой стороны
$glyphMax    = [int][math]::Floor($canvas * (1 - 2 * $inset))  # ~83 px
$alphaThresh = 8                 # порог A>8 для срезания «грязи»

function Get-AlphaBounds {
    param([System.Drawing.Bitmap]$Bitmap, [int]$Threshold)

    $w = $Bitmap.Width; $h = $Bitmap.Height
    $minX = $w; $minY = $h; $maxX = -1; $maxY = -1

    $data = $Bitmap.LockBits(
        (New-Object System.Drawing.Rectangle 0, 0, $w, $h),
        [System.Drawing.Imaging.ImageLockMode]::ReadOnly,
        [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    try {
        $stride = $data.Stride
        $bytes  = New-Object byte[] ($stride * $h)
        [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)

        for ($y = 0; $y -lt $h; $y++) {
            $row = $y * $stride
            for ($x = 0; $x -lt $w; $x++) {
                # BGRA: альфа — 4-й байт пикселя.
                $a = $bytes[$row + $x * 4 + 3]
                if ($a -gt $Threshold) {
                    if ($x -lt $minX) { $minX = $x }
                    if ($x -gt $maxX) { $maxX = $x }
                    if ($y -lt $minY) { $minY = $y }
                    if ($y -gt $maxY) { $maxY = $y }
                }
            }
        }
    }
    finally {
        $Bitmap.UnlockBits($data)
    }

    if ($maxX -lt 0) {
        return $null
    }
    [pscustomobject]@{
        X = $minX; Y = $minY
        Width  = $maxX - $minX + 1
        Height = $maxY - $minY + 1
    }
}

function Get-AverageRgb {
    param([System.Drawing.Bitmap]$Bitmap)

    $data = $Bitmap.LockBits(
        (New-Object System.Drawing.Rectangle 0, 0, $Bitmap.Width, $Bitmap.Height),
        [System.Drawing.Imaging.ImageLockMode]::ReadOnly,
        [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    try {
        $stride = $data.Stride
        $bytes  = New-Object byte[] ($stride * $Bitmap.Height)
        [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)

        $sumR = 0L; $sumG = 0L; $sumB = 0L; $count = 0L
        for ($y = 0; $y -lt $Bitmap.Height; $y++) {
            $row = $y * $stride
            for ($x = 0; $x -lt $Bitmap.Width; $x++) {
                $i = $row + $x * 4
                $a = $bytes[$i + 3]
                if ($a -le $alphaThresh) { continue }
                $sumB += $bytes[$i]
                $sumG += $bytes[$i + 1]
                $sumR += $bytes[$i + 2]
                $count++
            }
        }
        if ($count -eq 0) { return $null }
        [math]::Round(($sumR + $sumG + $sumB) / (3.0 * $count), 1)
    }
    finally {
        $Bitmap.UnlockBits($data)
    }
}

function Format-Bounds {
    param($Bounds)
    if ($null -eq $Bounds) { return 'empty' }
    '{0}x{1} @({2},{3})' -f $Bounds.Width, $Bounds.Height, $Bounds.X, $Bounds.Y
}

function Open-Bitmap {
    param([string]$Path)
    # Копия в память: файл не блокируется, и его можно перезаписать.
    $src  = [System.Drawing.Image]::FromFile($Path)
    try {
        $copy = New-Object System.Drawing.Bitmap $src.Width, $src.Height, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($copy)
        try {
            $g.Clear([System.Drawing.Color]::Transparent)
            $g.DrawImage($src, 0, 0, $src.Width, $src.Height)
        }
        finally { $g.Dispose() }
        $copy
    }
    finally { $src.Dispose() }
}

if ($Verify) {
    Write-Host ("{0,-22} {1,-10} {2,-16} {3}" -f 'file', 'size', 'alpha-bbox', 'glyph/canvas')
    Get-ChildItem -LiteralPath $assetsDir -Filter *.png | Sort-Object Name | ForEach-Object {
        $bmp = Open-Bitmap $_.FullName
        try {
            $b = Get-AlphaBounds -Bitmap $bmp -Threshold $alphaThresh
            $ratio = if ($null -ne $b) {
                '{0}%' -f [math]::Round(100.0 * [math]::Max($b.Width, $b.Height) / $bmp.Width)
            } else { '-' }
            Write-Host ("{0,-22} {1,-10} {2,-16} {3}" -f
                $_.Name, ("{0}x{1}" -f $bmp.Width, $bmp.Height), (Format-Bounds $b), $ratio)
        }
        finally { $bmp.Dispose() }
    }
    return
}

if (-not (Test-Path -LiteralPath $assetsDir)) {
    throw "Не найден каталог иконок: $assetsDir"
}
if (-not (Test-Path -LiteralPath $origDir)) {
    New-Item -ItemType Directory -Path $origDir | Out-Null
}

# 1. Спец-случай: ключ `intellij` = правильная IntelliJ IDEA-иконка.
$intellijIdea = Join-Path $assetsDir 'intellij-idea.png'
if (Test-Path -LiteralPath $intellijIdea) {
    Copy-Item -LiteralPath $intellijIdea -Destination (Join-Path $assetsDir 'intellij.png') -Force
    Write-Host 'intellij.png <- intellij-idea.png (ключ intellij = IntelliJ IDEA)'
}

# 2. Удаляем файлы, на которые не ссылается ни один ключ платформы.
$expected = @{}
foreach ($key in $platformKeys) { $expected["$key.png"] = $true }

Get-ChildItem -LiteralPath $assetsDir -Filter *.png | ForEach-Object {
    if (-not $expected.ContainsKey($_.Name)) {
        $keepInOriginals = Join-Path $origDir $_.Name
        if (-not (Test-Path -LiteralPath $keepInOriginals)) {
            Copy-Item -LiteralPath $_.FullName -Destination $keepInOriginals -Force
        }
        Remove-Item -LiteralPath $_.FullName -Force
        Write-Host ("удалён неиспользуемый: {0} (копия в originals/)" -f $_.Name)
    }
}

# 3. Сохраняем оригиналы и нормализуем каждый используемый ключ.
Write-Host ''
Write-Host ("{0,-22} {1,-12} {2,-16} {3}" -f 'file', 'было', 'alpha-bbox', 'стало')
Write-Host ('-' * 72)

foreach ($key in $platformKeys) {
    $name = "$key.png"
    $path = Join-Path $assetsDir $name
    if (-not (Test-Path -LiteralPath $path)) {
        Write-Warning "нет файла для ключа: $key"
        continue
    }

    $originalCopy = Join-Path $origDir $name
    if (-not (Test-Path -LiteralPath $originalCopy)) {
        Copy-Item -LiteralPath $path -Destination $originalCopy -Force
    }

    $bmp = Open-Bitmap $path
    try {
        $beforeSize = "{0}x{1}" -f $bmp.Width, $bmp.Height
        $bounds = Get-AlphaBounds -Bitmap $bmp -Threshold $alphaThresh
        $avgRgb = Get-AverageRgb -Bitmap $bmp

        if ($null -eq $bounds) {
            # Полностью прозрачная иконка — пропускаем, чтобы не потерять файл.
            Write-Warning "${name}: пустой alpha-канал, оставляю как есть"
            continue
        }

        # Масштаб так, чтобы длинная сторона глифа вписалась в glyphMax.
        $scale  = [double]$glyphMax / [math]::Max($bounds.Width, $bounds.Height)
        $drawW  = [int][math]::Max(1, [math]::Round($bounds.Width * $scale))
        $drawH  = [int][math]::Max(1, [math]::Round($bounds.Height * $scale))
        $offsetX = [int](($canvas - $drawW) / 2)
        $offsetY = [int](($canvas - $drawH) / 2)

        $out = New-Object System.Drawing.Bitmap $canvas, $canvas, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        try {
            $g = [System.Drawing.Graphics]::FromImage($out)
            try {
                $g.Clear([System.Drawing.Color]::Transparent)
                $g.CompositingMode    = [System.Drawing.Drawing2D.CompositingMode]::SourceOver
                $g.InterpolationMode  = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $g.PixelOffsetMode    = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                $g.SmoothingMode      = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
                $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality

                $srcRect = New-Object System.Drawing.Rectangle $bounds.X, $bounds.Y, $bounds.Width, $bounds.Height
                $dstRect = New-Object System.Drawing.Rectangle $offsetX, $offsetY, $drawW, $drawH
                $g.DrawImage($bmp, $dstRect, $srcRect, [System.Drawing.GraphicsUnit]::Pixel)
            }
            finally { $g.Dispose() }

            $tmp = "$path.tmp"
            $out.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Png)
        }
        finally { $out.Dispose() }

        Move-Item -LiteralPath $tmp -Destination $path -Force

        Write-Host ("{0,-22} {1,-12} {2,-16} {3}" -f
            $name, $beforeSize, (Format-Bounds $bounds), ("96x96 (глиф {0}x{1}, avgRgb {2})" -f $drawW, $drawH, $avgRgb))
    }
    finally {
        $bmp.Dispose()
    }
}

Write-Host ''
Write-Host ('-' * 72)
Write-Host 'Готово. Оригиналы: assets/platform-icons/originals/'
