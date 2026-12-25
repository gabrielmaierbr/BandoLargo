#!/bin/sh
# Baixa a versão mais nova do servidor e liga de novo. O chat e os arquivos continuam em dados/.
cd "$(dirname "$0")" || exit 1
# O programa pode vir a trocar de nome: o arquivo e o serviço continuam com o que já têm.
for program in bandolargo-servidor nekoyobu-servidor; do
    [ -f "$program" ] || continue
    chmod +x "$program" 2> /dev/null
    "./$program" atualizar || exit 1
    for service in bandolargo nekoyobu; do
        if systemctl cat "$service" > /dev/null 2>&1; then
            sudo systemctl restart "$service" && echo "Ligado de novo."
        fi
    done
    exit 0
done
docker compose pull && docker compose up -d && docker image prune -f
