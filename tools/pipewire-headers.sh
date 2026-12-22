#!/bin/bash
# Prepara as definições do PipeWire 1.0 para compilar no Ubuntu 22.04, que tem as de 2022.
#
# O programa continua ligado à biblioteca do sistema: se usasse algo que ela não tem, a ligação
# falharia aqui, e não no computador de alguém.
# Uso: tools/pipewire-headers.sh <pasta>, e depois PKG_CONFIG_PATH=<pasta>/pkgconfig
set -euo pipefail
target=$(realpath -m "$1")
version=1.0.9
source=$(mktemp -d)
git clone -q --depth 1 --branch "$version" https://github.com/PipeWire/pipewire "$source"
mkdir -p "$target/include/spa-0.2" "$target/include/pipewire-0.3" "$target/pkgconfig"
cp -r "$source/spa/include/spa" "$target/include/spa-0.2/"
(cd "$source/src" && find pipewire -name '*.h' -exec cp --parents {} "$target/include/pipewire-0.3/" \;)
IFS=. read -r major minor micro <<< "$version"
sed -e "s/@PIPEWIRE_VERSION_MAJOR@/$major/" -e "s/@PIPEWIRE_VERSION_MINOR@/$minor/" \
    -e "s/@PIPEWIRE_VERSION_MICRO@/$micro/" -e 's/@PIPEWIRE_API_VERSION@/"0.3"/' \
    "$source/src/pipewire/version.h.in" > "$target/include/pipewire-0.3/pipewire/version.h"
cat > "$target/pkgconfig/libspa-0.2.pc" <<PC
Name: libspa
Description: Definições do PipeWire
Version: 0.2
Cflags: -I$target/include/spa-0.2 -D_REENTRANT
PC
cat > "$target/pkgconfig/libpipewire-0.3.pc" <<PC
Name: libpipewire
Description: Definições novas, biblioteca do sistema
Version: $version
Requires: libspa-0.2
Libs: -lpipewire-0.3
Cflags: -I$target/include/pipewire-0.3 -D_REENTRANT
PC
rm -rf "$source"
