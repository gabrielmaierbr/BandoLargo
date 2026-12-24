#!/bin/sh
# Baixa a versão mais nova do servidor e liga de novo. O chat e os arquivos continuam em dados/.
cd "$(dirname "$0")" || exit 1
if [ -f bandolargo-servidor ]; then
    ./bandolargo-servidor atualizar || exit 1
    if systemctl cat bandolargo > /dev/null 2>&1; then
        sudo systemctl restart bandolargo && echo "Ligado de novo."
    fi
else
    docker compose pull && docker compose up -d && docker image prune -f
fi
