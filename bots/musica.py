"""Toca as músicas de uma pasta no canal de voz de quem pede.

    !tocar            a lista
    !tocar samba      a primeira que tiver isso no nome
    !pular   !parar

    bandolargo-servidor bot @chave.txt -- python musica.py C:/Musicas

Precisa do ffmpeg instalado. Toque só o que você pode tocar.
"""

import pathlib
import sys

from base import do, events, log

FOLDER = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "musicas")
KINDS = {".mp3", ".flac", ".ogg", ".opus", ".wav", ".m4a"}
queues = {}  # canal de voz: o que falta tocar


def songs():
    return sorted(it for it in FOLDER.iterdir() if it.suffix.lower() in KINDS)


def play(voice):
    if queues.get(voice):
        song = queues[voice][0]
        do("play", voice=voice, file=str(song), title=song.stem)
    else:
        do("stop", voice=voice)


for event in events():
    if event["event"] == "music_end":
        voice = event["voice"]
        queues.get(voice, [None]).pop(0)
        if queues.get(voice):
            play(voice)
    elif event["event"] == "error":
        log("erro:", event["why"])
    elif event["event"] == "message" and event["text"].startswith("!"):
        command, _, name = event["text"].partition(" ")
        voice, channel = event["author"]["voice"], event["channel"]
        if command not in ("!tocar", "!pular", "!parar"):
            continue
        if command == "!tocar" and not name:
            names = "\n".join(it.stem for it in songs()[:30]) or "A pasta está vazia."
            do("say", channel=channel, text=names, reply_to=event["id"])
        elif voice is None:
            do("say", channel=channel, text="Entre em um canal de voz antes.", reply_to=event["id"])
        elif command == "!parar":
            queues[voice] = []
            do("stop", voice=voice)
        elif command == "!pular":
            queues.get(voice, [None]).pop(0)
            play(voice)
        else:
            found = next((it for it in songs() if name.lower() in it.stem.lower()), None)
            if found is None:
                do("say", channel=channel, text="Não achei essa.", reply_to=event["id"])
                continue
            queue = queues.setdefault(voice, [])
            queue.append(found)
            do("react", message=event["id"], emoji="🎵")
            if len(queue) == 1:
                play(voice)
