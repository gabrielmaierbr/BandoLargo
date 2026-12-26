#!/bin/bash
# Monta o Nekoyobu.app, que serve aos Macs com chip da Apple e aos com Intel. Só roda em um Mac.
# Uso: tools/mac-app.sh <programa arm64> <programa x86_64> <pasta de saída>
#
# A assinatura é a mais simples, sem conta da Apple: sem ela, um Mac com chip da Apple nem abre o
# programa. Por ser sem conta, na primeira vez a pessoa precisa permitir nos Ajustes do Sistema.
set -euo pipefail
arm=$1; intel=$2; out=$3
root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/apps/desktop/Cargo.toml" | head -1)
app="$out/Nekoyobu.app"
rm -rf "$app"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "$arm" "$intel" -output "$app/Contents/MacOS/Nekoyobu"
strip -x "$app/Contents/MacOS/Nekoyobu"
# O desenho em todos os tamanhos que o sistema pede.
icons=$(mktemp -d)/Nekoyobu.iconset; mkdir -p "$icons"
for side in 16 32 128 256 512; do
    rsvg-convert -w $side -h $side "$root/assets/brand/simbolo-fundo-escuro.svg" -o "$icons/icon_${side}x${side}.png"
    rsvg-convert -w $((side * 2)) -h $((side * 2)) "$root/assets/brand/simbolo-fundo-escuro.svg" -o "$icons/icon_${side}x${side}@2x.png"
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Nekoyobu.icns"
cp "$root/LICENSE" "$root/THIRD-PARTY-LICENSES.txt" "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<FIM
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Nekoyobu</string>
<key>CFBundleDisplayName</key><string>Nekoyobu</string>
<key>CFBundleIdentifier</key><string>br.com.gmaier.nekoyobu</string>
<key>CFBundleExecutable</key><string>Nekoyobu</string>
<key>CFBundleIconFile</key><string>Nekoyobu</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleDevelopmentRegion</key><string>pt-BR</string>
<key>CFBundleLocalizations</key><array><string>pt-BR</string><string>en</string><string>es</string></array>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.social-networking</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>Para os seus amigos ouvirem você. / So your friends can hear you. / Para que tus amigos te oigan.</string>
<key>NSCameraUsageDescription</key><string>Para os seus amigos verem você. / So your friends can see you. / Para que tus amigos te vean.</string>
</dict></plist>
FIM
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"
lipo -archs "$app/Contents/MacOS/Nekoyobu"; du -sh "$app"
