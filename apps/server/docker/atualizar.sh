#!/bin/sh
# Baixa a versão mais nova do servidor e liga de novo. O chat e os arquivos continuam em dados/.
cd "$(dirname "$0")" || exit 1
# update.sh e actualizar.sh são este mesmo, com as mensagens em inglês.
started="Ligado de novo."
[ "$SERVER_LANG" = en ] && started="Started again."
# O programa pode vir a trocar de nome: o arquivo e o serviço continuam com o que já têm.
for program in bandolargo-servidor nekoyobu-servidor; do
    [ -f "$program" ] || continue
    chmod +x "$program" 2> /dev/null
    "./$program" atualizar || exit 1
    for service in bandolargo nekoyobu; do
        if systemctl cat "$service" > /dev/null 2>&1; then
            sudo systemctl restart "$service" && echo "$started"
        fi
    done
    exit 0
done
# No Docker, o nome novo é outra imagem. Se ela já existe, o compose.yml passa a usá-la.
old=ghcr.io/gabrielmaierbr/bandolargo-servidor
new=ghcr.io/gabrielmaierbr/nekoyobu-servidor
if grep -q "$old:latest" compose.yml && docker pull -q "$new:latest" > /dev/null 2>&1; then
    cp compose.yml compose.yml.antes && sed "s#$old#$new#" compose.yml.antes > compose.yml
fi
docker compose pull && docker compose up -d && docker image prune -f
