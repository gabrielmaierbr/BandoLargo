"""Baixa o que o GitHub compilou e provou para Linux a partir do commit atual.

Uso: python tools/linux_artifact.py <destino>             o AppImage
     python tools/linux_artifact.py <destino> servidor    o servidor de grupo
Só aceita uma execução em que tudo passou. Usa a credencial que o Git já tem, sem mostrá-la.
"""

import io
import json
import os
import pathlib
import subprocess
import sys
import urllib.error
import urllib.request
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
API = "https://api.github.com/repos/gabrielmaierbr/BandoLargo"


def git(*words, **options):
    return subprocess.run(["git", *words], cwd=ROOT, check=True, capture_output=True, text=True, **options).stdout


def token():
    quiet = dict(os.environ, GCM_INTERACTIVE="never", GIT_TERMINAL_PROMPT="0")
    answer = git("credential", "fill", input="protocol=https\nhost=github.com\n\n", env=quiet)
    return dict(line.split("=", 1) for line in answer.splitlines() if "=" in line)["password"]


class Stay(urllib.request.HTTPRedirectHandler):
    """O endereço final é de outro servidor, que não pode receber a credencial."""

    def redirect_request(self, *_):
        return None


def main():
    target = pathlib.Path(sys.argv[1])
    headers = {"Authorization": f"Bearer {token()}", "User-Agent": "BandoLargo"}

    def ask(path):
        with urllib.request.urlopen(urllib.request.Request(API + path, headers=headers)) as answer:
            return json.load(answer)

    commit = git("rev-parse", "HEAD").strip()
    runs = ask(f"/actions/runs?head_sha={commit}&status=success")["workflow_runs"]
    # O servidor tem a execução dele, no mesmo commit.
    is_server = sys.argv[2:] == ["servidor"]
    name, artifact, inside = (
        ("Servidor", "servidor-amd64", "amd64/bandolargo-servidor")
        if is_server
        else ("Linux", f"linux-{commit}", "BandoLargo.AppImage")
    )
    runs = [run for run in runs if run["name"] == name]
    if not runs:
        sys.exit(f"Nenhuma execução de {name} aprovada no GitHub para o commit {commit[:7]}. Envie-o e espere.")
    found = ask(f"/actions/runs/{runs[0]['id']}/artifacts")["artifacts"]
    artifact = next(it for it in found if it["name"] == artifact)
    request = urllib.request.Request(artifact["archive_download_url"], headers=headers)
    try:
        urllib.request.build_opener(Stay).open(request)
        sys.exit("o GitHub respondeu de um jeito inesperado")
    except urllib.error.HTTPError as answer:
        address = answer.headers["Location"]
    with urllib.request.urlopen(address) as answer:
        package = zipfile.ZipFile(io.BytesIO(answer.read()))
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(package.read(inside))
    print(f"{target} de {commit[:7]}, {target.stat().st_size} bytes")


main()
