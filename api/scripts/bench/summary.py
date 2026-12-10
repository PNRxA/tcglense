#!/usr/bin/env python3
"""summary.py PLANS.jsonl MODE [N] -- per-family table of a plans.py output.

MODE: B = per filter (default sort), A = per sort (no filter), C = filter / sort,
Cs = per sort across the filter matrix, D = per non-listing endpoint. Columns: median
page-1 and worst deep-page time to first byte and buffers; sorted by worst buffers.
"""
import json, sys, collections, statistics as st
f = sys.argv[1]; mode = sys.argv[2]
rows = [json.loads(l) for l in open(f)]
rows = [r for r in rows if r['tag'] != 'baseline' and r['status'] == 200]
def key(r):
    t = r['tag'].split('|')
    if mode == 'B' and t[0] == 'B': return t[2] or '(none)'
    if mode == 'A' and t[0] == 'A': return f"{t[3]} {t[4]}"
    if mode == 'C' and t[0] == 'C': return f"{t[2] or '(none)'} / {t[3]}"
    if mode == 'Cs' and t[0] == 'C': return t[3]
    if mode == 'D' and t[0] == 'D': return '|'.join(t[1:2])
    return None
g = collections.defaultdict(list)
for r in rows:
    k = key(r)
    if k is not None: g[k].append(r)
out = []
for k, rs in g.items():
    p1 = [r for r in rs if r['tag'].endswith('p1')] or rs
    dp = [r for r in rs if r['tag'].endswith('rand')] or rs
    out.append((max(r.get('buffers', 0) for r in rs), k, len(rs), rs[0].get('total_rows'),
                st.median(r['ttfb_ms'] for r in p1), max(r['ttfb_ms'] for r in dp),
                st.median(r.get('buffers', 0) for r in p1), max(r.get('buffers', 0) for r in dp)))
out.sort(reverse=True)
print(f"{'key':38} {'n':>3} {'total':>7} {'p1 ms':>7} {'deep ms':>8} {'p1 buf':>9} {'deep buf':>9}")
for _, k, n, tot, p1ms, dms, p1b, db in out[:int(sys.argv[3]) if len(sys.argv) > 3 else 200]:
    print(f"{k[:38]:38} {n:3d} {str(tot):>7} {p1ms:7.0f} {dms:8.0f} {int(p1b):9d} {int(db):9d}")
