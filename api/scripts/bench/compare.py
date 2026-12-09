#!/usr/bin/env python3
"""compare.py BASE_plans.jsonl NEW_plans.jsonl [phase-prefix] [n]  — per-request buffer/time deltas.

A request is keyed by (tag, path, params): several phase-D tags vary only the id in the path.
Every status is kept. A RESULT MISMATCH is a key present in only one run, a status that
differs between the runs, or — for a request that answered 200 in both — a different `total`
or body size. The buffer/time aggregates cover only the keys that answered 200 in both runs.
"""
import json, sys, collections


def load(f):
    d = {}
    for l in open(f):
        r = json.loads(l)
        if r['tag'] == 'baseline':
            continue
        d[(r['tag'], r.get('path', ''), json.dumps(r['params'], sort_keys=True))] = r
    return d


def ratio(new, old):
    return f'{new / old:.3f}x' if old else 'n/a'


a, b = load(sys.argv[1]), load(sys.argv[2])
pre = sys.argv[3] if len(sys.argv) > 3 else ''
keys_all = sorted(k for k in set(a) | set(b) if k[0].startswith(pre))
keys = [k for k in keys_all if k in a and k in b and a[k]['status'] == b[k]['status'] == 200]
print(f'matched {len(keys)} requests answering 200 in both runs, of {len(keys_all)} '
      f'(base {len(a)} / new {len(b)}; prefix {pre!r})')


def mismatch(k):
    if k not in a or k not in b:
        return True
    if a[k]['status'] != b[k]['status']:
        return True
    return a[k]['status'] == 200 and (
        a[k].get('total_rows') != b[k].get('total_rows') or a[k]['bytes'] != b[k]['bytes'])


mism = [k for k in keys_all if mismatch(k)]
print('RESULT MISMATCHES (only in one run, status differs, or total_rows / body bytes differ):',
      len(mism))
for k in mism[:25]:
    ra, rb = a.get(k, {}), b.get(k, {})
    print('   ', k[0], k[1][:60], k[2][:70],
          'status', ra.get('status', '-'), '->', rb.get('status', '-'),
          'total', ra.get('total_rows', '-'), '->', rb.get('total_rows', '-'),
          'bytes', ra.get('bytes', '-'), '->', rb.get('bytes', '-'))
ba, bb = sum(a[k]['buffers'] for k in keys), sum(b[k]['buffers'] for k in keys)
ma, mb = sum(a[k]['ttfb_ms'] for k in keys), sum(b[k]['ttfb_ms'] for k in keys)
print(f'total buffers {ba} -> {bb} ({ratio(bb, ba)})   '
      f'total ttfb {ma/1000:.1f}s -> {mb/1000:.1f}s ({ratio(mb, ma)})')
if ba == 0 and bb == 0:
    print('NOTE: no buffers in either run -- did plans.py parse any auto_explain plans?')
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
