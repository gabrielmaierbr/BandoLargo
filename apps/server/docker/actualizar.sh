#!/bin/sh
# Descarga la versión más nueva del servidor y lo enciende de nuevo. Same as atualizar.sh.
cd "$(dirname "$0")" && SERVER_LANG=en exec sh ./atualizar.sh
