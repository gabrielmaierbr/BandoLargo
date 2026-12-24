"""Traduz um registro de falha do Windows: de BandoLargo.exe+0x123 para a função e a linha.

Uso: python tools/decifrar.py <arquivo com o registro> [pasta com o BandoLargo.pdb]
Sem a pasta, usa dist/simbolos/<versão>, que tools/release.ps1 guarda a cada lançamento.
"""
import ctypes as c
import re
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8")
log = Path(sys.argv[1]).read_text(encoding="utf-8")
version = re.search(r"BandoLargo (\S+)", log)[1]
root = Path(__file__).parent.parent
folder = Path(sys.argv[2]) if len(sys.argv) > 2 else root / "dist" / "simbolos" / version
pdb = next(folder.glob("BandoLargo.pdb"))
help_ = c.WinDLL("dbghelp")
me = c.c_void_p(1)
BASE = 0x140000000


class Symbol(c.Structure):
    _fields_ = [("SizeOfStruct", c.c_ulong), ("TypeIndex", c.c_ulong), ("Reserved", c.c_ulonglong * 2),
                ("Index", c.c_ulong), ("Size", c.c_ulong), ("ModBase", c.c_ulonglong), ("Flags", c.c_ulong),
                ("Value", c.c_ulonglong), ("Address", c.c_ulonglong), ("Register", c.c_ulong),
                ("Scope", c.c_ulong), ("Tag", c.c_ulong), ("NameLen", c.c_ulong), ("MaxNameLen", c.c_ulong),
                ("Name", c.c_char * 1024)]


class Line(c.Structure):
    _fields_ = [("SizeOfStruct", c.c_ulong), ("Key", c.c_void_p), ("LineNumber", c.c_ulong),
                ("FileName", c.c_char_p), ("Address", c.c_ulonglong)]


help_.SymSetOptions(0x10 | 0x2)
help_.SymInitialize(me, None, False)
help_.SymLoadModuleEx.restype = c.c_ulonglong
help_.SymLoadModuleEx.argtypes = [c.c_void_p, c.c_void_p, c.c_char_p, c.c_char_p, c.c_ulonglong, c.c_ulong,
                                  c.c_void_p, c.c_ulong]
size = max(pdb.stat().st_size, 0x10000000)
if not help_.SymLoadModuleEx(me, None, str(pdb).encode("mbcs"), None, BASE, min(size, 0x7FFFFFFF), None, 0):
    sys.exit("Não deu para ler os símbolos.")
help_.SymFromAddr.argtypes = [c.c_void_p, c.c_ulonglong, c.POINTER(c.c_ulonglong), c.POINTER(Symbol)]
help_.SymGetLineFromAddr64.argtypes = [c.c_void_p, c.c_ulonglong, c.POINTER(c.c_ulong), c.POINTER(Line)]


def name(found):
    at = BASE + int(found[1], 16)
    symbol, far = Symbol(SizeOfStruct=88, MaxNameLen=1000), c.c_ulonglong()
    line, near = Line(SizeOfStruct=c.sizeof(Line)), c.c_ulong()
    words = found[0]
    if help_.SymFromAddr(me, at, c.byref(far), c.byref(symbol)):
        words += "  " + symbol.Name.decode("utf-8", "replace")
    if help_.SymGetLineFromAddr64(me, at, c.byref(near), c.byref(line)):
        words += f"  ({line.FileName.decode('utf-8', 'replace')}:{line.LineNumber})"
    return words


print(re.sub(r"BandoLargo\.exe\+0x([0-9a-f]+)", name, log))
