# assets/icon-source.webp から icon.png（256px）と icon.ico を作り直す
Add-Type -AssemblyName PresentationCore, WindowsBase
$dir = $PSScriptRoot
$src = [Windows.Media.Imaging.BitmapDecoder]::Create([Uri](Join-Path $dir 'icon-source.webp'), 'None', 'OnLoad').Frames[0]

# 元の絵の中の角丸の板（外側の白と影は捨てる）
$crop = [Windows.Int32Rect]::new(102, 101, 819, 820)
$plate = [Windows.Media.Imaging.CroppedBitmap]::new($src, $crop)

function New-IconPng([int]$size) {
    $visual = [Windows.Media.DrawingVisual]::new()
    [Windows.Media.RenderOptions]::SetBitmapScalingMode($visual, 'HighQuality')
    $rect = [Windows.Rect]::new(0, 0, $size, $size)
    $radius = $size * 0.225
    $dc = $visual.RenderOpen()
    $dc.PushClip([Windows.Media.RectangleGeometry]::new($rect, $radius, $radius))
    $dc.DrawImage($plate, $rect)
    # 小さいサイズでは星がつぶれるので、ひと回り大きく描き足す
    if ($size -le 24) {
        $cx = $size * 0.748; $cy = $size * 0.251; $r = $size * 0.21; $q = $r * 0.28
        $points = @(@($cx, ($cy - $r)), @(($cx + $q), ($cy - $q)), @(($cx + $r), $cy), @(($cx + $q), ($cy + $q)),
            @($cx, ($cy + $r)), @(($cx - $q), ($cy + $q)), @(($cx - $r), $cy), @(($cx - $q), ($cy - $q)))
        $figure = [Windows.Media.PathFigure]::new()
        $figure.StartPoint = [Windows.Point]::new($points[0][0], $points[0][1])
        foreach ($pt in $points[1..7]) {
            $figure.Segments.Add([Windows.Media.LineSegment]::new([Windows.Point]::new($pt[0], $pt[1]), $false))
        }
        $figure.IsClosed = $true
        $star = [Windows.Media.PathGeometry]::new()
        $star.Figures.Add($figure)
        $brush = [Windows.Media.SolidColorBrush]::new([Windows.Media.Color]::FromRgb(0xA5, 0xF0, 0xFF))
        $dc.DrawGeometry($brush, $null, $star)
    }
    $dc.Pop()
    $dc.Close()
    $bmp = [Windows.Media.Imaging.RenderTargetBitmap]::new($size, $size, 96, 96, [Windows.Media.PixelFormats]::Pbgra32)
    $bmp.Render($visual)
    $enc = [Windows.Media.Imaging.PngBitmapEncoder]::new()
    $enc.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bmp))
    $ms = [IO.MemoryStream]::new()
    $enc.Save($ms)
    , $ms.ToArray()
}

[IO.File]::WriteAllBytes((Join-Path $dir 'icon.png'), (New-IconPng 256))

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$images = foreach ($s in $sizes) { , (New-IconPng $s) }
$out = [IO.MemoryStream]::new()
$w = [IO.BinaryWriter]::new($out)
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $dim = [byte]($sizes[$i] % 256)
    $w.Write($dim); $w.Write($dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$images[$i].Length); $w.Write([uint32]$offset)
    $offset += $images[$i].Length
}
foreach ($img in $images) { $w.Write($img) }
[IO.File]::WriteAllBytes((Join-Path $dir 'icon.ico'), $out.ToArray())
