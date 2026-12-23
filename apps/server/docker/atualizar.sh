#!/bin/sh
# Baixa a versão mais nova do servidor e liga de novo. O chat e os arquivos continuam em dados/.
cd "$(dirname "$0")" || exit 1
docker compose pull && docker compose up -d && docker image prune -f
