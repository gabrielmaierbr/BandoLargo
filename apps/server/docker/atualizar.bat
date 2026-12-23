@echo off
rem Baixa a versao mais nova do servidor e liga de novo. O chat e os arquivos continuam em dados.
cd /d "%~dp0"
if exist bandolargo-servidor.exe (
  bandolargo-servidor.exe atualizar
) else (
  docker compose pull && docker compose up -d && docker image prune -f
)
pause
