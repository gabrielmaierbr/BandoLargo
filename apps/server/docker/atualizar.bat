@echo off
rem Os dados continuam.
cd /d "%~dp0"
if exist bandolargo-servidor.exe (
  bandolargo-servidor.exe atualizar
) else if exist nekoyobu-servidor.exe (
  nekoyobu-servidor.exe atualizar
) else (
  docker compose pull && docker compose up -d && docker image prune -f
)
pause
