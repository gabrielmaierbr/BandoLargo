"""Dá as boas-vindas a quem entra e manda um aviso por dia, em uma hora certa.

    bandolargo-servidor bot @chave.txt -- python avisos.py geral 20:00 "Hoje tem jogo?"
"""

import sys
import threading
import time

from base import do, events, log

CHANNEL, HOUR, WORDS = sys.argv[1:4]


def remind():
    last = None
    while True:
        now = time.localtime()
        if time.strftime("%H:%M", now) == HOUR and last != now.tm_yday:
            last = now.tm_yday
            do("say", channel=CHANNEL, text=WORDS)
        time.sleep(20)


threading.Thread(target=remind, daemon=True).start()
for event in events():
    if event["event"] == "joined":
        do("say", channel=CHANNEL, text=f"Chegou gente nova: **{event['member']['name']}** 👋")
    elif event["event"] == "error":
        log("erro:", event["why"])
