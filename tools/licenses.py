"""Reúne as licenças dos componentes que vão dentro do programa, em THIRD-PARTY-LICENSES.txt.

Uso: python tools/licenses.py [--check]
Com --check, só avisa se o arquivo está desatualizado ou se entrou uma licença não revisada.
"""

import hashlib
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-LICENSES.txt"
# Compatíveis com a GPL-3.0. Uma licença nova precisa ser lida antes de entrar aqui.
REVIEWED = {
    "0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0", "CC0-1.0",
    "CDLA-Permissive-2.0", "GPL-2.0-only", "ISC", "MIT", "MIT-0", "MPL-2.0", "OFL-1.1",
    "Unicode-3.0", "Unlicense", "Zlib",
}
NAMES = re.compile(r"^(licen[sc]e|copying|notice|unlicense|copyright)", re.I)


# O programa e o servidor de grupo dividem o mesmo arquivo.
PROGRAMS = ["bandolargo", "bandolargo-server"]
PLATFORMS = ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]


def shipped():
    """Pacotes de fora que entram no programa, em qualquer dos sistemas."""
    found = {}
    for platform in PLATFORMS:
        found.update((package["id"], package) for package in shipped_for(platform))
    return sorted(found.values(), key=lambda package: (package["name"], package["version"]))


def shipped_for(platform):
    command = ["cargo", "metadata", "--format-version", "1", "--locked",
               "--filter-platform", platform]
    data = json.loads(subprocess.run(command, cwd=ROOT, check=True, capture_output=True).stdout)
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    waiting = [key for key, package in packages.items() if package["name"] in PROGRAMS]
    seen = set()
    while waiting:
        key = waiting.pop()
        if key in seen:
            continue
        seen.add(key)
        for dependency in nodes[key]["deps"]:
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                waiting.append(dependency["pkg"])
    return [packages[key] for key in seen if packages[key]["source"]]


def main():
    texts, lines, strange = {}, [], []
    # As cópias em vendor não aparecem como de fora: cada uma precisa entrar aqui.
    extra = [
        ("Figtree (fonte)", "OFL-1.1", [ROOT / "assets/fonts/figtree/OFL.txt"]),
        ("NVENC API (NVIDIA) e nvenc-sys", "MIT", [ROOT / "crates/nvenc-sys/LICENSE"]),
        ("iced_winit 0.14.1, com limite de quadros", "MIT", [ROOT / "vendor/iced_winit/LICENSE"]),
        ("windows-capture 2.0.1, com duas imagens guardadas", "MIT",
         [ROOT / "vendor/windows-capture/LICENCE"]),
    ]
    for copy in (path for path in (ROOT / "vendor").iterdir() if path.is_dir()):
        if not any(copy in file.parents for _, _, files in extra for file in files):
            sys.exit(f"Falta a licença de vendor/{copy.name} em tools/licenses.py")
    entries = []
    for package in shipped():
        folder = pathlib.Path(package["manifest_path"]).parent
        files = sorted(path for path in folder.iterdir() if path.is_file() and NAMES.match(path.name))
        name = f"{package['name']} {package['version']}"
        # Sem texto próprio, a licença padrão pede pelo menos o nome de quem fez.
        if not files:
            name += f", de {', '.join(package['authors']) or package['repository']}"
        entries.append((name, package["license"] or "?", files))
    for name, license_, files in entries + extra:
        # Entre alternativas simples, basta uma servir.
        choices = [license_] if "(" in license_ else re.split(r" OR ", license_)
        ids = [set(re.findall(r"[A-Za-z0-9.+-]+", one)) - {"OR", "AND", "WITH"} for one in choices]
        if not any(one <= REVIEWED for one in ids):
            strange.append(f"{name}: {license_}")
        numbers = []
        for path in files:
            text = path.read_text(encoding="utf-8", errors="replace").strip().replace("\r\n", "\n")
            key = hashlib.sha256(re.sub(r"\s+", " ", text).encode()).hexdigest()
            numbers.append(texts.setdefault(key, (len(texts) + 1, text))[0])
        where = ", ".join(f"[{number}]" for number in dict.fromkeys(numbers)) or "texto padrão desta licença"
        lines.append(f"{name} — {license_} — {where}")
    head = ("Componentes de terceiros do BandoLargo\n\n"
            "O número indica o texto da licença, no fim do arquivo.\n\n")
    body = "\n\n".join(f"{'=' * 80}\n[{number}]\n{'=' * 80}\n\n{text}" for number, text in texts.values())
    content = head + "\n".join(lines) + "\n\n" + body + "\n"
    if strange:
        sys.exit("Licenças ainda não revisadas:\n" + "\n".join(strange))
    if "--check" in sys.argv:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != content:
            sys.exit("THIRD-PARTY-LICENSES.txt está desatualizado: rode python tools/licenses.py")
    else:
        OUT.write_text(content, encoding="utf-8", newline="\n")
    print(f"{len(lines)} componentes, {len(texts)} textos")


main()
