"""Inclina uma fonte TrueType de contornos simples: o itálico que a Figtree daqui não tinha."""
import struct, sys, math
TAN = math.tan(math.radians(10))
def run(src, dst, bold):
    b = open(src, 'rb').read()
    n = struct.unpack('>H', b[4:6])[0]
    T = {}
    for i in range(n):
        tag, _, off, ln = struct.unpack('>4sIII', b[12+16*i:28+16*i]); T[tag] = bytearray(b[off:off+ln])
    head = T[b'head']; long = struct.unpack('>h', head[50:52])[0]; ng = struct.unpack('>H', T[b'maxp'][4:6])[0]
    L = struct.unpack(f'>{ng+1}I', T[b'loca'][:4*(ng+1)]) if long else [2*x for x in struct.unpack(f'>{ng+1}H', T[b'loca'][:2*(ng+1)])]
    G = T[b'glyf']; out = bytearray(); loca = [0]; box = [1e9, 1e9, -1e9, -1e9]
    hm = struct.unpack('>H', T[b'hhea'][34:36])[0]; hmtx = T[b'hmtx']
    for g in range(ng):
        d = bytes(G[L[g]:L[g+1]])
        if d:
            nc, x0, y0, x1, y1 = struct.unpack('>5h', d[:10])
            if nc >= 0:
                p = 10; ends = struct.unpack(f'>{nc}H', d[p:p+2*nc]); p += 2*nc
                il = struct.unpack('>H', d[p:p+2])[0]; p += 2 + il
                np = ends[-1]+1 if nc else 0; fl = []
                while len(fl) < np:
                    f = d[p]; p += 1; fl.append(f)
                    if f & 8: fl += [f]*d[p]; p += 1
                def coords(short, same):
                    nonlocal p; v = 0; r = []
                    for f in fl:
                        if f & short: v += d[p] if f & same else -d[p]; p += 1
                        elif not f & same: v += struct.unpack('>h', d[p:p+2])[0]; p += 2
                        r.append(v)
                    return r
                xs = coords(2, 16); ys = coords(4, 32)
                xs = [round(x + y*TAN) for x, y in zip(xs, ys)]
                o = bytearray(struct.pack('>5h', nc, min(xs, default=0), min(ys, default=0), max(xs, default=0), max(ys, default=0)))
                o += struct.pack(f'>{nc}H', *ends) + b'\0\0'
                F = bytearray(); X = bytearray(); Y = bytearray(); px = py = 0
                for f, x, y in zip(fl, xs, ys):
                    k = f & 0x41; dx, dy = x-px, y-py; px, py = x, y
                    if dx == 0: k |= 16
                    elif abs(dx) < 256: k |= 2 | (16 if dx > 0 else 0); X.append(abs(dx))
                    else: X += struct.pack('>h', dx)
                    if dy == 0: k |= 32
                    elif abs(dy) < 256: k |= 4 | (32 if dy > 0 else 0); Y.append(abs(dy))
                    else: Y += struct.pack('>h', dy)
                    F.append(k)
                o += F + X + Y; d = bytes(o)
            else:
                o = bytearray(d); p = 10
                while True:
                    f = struct.unpack('>H', o[p:p+2])[0]; q = p+4
                    assert f & 2, 'encaixe por pontos'
                    if f & 1:
                        dx, dy = struct.unpack('>2h', o[q:q+4]); struct.pack_into('>h', o, q, round(dx+dy*TAN)); q += 4
                    else:
                        dx, dy = struct.unpack('>2b', o[q:q+2]); nx = round(dx+dy*TAN); assert -128 <= nx < 128; struct.pack_into('>b', o, q, nx); q += 2
                    q += 2 if f & 8 else 4 if f & 0x40 else 8 if f & 0x80 else 0
                    if not f & 0x20: break
                    p = q
                struct.pack_into('>H', o, p, f & ~0x100)
                struct.pack_into('>4h', o, 2, round(x0+y0*TAN), y0, round(x1+y1*TAN), y1); d = bytes(o[:q])
            x0, y0, x1, y1 = struct.unpack('>4h', d[2:10])
            box = [min(box[0], x0), min(box[1], y0), max(box[2], x1), max(box[3], y1)]
            at = 4*g+2 if g < hm else 4*hm+2*(g-hm); struct.pack_into('>h', hmtx, at, x0)
            d += b'\0'*(-len(d) % 4)
        out += d; loca.append(len(out))
    T[b'glyf'] = out; T[b'loca'] = bytearray(struct.pack(f'>{ng+1}I', *loca)); struct.pack_into('>h', head, 50, 1)
    struct.pack_into('>4h', head, 36, *box); mac = struct.unpack('>H', head[44:46])[0]; struct.pack_into('>H', head, 44, mac | 2)
    struct.pack_into('>i', T[b'post'], 4, -10*65536)
    s = struct.unpack('>H', T[b'OS/2'][62:64])[0]; struct.pack_into('>H', T[b'OS/2'], 62, (s | 1) & ~0x40)
    # Nomes: o que é e de onde veio.
    nm = T[b'name']; _, cnt, so = struct.unpack('>3H', nm[:6]); keep = []
    for i in range(cnt):
        r = struct.unpack('>6H', nm[6+12*i:18+12*i]); t = bytes(nm[so+r[5]:so+r[5]+r[4]])
        if r[0] == 3:
            w = t.decode('utf-16-be')
            if r[3] in (2, 17): w = 'Bold Italic' if bold else 'Italic'
            if r[3] == 4: w = 'Figtree ' + ('Bold Italic' if bold else 'Italic')
            if r[3] == 6: w = 'Figtree-' + ('BoldItalic' if bold else 'Italic')
            if r[3] == 3: w += ';Italic'
            t = w.encode('utf-16-be'); keep.append((r[:4], t))
    store = bytearray(); rec = bytearray()
    for r, t in keep: rec += struct.pack('>6H', *r, len(t), len(store)); store += t
    T[b'name'] = bytearray(struct.pack('>3H', 0, len(keep), 6+len(rec)) + rec + store)
    for t in (b'fpgm', b'prep', b'cvt ', b'gasp', b'DSIG', b'hdmx', b'VDMX', b'LTSH'): T.pop(t, None)
    struct.pack_into('>I', head, 8, 0)
    csum = lambda d: sum(struct.unpack(f'>{(len(d)+3)//4}I', bytes(d)+b'\0'*(-len(d) % 4))) & 0xffffffff
    tags = sorted(T); k = len(tags); e = 1
    while e*2 <= k: e *= 2
    f = bytearray(struct.pack('>I4H', 0x10000, k, e*16, e.bit_length()-1, k*16-e*16)); off = 12+16*k; body = bytearray()
    for t in tags:
        f += struct.pack('>4sIII', t, csum(T[t]), off+len(body), len(T[t])); body += T[t] + b'\0'*(-len(T[t]) % 4)
    f += body; hoff = struct.unpack('>I', f[12+16*tags.index(b'head')+8:][:4])[0]
    struct.pack_into('>I', f, hoff+8, (0xB1B0AFBA - csum(f)) & 0xffffffff); open(dst, 'wb').write(f); print(dst, len(f), sorted(x.decode() for x in T))
D = 'assets/fonts/figtree/'
run(D+'Figtree-Regular.ttf', D+'Figtree-Italic.ttf', False); run(D+'Figtree-Bold.ttf', D+'Figtree-BoldItalic.ttf', True)
