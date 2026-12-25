"""Apaga mensagens com palavras proibidas e quem repete demais. O bot precisa de um cargo que apague
mensagens.

    bandolargo-servidor bot @chave.txt -- python moderacao.py palavra1 palavra2
"""

import sys
import time

from base import do, events, log

WORDS = [word.lower() for word in sys.argv[1:]]
MOST, SECONDS = 6, 8  # tantas mensagens neste tempo
recent = {}

for event in events():
    if event["event"] == "ready":
        log("de olho em", event["server"])
    elif event["event"] == "error":
        log("erro:", event["why"])
    elif event["event"] == "message" and event["author"] and event["author"]["role"] == "member":
        who, now = event["author"]["key"], time.monotonic()
        times = [it for it in recent.get(who, []) if now - it < SECONDS] + [now]
        recent[who] = times
        is_bad = any(word in event["text"].lower() for word in WORDS)
        if is_bad or len(times) > MOST:
            do("delete", message=event["id"])
