"""Faz o papel do GitHub nos testes da atualização: serve os arquivos de um lançamento.

Uso: python tools/release-server.py <pasta> <versão> [porta]
"""

import http.server
import pathlib
import sys

FOLDER, VERSION = pathlib.Path(sys.argv[1]), sys.argv[2]
PORT = int(sys.argv[3]) if len(sys.argv) > 3 else 8799


class Releases(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        name = self.path.rsplit("/", 1)[-1]
        file = FOLDER / name
        known = self.path in (f"/latest/download/{name}", f"/download/v{VERSION}/{name}")
        found = known and file.is_file()
        body = file.read_bytes() if found else b""
        self.send_response(200 if found else 404)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Releases).serve_forever()
