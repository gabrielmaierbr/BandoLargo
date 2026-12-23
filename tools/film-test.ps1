# Testa os vídeos do chat com arquivos feitos pelo ffmpeg.
# Uso: powershell -File tools/film-test.ps1
$root = Split-Path $PSScriptRoot
Set-Location $root
$folder = Join-Path $root 'target\filmes'
$null = New-Item -ItemType Directory -Force $folder
$picture = 'testsrc2=s=1280x720:r=30'
$small = '-c:v', 'libx264', '-pix_fmt', 'yuv420p'
$sound = '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=44100'
$films = @{
    # O índice no começo, para tocar enquanto chega.
    'h264.mp4' = $sound + $small + @('-c:a', 'aac', '-movflags', '+faststart')
    # O índice no fim, como sai de muitos programas.
    'fim.mp4' = $sound + $small + @('-c:a', 'aac')
    'av1.mkv' = $sound + @('-c:v', 'libsvtav1', '-preset', '10', '-pix_fmt', 'yuv420p', '-c:a', 'libopus')
    'vp9.webm' = $sound + @('-c:v', 'libvpx-vp9', '-deadline', 'realtime', '-cpu-used', '8', '-pix_fmt', 'yuv420p', '-c:a', 'libopus')
    'mudo.mp4' = $small
    'grande.mp4' = $sound + @('-vf', 'scale=3840:2160', '-preset', 'ultrafast') + $small + @('-c:a', 'aac')
}
foreach ($name in $films.Keys) {
    $file = Join-Path $folder $name
    if (Test-Path $file) { continue }
    ffmpeg -y -loglevel error -f lavfi -i $picture @($films[$name]) -t 8 $file
    if ($LASTEXITCODE -ne 0) { throw "O ffmpeg não fez $name" }
}
# Deitado no arquivo, com o aviso de girar, como grava um celular em pé.
$phone = Join-Path $folder 'celular.mov'
if (-not (Test-Path $phone)) {
    ffmpeg -y -loglevel error -display_rotation 90 -i (Join-Path $folder 'h264.mp4') -c copy $phone
    if ($LASTEXITCODE -ne 0) { throw 'O ffmpeg não fez celular.mov' }
}
cargo test -q -p bandolargo-video player -- --include-ignored --nocapture
exit $LASTEXITCODE
