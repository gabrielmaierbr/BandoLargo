"""O começo de qualquer bot: lê o que acontece, uma linha por vez, e responde do mesmo jeito."""

import json
import sys

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")


def events():
    for line in sys.stdin:
        yield json.loads(line)


def do(what, **rest):
    print(json.dumps({"do": what, **rest}, ensure_ascii=False), flush=True)


def log(*words):
    """Aparece na janela em que a ponte está aberta. A saída normal é só para as ordens."""
    print(*words, file=sys.stderr, flush=True)
