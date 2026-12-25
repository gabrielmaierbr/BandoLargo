#!/bin/sh
# Downloads the latest server version and starts it again. Same as atualizar.sh.
cd "$(dirname "$0")" && SERVER_LANG=en exec sh ./atualizar.sh
