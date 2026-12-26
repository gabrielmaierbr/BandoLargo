"""Toca as músicas de uma pasta no canal de voz de quem pede.

    !tocar            a lista
    !tocar samba      a primeira que tiver isso no nome
    !radio            as rádios
    !radio samba      a primeira que tiver isso no nome
    !pular   !parar

    nekoyobu-servidor bot @chave.txt -- python musica.py C:/Musicas

As rádios ficam em radios.txt, na pasta das músicas, uma por linha: Nome = https://endereco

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


def radios():
    """Só as de quem cuida do bot: um endereço escrito no chat faria este computador abri-lo."""
    path = FOLDER / "radios.txt"
    lines = path.read_text(encoding="utf-8").splitlines() if path.exists() else []
    pairs = (line.split("=", 1) for line in lines if "=" in line)
    return {name.strip(): address.strip() for name, address in pairs}


def drop_first(voice):
    del queues.get(voice, [])[:1]


def play(voice):
    if queues.get(voice):
        song = queues[voice][0]
        do("play", voice=voice, file=str(song), title=song.stem)
    else:
        do("stop", voice=voice)


for event in events():
    if event["event"] == "music_end":
        voice = event["voice"]
        drop_first(voice)
        if queues.get(voice):
            play(voice)
    elif event["event"] == "error":
        log("erro:", event["why"])
    elif event["event"] == "message" and event["text"].startswith("!"):
        command, _, name = event["text"].partition(" ")
        voice, channel = event["author"]["voice"], event["channel"]
        if command not in ("!tocar", "!radio", "!pular", "!parar"):
            continue
        if command == "!radio" and not name:
            names = "\n".join(radios()) or "Nenhuma em radios.txt."
            do("say", channel=channel, text=names, reply_to=event["id"])
            continue
        if command == "!tocar" and not name:
            names = "\n".join(it.stem for it in songs()[:30]) or "A pasta está vazia."
            do("say", channel=channel, text=names, reply_to=event["id"])
        elif voice is None:
            do("say", channel=channel, text="Entre em um canal de voz antes.", reply_to=event["id"])
        elif command == "!parar":
            queues[voice] = []
            do("stop", voice=voice)
        elif command == "!radio":
            found = next((it for it in radios().items() if name.lower() in it[0].lower()), None)
            if found is None:
                do("say", channel=channel, text="Não achei essa.", reply_to=event["id"])
                continue
            queues[voice] = []
            do("play", voice=voice, live=found[1], title=found[0])
            do("react", message=event["id"], emoji="📻")
        elif command == "!pular":
            drop_first(voice)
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
