#!/bin/sh
# Linux sem Docker: deixa o servidor sempre ligado, inclusive depois de reiniciar a máquina.
# Uso: sudo sh instalar.sh          Para desfazer: sudo sh instalar.sh remover
[ "$(id -u)" = 0 ] || { echo "Rode com sudo: sudo sh instalar.sh"; exit 1; }
command -v systemctl > /dev/null || { echo "Este sistema não usa systemd."; exit 1; }
cd "$(dirname "$0")" || exit 1
place=$(pwd)
# Até a 0.20.0 o nome era outro. Quem já usava continua com o arquivo que tem.
program=nekoyobu-servidor
[ -f "$program" ] || program=bandolargo-servidor
units=/etc/systemd/system
stop() {
    [ -f "$units/$1.service" ] || return 0
    systemctl disable --now "$1"
    rm -f "$units/$1.service"; systemctl daemon-reload
}
if [ "$1" = remover ]; then
    stop nekoyobu; stop bandolargo
    echo "Pronto. O chat e os arquivos continuam em $place/dados."
    exit 0
fi
[ -f "$program" ] || { echo "Falta o nekoyobu-servidor nesta pasta."; exit 1; }
# Com a conta de quem é dona da pasta, e nunca com a de administrador, se houver outra.
owner=${SUDO_USER:-$(stat -c %U .)}
chmod +x "$program"
mkdir -p dados && chown -R "$owner" dados
# Os dois juntos disputariam a mesma porta.
stop bandolargo
cat > "$units/nekoyobu.service" <<UNIT
[Unit]
Description=Servidor do Nekoyobu
After=network-online.target
Wants=network-online.target

[Service]
User=$owner
WorkingDirectory=$place
ExecStart="$place/$program" dados
Restart=always
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=full

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload && systemctl enable --now nekoyobu || exit 1
sleep 2
"./$program" saude && echo "Ligado. Mensagens e código do dono: journalctl -u nekoyobu"
