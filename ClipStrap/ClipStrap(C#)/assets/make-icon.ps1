$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$out = 'C:\Users\santh\.deepai-code\projects\clipstrap\assets\app.ico'
New-Item -ItemType Directory -Force -Path (Split-Path $out) | Out-Null
$sizes = @(256,64,32,16)
$pngs = @()
foreach ($s in $sizes) {
  $bmp = New-Object System.Drawing.Bitmap($s, $s, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
  $g.Clear([System.Drawing.Color]::Transparent)
  $pad = [Math]::Max(1, [int]($s * 0.04))
  $rad = [Math]::Max(3, [int]($s * 0.22))
  $rect = New-Object System.Drawing.RectangleF($pad, $pad, ($s - 2*$pad), ($s - 2*$pad))
  $path = New-Object System.Drawing.Drawing2D.GraphicsPath
  $d = $rad * 2
  $path.AddArc($rect.X, $rect.Y, $d, $d, 180, 90)
  $path.AddArc($rect.Right - $d, $rect.Y, $d, $d, 270, 90)
  $path.AddArc($rect.Right - $d, $rect.Bottom - $d, $d, $d, 0, 90)
  $path.AddArc($rect.X, $rect.Bottom - $d, $d, $d, 90, 90)
  $path.CloseFigure()
  $c1 = [System.Drawing.Color]::FromArgb(255, 124, 92, 255)
  $c2 = [System.Drawing.Color]::FromArgb(255, 34, 211, 214)
  $br = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, $c1, $c2, 45.0)
  $g.FillPath($br, $path)
  $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(70, 255, 255, 255), ([Math]::Max(1, $s * 0.035)))
  $g.DrawPath($pen, $path)
  $tri = @(
    (New-Object System.Drawing.PointF(($s*0.40), ($s*0.30))),
    (New-Object System.Drawing.PointF(($s*0.74), ($s*0.50))),
    (New-Object System.Drawing.PointF(($s*0.40), ($s*0.70)))
  )
  $wb = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
  $g.FillPolygon($wb, $tri)
  $g.Dispose()
  $ms = New-Object System.IO.MemoryStream
  $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
  $pngs += ,@($s, $ms.ToArray())
  $ms.Dispose(); $bmp.Dispose()
}
$fs = [System.IO.File]::Create($out)
$bw = New-Object System.IO.BinaryWriter($fs)
$bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]$pngs.Count)
$offset = 6 + 16 * $pngs.Count
foreach ($p in $pngs) {
  $s = [int]$p[0]; $data = [byte[]]$p[1]
  $dim = 0; if ($s -lt 256) { $dim = $s }
  $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
  $bw.Write([UInt16]1); $bw.Write([UInt16]32)
  $bw.Write([UInt32]$data.Length); $bw.Write([UInt32]$offset)
  $offset += $data.Length
}
foreach ($p in $pngs) { $bw.Write([byte[]]$p[1]) }
$bw.Flush(); $fs.Close()
Write-Output ('ico bytes=' + (Get-Item $out).Length)