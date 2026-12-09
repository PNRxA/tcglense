#!/usr/bin/env python3
"""Join auto_explain JSON plans from the Postgres log onto bench.py's request records.

Usage: plans.py PG_LOG REQUESTS.jsonl OUT.jsonl

Needs the benchmarked API to be the only client of a local Postgres logging every plan:

    shared_preload_libraries = 'auto_explain'
    auto_explain.log_min_duration = 0
    auto_explain.log_analyze = on
    auto_explain.log_buffers = on
    auto_explain.log_format = 'json'
    auto_explain.log_timing = off
    log_line_prefix = '%m [%p] '
    log_timezone = 'UTC'

(plans.py reads the `%m` timestamp as UTC and matches it against bench.py's epoch windows,
so `log_timezone` must be UTC; it exits with an error when no plan parses.)

A statement belongs to the request whose wall-clock window it started and ended in (run
bench.py with --gap 0.012 so neighbouring requests cannot overlap). Adds per request:
db_ms, buffers (shared hit + read -- the hardware-independent cost), n_stmts, a per-statement
plan summary (scan nodes, sort methods) and the SQL text.
"""
import json, re, sys, datetime

log, reqs, out = sys.argv[1:4]
TS = re.compile(r'^(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d+) UTC \[(\d+)\] LOG:  duration: ([\d.]+) ms  plan:')
entries = []  # (epoch_end, duration_ms, plan_json)
cur = None
with open(log, errors='replace') as f:
    for line in f:
        m = TS.match(line)
        if m:
            if cur:
                entries.append(cur)
            t = datetime.datetime.strptime(m.group(1), '%Y-%m-%d %H:%M:%S.%f').replace(
                tzinfo=datetime.timezone.utc).timestamp()
            cur = [t, float(m.group(3)), []]
        elif cur is not None:
            if re.match(r'^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d', line):
                entries.append(cur)
                cur = None
            else:
                cur[2].append(line)
if cur:
    entries.append(cur)


def walk(node, acc):
    nt = node.get('Node Type', '')
    if 'Scan' in nt:
        acc.append(f"{nt}[{node.get('Index Name') or node.get('Relation Name') or ''}]"
                   f"x{node.get('Actual Loops', 1)}r{node.get('Actual Rows', 0)}")
    elif nt in ('Sort', 'Incremental Sort'):
        acc.append(f"{nt}({node.get('Sort Method', '')}{'/disk' if node.get('Sort Space Type') == 'Disk' else ''})")
    for ch in node.get('Plans', []):
        walk(ch, acc)


parsed = []
for t, dur, lines in entries:
    try:
        j = json.loads(''.join(lines))
    except ValueError:
        continue
    plan = j['Plan']
    acc = []
    walk(plan, acc)
    q = j.get('Query Text', '')
    kind = 'count' if 'num_items' in q or q.lstrip().upper().startswith('SELECT COUNT') else 'rows'
    parsed.append({'t': t, 'ms': dur, 'kind': kind,
                   'buf': plan.get('Shared Hit Blocks', 0) + plan.get('Shared Read Blocks', 0),
                   'temp': plan.get('Temp Written Blocks', 0),
                   'rows': plan.get('Actual Rows', 0), 'scans': ' '.join(acc)[:400],
                   'sql': re.sub(r'\s+', ' ', q)[:6000]})
parsed.sort(key=lambda p: p['t'])
if not parsed:
    sys.exit(f'plans.py: no auto_explain plans parsed from {log} -- is the log from a Postgres '
             "with log_timezone = 'UTC', log_line_prefix = '%m [%p] ' and the auto_explain "
             'settings in this header?')

with open(out, 'w') as o:
    i = 0
    for line in open(reqs):
        r = json.loads(line)
        if 'w0' not in r:
            continue
        stmts = [p for p in parsed if r['w0'] - 0.0005 <= p['t'] - p['ms'] / 1000 and p['t'] <= r['w1'] + 0.004]
        r['db_ms'] = round(sum(p['ms'] for p in stmts), 1)
        r['buffers'] = sum(p['buf'] for p in stmts)
        r['n_stmts'] = len(stmts)
        r['stmts'] = [{k: p[k] for k in ('kind', 'ms', 'buf', 'temp', 'rows', 'scans')} for p in stmts]
        r['sql'] = [p['sql'] for p in stmts]
        o.write(json.dumps(r) + '\n')
print(len(parsed), 'plans')
