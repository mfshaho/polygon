param([string]$OutDir)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$sizes=16,20,24,32,48,64,80,256
$images=@()
foreach($n in $sizes){
    $asset=if($n -eq 80){'polygon-mark-1024-transparent.png'}elseif($n -eq 32){'polygon-icon-32.png'}else{'polygon-icon-1024.png'}
    $source=[Drawing.Bitmap]::FromFile((Join-Path $PSScriptRoot "..\assets\$asset"))
    $bitmap=[Drawing.Bitmap]::new($n,$n)
    $g=[Drawing.Graphics]::FromImage($bitmap)
    $g.InterpolationMode='HighQualityBicubic'
    $g.PixelOffsetMode='Half'
    $g.DrawImage($source,0,0,$n,$n)
    $g.Dispose()
    $source.Dispose()
    if ($n -ne 80) {
        $stream=[IO.MemoryStream]::new()
        $bitmap.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
        $images+=@([pscustomobject]@{Size=($n % 256);Bytes=$stream.ToArray()})
        $stream.Dispose()
    }
    if ($n -le 80) {
        $rgba=[byte[]]::new(4*$n*$n)
        $i=0
        for($y=0;$y -lt $n;$y++){for($x=0;$x -lt $n;$x++){
            $pixel=$bitmap.GetPixel($x,$y)
            $rgba[$i++]=$pixel.R
            $rgba[$i++]=$pixel.G
            $rgba[$i++]=$pixel.B
            $rgba[$i++]=$pixel.A
        }}
        [IO.File]::WriteAllBytes((Join-Path $OutDir "$n.rgba"),$rgba)
    }
    $bitmap.Dispose()
}
$w=[IO.BinaryWriter]::new([IO.File]::Create((Join-Path $OutDir 'polygon.ico')))
$w.Write([uint16]0)
$w.Write([uint16]1)
$w.Write([uint16]$images.Count)
$offset=6+16*$images.Count
foreach ($item in $images) {
    $w.Write([byte]$item.Size)
    $w.Write([byte]$item.Size)
    $w.Write([uint16]0)
    $w.Write([uint16]1)
    $w.Write([uint16]32)
    $w.Write([int]$item.Bytes.Length)
    $w.Write([int]$offset)
    $offset+=$item.Bytes.Length
}
foreach ($item in $images) { $w.Write([byte[]]$item.Bytes) }
$w.Dispose()
'1 ICON "polygon.ico"' | Set-Content (Join-Path $OutDir 'polygon.rc') -Encoding ascii

foreach ($model in 'dualsense','dualsense-edge','dualshock') {
    foreach ($width in 320,32) {
        $asset=if ($width -eq 32) {"icons/$model-32.png"} else {"$model.png"}
        $height=if ($width -eq 32) {32} else {180}
        $source=[Drawing.Bitmap]::FromFile((Join-Path $PSScriptRoot "../assets/controllers/$asset"))
        $bitmap=[Drawing.Bitmap]::new($width,$height)
        $g=[Drawing.Graphics]::FromImage($bitmap)
        $g.InterpolationMode='HighQualityBicubic'
        $g.PixelOffsetMode='Half'
        $g.DrawImage($source,0,0,$width,$height)
        $g.Dispose()
        $source.Dispose()
        $rgba=[byte[]]::new(4*$width*$height)
        $i=0
        for($y=0;$y -lt $height;$y++){for($x=0;$x -lt $width;$x++){
            $pixel=$bitmap.GetPixel($x,$y)
            $rgba[$i++]=$pixel.R
            $rgba[$i++]=$pixel.G
            $rgba[$i++]=$pixel.B
            $rgba[$i++]=$pixel.A
        }}
        [IO.File]::WriteAllBytes((Join-Path $OutDir "$model-$width.rgba"),$rgba)
        $bitmap.Dispose()
    }
}
