# Optional integration test: requires the Windows English OCR language pack.
param([string]$Capture = '.\build\Release\ClientCapture.exe')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Join-Path ([IO.Path]::GetTempPath()) ('client-panel-'+[guid]::NewGuid())
$null = New-Item -ItemType Directory -Path $root
try {
    $profile = Join-Path $root 'profile.json'
    $base = Get-Content -Raw -Encoding UTF8 (Join-Path $PSScriptRoot '..\profiles\runescape3\base.json') | ConvertFrom-Json
    @{game='runescape3';name='fixture';window=@{title='Replay'};regions=@{runemetrics=$base.regions.runemetrics};rules=@()} | ConvertTo-Json -Depth 6 | Set-Content -Encoding Ascii $profile
    $bitmap = [Drawing.Bitmap]::new(1360,640,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $font = [Drawing.Font]::new('Segoe UI',20)
    try {
        $graphics.Clear([Drawing.Color]::Black)
        $y=20
        foreach ($row in 'XP    XP/h    ETA','71,148    877,167    52m','Gain    Drops    GP/h','12,300    42    60,000') {
            $graphics.DrawString($row,$font,[Drawing.Brushes]::White,770,$y)
            $y+=54
        }
        foreach ($i in 1..4) { $bitmap.Save((Join-Path $root "$i.bmp"),[Drawing.Imaging.ImageFormat]::Bmp) }
        # A misread duration must not wipe out the other columns or invent an ETA.
        $graphics.FillRectangle([Drawing.Brushes]::Black,760,70,600,48)
        $graphics.DrawString('71,148    877,167    51152m',$font,[Drawing.Brushes]::White,770,74)
        $bitmap.Save((Join-Path $root '5.bmp'),[Drawing.Imaging.ImageFormat]::Bmp)
    } finally { $font.Dispose(); $graphics.Dispose(); $bitmap.Dispose() }
    $result = & $Capture analyze --profile $profile --backend "replay:$root" --ocr winocr --output desktop
    if ($LASTEXITCODE) {throw 'Capture failed'}
    $result | Where-Object { $_ -match 'panel\.' }
    foreach ($pair in 'xp:71148','xp_hour:877167','eta:52m','gain:12300','drops:42','gp_hour:60000') {
        $key,$value = $pair.Split(':')
        $expected = if ($key -eq 'eta') {1} else {2}
        if (@($result | Where-Object {$_ -eq "state`tpanel.$key`t$value"}).Count -ne $expected) {throw "Missing or repeated $key"}
        if (@($result | Where-Object {$_ -like "state`tpanel.$key`t*"}).Count -ne $expected) {throw "Unexpected $key value"}
    }
} finally { Remove-Item -LiteralPath $root -Recurse -Force }
