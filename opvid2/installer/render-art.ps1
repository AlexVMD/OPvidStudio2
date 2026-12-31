# Rebuild the installer artwork on Windows. The only input is OPvid's own icon.
using namespace System.Drawing
using namespace System.Drawing.Drawing2D

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$icon = [Icon]::new((Join-Path $PSScriptRoot '..\assets\studio\opvid.ico'), 128, 128)
$logo = $icon.ToBitmap()
$icon.Dispose()

function New-StudioSurface([int]$width, [int]$height) {
    $image = [Bitmap]::new($width, $height)
    $canvas = [Graphics]::FromImage($image)
    $canvas.SmoothingMode = [SmoothingMode]::AntiAlias
    $canvas.InterpolationMode = [InterpolationMode]::HighQualityBicubic
    $canvas.PixelOffsetMode = [PixelOffsetMode]::HighQuality
    return $image, $canvas
}

function Save-StudioSurface([string]$name) {
    $canvas.Dispose()
    $image.Save((Join-Path $PSScriptRoot $name), [Imaging.ImageFormat]::Png)
    $image.Dispose()
}

$image, $canvas = New-StudioSurface 192 192
$canvas.DrawImageUnscaled($logo, 32, 32)
Save-StudioSurface 'studio-mark.png'

# Inno keeps the 164:314 aspect ratio at every DPI. Work at 3x.
$image, $canvas = New-StudioSurface 492 942
$canvas.Clear([Color]::FromArgb(30, 27, 26))
$canvas.TranslateTransform(246, 471)
$disc = [GraphicsPath]::new()
$disc.AddEllipse(-460, -460, 920, 920)
$glow = [PathGradientBrush]::new($disc)
$glow.CenterColor = [Color]::FromArgb(111, 46, 17)
$glow.SurroundColors = [Color[]]@([Color]::FromArgb(30, 27, 26))
$canvas.FillPath($glow, $disc)
$glow.Dispose()
$disc.Dispose()

# A pair of concentric transport rings and a recording time scale.
$line = [Pen]::new([Color]::FromArgb(64, 255, 134, 46), 2)
foreach ($radius in 124, 208, 310, 430) {
    $line.Color = [Color]::FromArgb([int](87 - $radius / 6), 246, 119, 40)
    $canvas.DrawEllipse($line, -$radius, -$radius, 2*$radius, 2*$radius)
}
$line.Color = [Color]::FromArgb(138, 255, 128, 32)
$canvas.DrawArc($line, -124, -124, 248, 248, -90, 54)
$canvas.DrawArc($line, -208, -208, 416, 416, 90, 45)
for ($i = -15; $i -le 15; ++$i) {
    $x = $i * 16
    $major = $i % 5 -eq 0
    $height = if ($major) { 15 } else { 7 }
    $line.Color = if ($major) { [Color]::FromArgb(118, 219, 186, 161) } else { [Color]::FromArgb(52, 219, 186, 161) }
    $canvas.DrawLine($line, $x, 390, $x, 390 - $height)
    $canvas.DrawLine($line, $x, -390, $x, -390 + $height)
}
$line.Color = [Color]::FromArgb(164, 244, 104, 16)
$canvas.DrawLine($line, 0, -390, 0, -90)
$canvas.DrawLine($line, 0, 90, 0, 390)
$line.Dispose()

# Left and right channels have different transients.
$bars = [Pen]::new([Color]::Orange, 8)
$bars.StartCap = $bars.EndCap = [LineCap]::Round
$peaks = 24,13,38,84,41,107,60,34,48,18,7,0,0,0,0,0,0,0,0,0,0,0,0,8,24,40,29,77,129,52,89,35,18,24,47
for ($i = 0; $i -lt $peaks.Length; ++$i) {
    $h = $peaks[$i]
    if (!$h) { continue }
    $x = ($i - 17) * 15
    $bars.Color = [Color]::FromArgb(255, 118 + [int]($h/3), 28)
    $canvas.DrawLine($bars, $x, -$h, $x, $h)
}
$bars.Dispose()
$canvas.DrawImage($logo, -82, -82, 164, 164)
$logo.Dispose()
Save-StudioSurface 'studio-wave.png'
