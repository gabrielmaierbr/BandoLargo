#!/bin/bash
# Prova um AppImage de verdade, em uma tela de mentira: abre, desenha, entra em uma sala, guarda os
# dados ao lado dele e troca a si mesmo por uma versão nova.
# Uso: tools/appimage-test.sh <AppImage> <AppImage de teste> <pasta do lançamento> <versão> <fotos>
#
# O de teste diz ser a 0.0.1 e procura em http://127.0.0.1:8799, com a chave de teste.
set -euo pipefail
real=$(realpath "$1"); old=$(realpath "$2"); release=$(realpath "$3"); version=$4
photos=$(realpath -m "$5"); mkdir -p "$photos"
root=$(dirname "$(dirname "$(realpath "$0")")")
home=$(mktemp -d); export HOME="$home" LANG=pt_BR.UTF-8
unset WAYLAND_DISPLAY XDG_CONFIG_HOME XDG_DATA_HOME
[ -n "${XDG_RUNTIME_DIR:-}" ] || export XDG_RUNTIME_DIR=$(mktemp -d)
fail() { echo "FALHOU: $1"; import -window root "$photos/falha.png" || true; exit 1; }
photo() { import -window root "$photos/$1.png"; }
# Os lugares são os de uma janela de 1280 por 800 no canto da tela.
press() { xdotool mousemove "$1" "$2"; sleep 0.3; xdotool click 1; sleep 0.5; }
window() { xdotool search --sync --onlyvisible --name BandoLargo | head -1; }

echo "== abre e guarda os dados ao lado"
place="$home/Meu Bando"; mkdir -p "$place"; cp "$real" "$place/Bando.AppImage"
mkdir -p "$place/Data/Settings"
printf 'version = 2\nterms = 1\nnickname = "Teste"\nauto_update = false\nlanguage = "pt-BR"\n' \
    > "$place/Data/Settings/interface.toml"
"$place/Bando.AppImage" > "$photos/saida.txt" 2>&1 & pid=$!
timeout 30 bash -c "$(declare -f window); window" > /dev/null || fail "nenhuma janela"
sleep 5; photo inicio
kill -0 $pid || { cat "$photos/saida.txt"; fail "fechou sozinho"; }
id=$(window); xdotool windowfocus --sync "$id" || true
# Seis controles até “Criar nova sala”. Prova também o teclado.
for _ in 1 2 3 4 5 6; do xdotool key Tab; sleep 0.15; done; xdotool key Return; sleep 3; photo antes
press 960 592; sleep 8; photo sala
ls -la "$place/Data/Settings"
[ -s "$place/Data/Settings/identity.toml" ] || fail "não guardou a identidade"
[ "$(stat -c %a "$home/.config/BandoLargo/key")" = 600 ] || fail "a chave não está protegida"

echo "== abrir de novo não abre outro"
timeout 15 "$place/Bando.AppImage" > /dev/null 2>&1 || fail "abriu uma segunda cópia"
kill -0 $pid || fail "a primeira fechou"

echo "== outra pessoa entra na mesma sala"
press 1210 26; invite=$(xclip -selection clipboard -o)
[[ "$invite" == BANDO-* ]] || fail "não copiou o convite"
other="$home/Amiga"; mkdir -p "$other/Data/Settings"; cp "$real" "$other/"
printf 'version = 2\nterms = 1\nnickname = "Amiga"\nauto_update = false\nlanguage = "pt-BR"\n' \
    > "$other/Data/Settings/interface.toml"
"$other/$(basename "$real")" > "$photos/saida-amiga.txt" 2>&1 & friend=$!
sleep 6; press 562 250; press 517 341; sleep 2; photo amiga-antes; press 960 592
for _ in $(seq 30); do [ -s "$place/Data/Settings/people.toml" ] && break; sleep 1; done
sleep 8; photo amiga-na-sala
grep -q Amiga "$place/Data/Settings/people.toml" || fail "a primeira não viu a segunda"
grep -q Teste "$other/Data/Settings/people.toml" || fail "a segunda não viu a primeira"
kill $friend; wait $friend 2>/dev/null || true; sleep 4; photo sala-depois
kill $pid; wait $pid 2>/dev/null || true

echo "== pasta que não aceita escrita"
if [ "$(id -u)" != 0 ]; then
    closed="$home/fechada"; mkdir "$closed"; cp "$real" "$closed/"; chmod 555 "$closed"
    "$closed/$(basename "$real")" > /dev/null 2>&1 & pid=$!
    sleep 6; kill $pid; wait $pid 2>/dev/null || true; chmod 755 "$closed"
    [ -d "$home/.local/share/BandoLargo/Settings" ] || fail "não usou a pasta da pessoa"
    [ ! -e "$closed/Data" ] || fail "escreveu onde não devia"
fi

echo "== troca a si mesmo"
swap="$home/troca"; mkdir -p "$swap/Data/Settings"; cp "$old" "$swap/Outro nome.AppImage"
printf 'version = 2\nterms = 1\nnickname = "Fica"\n' > "$swap/Data/Settings/interface.toml"
cmp -s "$old" "$real" && fail "as duas versões são iguais"
python3 "$root/tools/release-server.py" "$release" "$version" & server=$!
trap 'kill $server' EXIT; sleep 1
"$swap/Outro nome.AppImage" & pid=$!
for _ in $(seq 60); do [ -e "$swap/Data/Update/update.json" ] && break; sleep 0.5; done
[ -e "$swap/Data/Update/update.json" ] || fail "não baixou"
kill $pid; wait $pid 2>/dev/null || true; sleep 1
"$swap/Outro nome.AppImage" & sleep 8; photo atualizado
cmp "$swap/Outro nome.AppImage" "$real" || fail "não virou a versão nova"
[ -x "$swap/Outro nome.AppImage" ] || fail "perdeu a permissão"
pgrep -f "Outro nome.AppImage" > /dev/null || fail "a nova não abriu"
grep -q Fica "$swap/Data/Settings/interface.toml" || fail "perdeu os dados"
ls -la "$swap"
pkill -f "Outro nome.AppImage" || true; sleep 2

echo "== troca no meio de uma chamada, e volta a ela"
call="$home/chamada"; mkdir -p "$call/Data/Settings"; cp "$old" "$call/Bando.AppImage"
printf 'version = 2\nterms = 1\nnickname = "Volta"\n' > "$call/Data/Settings/interface.toml"
"$call/Bando.AppImage" &
# O aviso de versão pronta empurra o resto da tela: esperar por ele deixa os botões no lugar certo.
for _ in $(seq 60); do [ -e "$call/Data/Update/update.json" ] && break; sleep 0.5; done
[ -e "$call/Data/Update/update.json" ] || fail "não baixou"
sleep 4; press 980 411; sleep 2; press 960 592; sleep 8; press 893 758; press 112 336; sleep 1; photo atualizar-na-chamada
press 855 156
for _ in $(seq 40); do cmp -s "$call/Bando.AppImage" "$real" && break; sleep 0.5; done
cmp "$call/Bando.AppImage" "$real" || fail "não trocou no meio da chamada"
sleep 14; photo de-volta-na-sala
printf nada | xclip -selection clipboard; press 1210 26
[[ "$(xclip -selection clipboard -o)" == BANDO-* ]] || fail "não voltou à sala"
grep -q resume "$call/Data/Settings/interface.toml" && fail "voltaria à sala para sempre"
pkill -f "$call/Bando.AppImage" || true
echo "tudo certo"
