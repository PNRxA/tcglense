#!/usr/bin/env python3
"""compare.py BASE_plans.jsonl NEW_plans.jsonl [phase-prefix]  — per-request buffer/time deltas."""
import json, sys, statistics as st, collections
def load(f):
    d = {}
    for l in open(f):
        r = json.loads(l)
        if r['tag'] == 'baseline' or r['status'] != 200: continue
        d[(r['tag'], json.dumps(r['params'], sort_keys=True))] = r
    return d
a, b = load(sys.argv[1]), load(sys.argv[2])
pre = sys.argv[3] if len(sys.argv) > 3 else ''
keys = [k for k in a if k in b and k[0].startswith(pre)]
print(f'matched {len(keys)} of {len(a)} base / {len(b)} new requests (prefix {pre!r})')
mism = [k for k in keys if a[k].get('total_rows') != b[k].get('total_rows') or a[k]['bytes'] != b[k]['bytes']]
print('RESULT MISMATCHES (total_rows or body bytes differ):', len(mism))
for k in mism[:15]: print('   ', k[0], k[1][:80], a[k]['total_rows'], b[k]['total_rows'], a[k]['bytes'], b[k]['bytes'])
ba, bb = sum(a[k]['buffers'] for k in keys), sum(b[k]['buffers'] for k in keys)
ma, mb = sum(a[k]['ttfb_ms'] for k in keys), sum(b[k]['ttfb_ms'] for k in keys)
print(f'total buffers {ba} -> {bb} ({bb/ba:.3f}x)   total ttfb {ma/1000:.1f}s -> {mb/1000:.1f}s ({mb/ma:.3f}x)')
g = collections.defaultdict(list)
for k in keys:
    t = k[0].split('|'); fam = t[0] + '|' + (t[2] if t[0] in 'BC' else t[1]) + ('|' + t[3] if t[0] in 'AC' else '')
    g[fam].append(k)
rowsout = []
for fam, ks in g.items():
    rowsout.append((sum(b[k]['buffers'] for k in ks) / max(1, sum(a[k]['buffers'] for k in ks)), fam, len(ks),
                    max(a[k]['buffers'] for k in ks), max(b[k]['buffers'] for k in ks),
                    max(a[k]['ttfb_ms'] for k in ks), max(b[k]['ttfb_ms'] for k in ks)))
rowsout.sort(reverse=True)
n = int(sys.argv[4]) if len(sys.argv) > 4 else 25
print(f"{'family':46} {'n':>3} {'ratio':>6} {'maxbuf base':>11} {'maxbuf new':>10} {'maxms base':>10} {'maxms new':>9}")
print('--- worst (least improved / regressed)')
for r, fam, c, xa, xb, ta, tb in rowsout[:n]:
    print(f"{fam[:46]:46} {c:3d} {r:6.2f} {xa:11d} {xb:10d} {ta:10.0f} {tb:9.0f}")
print('--- best')
for r, fam, c, xa, xb, ta, tb in rowsout[-n:]:
    print(f"{fam[:46]:46} {c:3d} {r:6.2f} {xa:11d} {xb:10d} {ta:10.0f} {tb:9.0f}")
