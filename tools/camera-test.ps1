# Testa a webcam sem precisar de uma: vídeos feitos pelo ffmpeg fazem o papel dela.
# Uso: powershell -File tools/camera-test.ps1 [-App]
# Com -App, também dois programas completos, com o microfone deste computador.
param([switch]$App)
$root = Split-Path $PSScriptRoot
Set-Location $root
$folder = Join-Path $root 'target\camera'
$null = New-Item -ItemType Directory -Force $folder
# Cantos vermelho, verde, azul e branco, e um desenho em movimento no meio.
$picture = "color=red:s=640x360:r=30[a];color=lime:s=640x360:r=30[b];color=blue:s=640x360:r=30[c];" +
    "color=white:s=640x360:r=30[d];[a][b]hstack[t];[c][d]hstack[u];[t][u]vstack[v];" +
    "testsrc2=s=640x360:r=30[m];[v][m]overlay=320:180,scale=out_color_matrix=bt709:out_range=tv"
$formats = @{
    'h264.mp4' = '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-colorspace', 'bt709'
    'mjpeg.avi' = '-c:v', 'mjpeg', '-q:v', '3', '-pix_fmt', 'yuvj420p'
    'yuy2.avi' = '-c:v', 'rawvideo', '-pix_fmt', 'yuyv422'
    'rgb.avi' = '-c:v', 'rawvideo', '-pix_fmt', 'bgr24'
}
foreach ($name in $formats.Keys) {
    $file = Join-Path $folder $name
    if (Test-Path $file) { continue }
    # Sem compressão, poucos segundos já ocupam muito.
    $seconds = if ($name -match 'yuy2|rgb') { 1 } else { 40 }
    ffmpeg -y -loglevel error -filter_complex $picture -t $seconds @($formats[$name]) $file
    if ($LASTEXITCODE -ne 0) { throw "O ffmpeg não fez $name" }
}
cargo test -q -p bandolargo-video camera -- --include-ignored --nocapture
$failed = $LASTEXITCODE -ne 0
if ($App) {
    cargo test -q -p bandolargo camera -- --include-ignored --nocapture
    $failed = $failed -or $LASTEXITCODE -ne 0
}
exit [int]$failed
