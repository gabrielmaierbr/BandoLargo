#!/bin/sh
# Linux sem Docker: deixa o servidor sempre ligado, inclusive depois de reiniciar a máquina.
# Uso: sudo sh instalar.sh          Para desfazer: sudo sh instalar.sh remover
[ "$(id -u)" = 0 ] || { echo "Rode com sudo: sudo sh instalar.sh"; exit 1; }
command -v systemctl > /dev/null || { echo "Este sistema não usa systemd."; exit 1; }
cd "$(dirname "$0")" || exit 1
place=$(pwd)
# O programa pode vir a trocar de nome: vale o arquivo que estiver aqui.
program=bandolargo-servidor
[ -f "$program" ] || program=nekoyobu-servidor
unit=/etc/systemd/system/bandolargo.service
if [ "$1" = remover ]; then
    systemctl disable --now bandolargo
    rm -f "$unit"; systemctl daemon-reload
    echo "Pronto. O chat e os arquivos continuam em $place/dados."
    exit 0
fi
[ -f "$program" ] || { echo "Falta o bandolargo-servidor nesta pasta."; exit 1; }
# Com a conta de quem é dona da pasta, e nunca com a de administrador, se houver outra.
owner=${SUDO_USER:-$(stat -c %U .)}
chmod +x "$program"
mkdir -p dados && chown -R "$owner" dados
cat > "$unit" <<UNIT
[Unit]
Description=Servidor do BandoLargo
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
systemctl daemon-reload && systemctl enable --now bandolargo || exit 1
sleep 2
"./$program" saude && echo "Ligado. Mensagens e código do dono: journalctl -u bandolargo"
