"""Conta aos programas que há uma versão nova: põe a descrição assinada no ramo `atualizacoes`.

Uso: python tools/announce.py
Rodar por último, com o lançamento e os zips já no ar. Lê dist/atualizacoes, feita por
tools/release.ps1, e confere que os zips publicados são os que ela descreve.
"""

import hashlib
import json
import pathlib
import subprocess
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
FOLDER = ROOT / "dist" / "atualizacoes"
RELEASES = "https://github.com/gabrielmaierbr/BandoLargo/releases/download"
BRANCH = "atualizacoes"
ABOUT = """# Atualização automática

O BandoLargo lê os arquivos deste ramo para saber se há versão nova. Eles são trocados a cada
lançamento, e a assinatura prova que vieram do dono do projeto. Para baixar o programa, veja os
[lançamentos](https://github.com/gabrielmaierbr/BandoLargo/releases/latest).
"""


def git(*words, data=None):
    done = subprocess.run(["git", *words], cwd=ROOT, input=data, capture_output=True)
    if done.returncode:
        raise SystemExit(done.stderr.decode(errors="replace"))
    return done.stdout.decode().strip()


manifest = json.loads((FOLDER / "update.json").read_bytes())
version = manifest["version"]
for name, package in (
    (f"BandoLargo-{version}-windows-x64.zip", manifest["package"]),
    (f"BandoLargo-{version}-linux-x64.zip", manifest["linux"]["package"]),
    (f"BandoLargo-Servidor-{version}-windows-x64.zip", manifest["server"]["package"]),
    (f"BandoLargo-Servidor-{version}-linux-x64.zip", manifest["linux_server"]["package"]),
):
    with urllib.request.urlopen(f"{RELEASES}/v{version}/{name}") as answer:
        data = answer.read()
    if (len(data), hashlib.sha256(data).hexdigest()) != (package["size"], package["sha256"]):
        raise SystemExit(f"{name} publicado não é o que foi assinado")

files = {"README.md": ABOUT.encode()}
files |= {name: (FOLDER / name).read_bytes() for name in ("update.json", "update.json.sig")}
lines = (f"100644 blob {git('hash-object', '-w', '--stdin', data=data)}\t{name}\n" for name, data in files.items())
tree = git("mktree", data="".join(lines).encode())
# Sempre um commit só: o que vale é a última versão.
commit = git("commit-tree", tree, "-m", f"Versão {version}")
git("push", "--force", "origin", f"{commit}:refs/heads/{BRANCH}")
print(f"Os programas já podem encontrar a {version}")
