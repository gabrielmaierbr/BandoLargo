#!/bin/bash
# Monta o AppImage a partir do programa compilado. Um AppImage é um pequeno programa que abre o
# resto do arquivo como uma pasta, seguido dessa pasta.
# Uso: tools/appimage.sh <programa> <destino.AppImage>
set -euo pipefail
program=$(realpath "$1")
target=$(realpath -m "$2")
root=$(dirname "$(dirname "$(realpath "$0")")")
# Dispensa instalar a libfuse2 no sistema. A versão é fixa e conferida.
runtime=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -sSfL --retry 3 -o "$work/runtime" "$runtime"
echo "$sum  $work/runtime" | sha256sum -c --quiet

app="$work/app"
install -Dm755 "$program" "$app/usr/bin/BandoLargo"
strip "$app/usr/bin/BandoLargo"
ln -s usr/bin/BandoLargo "$app/AppRun"
rsvg-convert -w 256 -h 256 "$root/assets/brand/simbolo-fundo-escuro.svg" -o "$app/bandolargo.png"
ln -s bandolargo.png "$app/.DirIcon"
cat > "$app/bandolargo.desktop" <<'FIM'
[Desktop Entry]
Type=Application
Name=BandoLargo
Comment=Voz, tela e webcam entre amigos
Comment[en]=Voice, screen and webcam among friends
Comment[es]=Voz, pantalla y cámara entre amigos
Exec=BandoLargo
Icon=bandolargo
StartupWMClass=BandoLargo
Categories=Network;Chat;AudioVideo;
Terminal=false
FIM
mksquashfs "$app" "$work/app.squashfs" -quiet -root-owned -noappend -comp zstd -b 1M -mkfs-time 0
cat "$work/runtime" "$work/app.squashfs" > "$target"
chmod 755 "$target"
echo "$target $(stat -c %s "$target") bytes"
