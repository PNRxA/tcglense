#!/usr/bin/env python3
"""Sequential HTTP benchmark of the TCGLense public read endpoints.

Usage: bench.py BASE_URL OUT.jsonl [--rate 3.0] [--gap 0] [--phases B,A,D,C] [--seed N]

Phases: A = the unfiltered card listing under every sort and direction; B = ~95 search
filters at the default sort; C = representative filters x every sort; D = everything that
is not the all-cards listing (sets, drops, card detail, universal search, autocomplete,
preview, sealed products, precons, the release calendar).

Every listing request asks for page 1 (to learn the total) and then random deeper pages
with a jittered page_size, so neither a CDN nor a warm cache can answer it. One request at
a time, at most --rate per second (the public catalog allows 300/min per IP -- keep it at 3
against a real deployment). Each request is one JSON line: tag, params, status, ttfb_ms,
total_rows, the edge cache status, and wall-clock w0/w1 for plans.py to join plans onto.

The same --seed replays the same requests as long as the catalog's totals are unchanged,
which is what makes two runs comparable (compare.py also checks total + body size match).
"""
import json
import random
import sys
import time
import urllib.parse
import urllib.request
import urllib.error
import ssl
import http.client

BASE = sys.argv[1].rstrip('/')
OUT = sys.argv[2]
args = sys.argv[3:]


def opt(name, default):
    if name in args:
        return args[args.index(name) + 1]
    return default


RATE = float(opt('--rate', '3.0'))
GAP = float(opt('--gap', '0'))
PHASES = opt('--phases', 'A,B,C,D').split(',')
rng = random.Random(int(opt('--seed', str(int(time.time())))))
GAME = '/api/games/mtg'

SORTS = ['name', 'set', 'released', 'rarity', 'color', 'cmc', 'power', 'toughness',
         'usd', 'eur', 'tix', 'edhrec', 'artist', 'number']

FILTERS = [
    'dragon', 'sol ring', 'of the', '!"Lightning Bolt"',
    't:creature', 't:legendary t:dragon', '-t:land', 't:instant or t:sorcery',
    'o:"draw a card"', 'o:flying o:trample', 'o:/whenever .* dies/', 'fo:lifelink',
    'c:r', 'c>=uw', 'c:colorless', 'id:esper', 'id<=bant', 'c=wubrg',
    'cmc>=7', 'cmc:3', 'mv:even', 'pow>tou', 'pow>=10', 'tou<2',
    'usd>=50', 'usd<1', 'eur>10', 'tix>5', 'usdfoil>100',
    'r:mythic', 'r>=rare', 'r:common',
    's:cmr', 'e:sld', 'st:commander', 'st:core',
    'year>=2020', 'year=1994', 'date>=2023-01-01',
    'f:commander', 'f:standard', 'banned:legacy', 'f:pauper',
    'kw:flying', 'kw:ward',
    'a:"rebecca guay"', 'ft:death', 'wm:phyrexian', 'border:borderless', 'frame:1993',
    'is:foil', 'is:nonfoil', 'is:etched', 'is:reprint', 'not:reprint', 'is:promo',
    'is:fullart', 'is:commander', 'is:permanent', 'is:spell', 'is:vanilla',
    'is:reserved', 'is:rainbowfoil',
    'art:squirrel', 'art:animal', 'art:dragon art:fire',
    'prints>=20', 'sets>5', 'prints=1',
    'unique:cards t:dragon', 'unique:art t:dragon', 'unique:cards', 'unique:art',
    'lang:ja', 'game:paper', 'layout:transform', 'produces:g', 'm:{2}{U}{U}',
    't:creature c:g cmc<=3 usd<1', '(t:elf or t:goblin) -is:reprint',
    'f:commander id<=golgari t:creature', 'o:destroy t:instant c:b usd<5',
    'has:watermark', 'stamp:oval', 'artists>1', 'cn:1', 'cn>300',
]

# Representative filters crossed with every sort.
CROSS = ['', 't:creature', 'c:r', 'usd>=50', 'f:commander', 'is:foil', 'art:animal',
         'unique:cards', 'o:"draw a card"', 'dragon', 's:cmr', 'prints>=20',
         't:creature c:g cmc<=3 usd<1', 'r:mythic']

ctx = ssl.create_default_context()
results = open(OUT, 'a')
last = [0.0]


def fetch(path, params, tag):
    """GET, return (parsed json | None, record)."""
    qs = urllib.parse.urlencode({k: v for k, v in params.items() if v not in (None, '')})
    url = f'{BASE}{path}' + (f'?{qs}' if qs else '')
    for attempt in range(4):
        wait = last[0] + 1.0 / RATE - time.time()
        if wait > 0:
            time.sleep(wait)
        last[0] = time.time()
        req = urllib.request.Request(url, headers={'User-Agent': 'tcglense-bench/1.0',
                                                   'Accept-Encoding': 'identity'})
        t0 = time.perf_counter()
        w0 = time.time()
        status, body, hdrs, ttfb = 0, b'', {}, None
        try:
            with urllib.request.urlopen(req, timeout=120, context=ctx) as r:
                first = r.read(1)
                ttfb = time.perf_counter() - t0
                body = first + r.read()
                status, hdrs = r.status, dict(r.headers)
        except urllib.error.HTTPError as e:
            ttfb = time.perf_counter() - t0
            status, hdrs = e.code, dict(e.headers)
            body = e.read()
        except (urllib.error.URLError, http.client.HTTPException, OSError) as e:
            ttfb = time.perf_counter() - t0
            status, body = -1, str(e).encode()
        total = time.perf_counter() - t0
        if status == 429:
            time.sleep(float(hdrs.get('Retry-After', 5)) + 1)
            continue
        break
    data = None
    if status == 200:
        try:
            data = json.loads(body)
        except ValueError:
            pass
    rec = {'w0': round(w0, 4), 'w1': round(time.time(), 4), 'tag': tag, 'path': path, 'params': params, 'status': status,
           'ttfb_ms': round(ttfb * 1000, 1), 'total_ms': round(total * 1000, 1),
           'bytes': len(body), 'cf': hdrs.get('cf-cache-status') or hdrs.get('CF-Cache-Status'),
           'age': hdrs.get('age') or hdrs.get('Age'),
           'total_rows': (data or {}).get('total') if isinstance(data, dict) else None,
           'err': body[:200].decode('utf-8', 'replace') if status != 200 else None}
    results.write(json.dumps(rec) + '\n')
    results.flush()
    if GAP:
        time.sleep(GAP)
    return data, rec


def psize():
    return rng.randint(55, 65)


def paged(path, base_params, tag, random_pages=2, page_cap=None):
    """Page 1 (learn total), then `random_pages` random deeper pages."""
    ps = psize()
    data, rec = fetch(path, {**base_params, 'page': 1, 'page_size': ps}, tag + '|p1')
    total = (data or {}).get('total') if isinstance(data, dict) else None
    if not total:
        return rec
    for _ in range(random_pages):
        ps = psize()
        pages = max(1, -(-total // ps))
        if page_cap:
            pages = min(pages, page_cap)
        if pages < 2:
            break
        fetch(path, {**base_params, 'page': rng.randint(2, pages), 'page_size': ps},
              tag + '|rand')
    return rec


def baseline(n=8):
    for _ in range(n):
        fetch('/api/health', {}, 'baseline')


def phase_a():
    """No filter x every sort x both directions."""
    for s in SORTS:
        for d in ('asc', 'desc'):
            paged(f'{GAME}/cards', {'sort': s, 'dir': d}, f'A|cards||{s}|{d}', random_pages=3)


def phase_b():
    """Every filter at the default sort."""
    paged(f'{GAME}/cards', {}, 'B|cards||default|', random_pages=3)
    for q in FILTERS:
        paged(f'{GAME}/cards', {'q': q}, f'B|cards|{q}|default|')


def phase_c():
    """Representative filters x every sort (one random direction each)."""
    for q in CROSS:
        for s in SORTS:
            d = rng.choice(['asc', 'desc'])
            paged(f'{GAME}/cards', {'q': q, 'sort': s, 'dir': d}, f'C|cards|{q}|{s}|{d}',
                  random_pages=1)


def phase_d():
    """Everything that isn't the all-cards listing."""
    sets = (fetch(f'{GAME}/sets', {}, 'D|sets')[0] or {}).get('data', [])
    codes = [s['code'] for s in sets]
    big = sorted(sets, key=lambda s: -s.get('card_count', 0))[:40]
    sample_sets = rng.sample(codes, min(12, len(codes))) + [s['code'] for s in rng.sample(big, 8)]
    card_ids = []
    for code in sample_sets:
        for inc in (None, 'true'):
            s = rng.choice(SORTS)
            data, _ = fetch(f'{GAME}/sets/{code}/cards',
                            {'page': 1, 'page_size': psize(), 'include_related': inc,
                             'sort': s, 'dir': rng.choice(['asc', 'desc'])},
                            f'D|set-cards|{"related" if inc else "plain"}|{s}')
            for c in (data or {}).get('data', [])[:6]:
                card_ids.append(c['id'])
        fetch(f'{GAME}/sets/{code}', {}, 'D|set-one')
        fetch(f'{GAME}/sets/{code}/subtypes', {'page': 1, 'page_size': rng.randint(8, 12)},
              'D|set-subtypes')
        for q in ('t:creature', 'usd>5', 'is:foil'):
            fetch(f'{GAME}/sets/{code}/cards', {'q': q, 'page': 1, 'page_size': psize()},
                  f'D|set-cards-q|{q}')
    for code in ('sld', 'slz'):
        for _ in range(4):
            fetch(f'{GAME}/sets/{code}/drops', {'page': rng.randint(1, 12),
                                                'page_size': rng.randint(8, 14)}, 'D|drops')
        fetch(f'{GAME}/sets/{code}/drops', {'q': 't:creature', 'page': 1,
                                            'page_size': rng.randint(8, 14)}, 'D|drops-q')
    rng.shuffle(card_ids)
    for cid in card_ids[:30]:
        fetch(f'{GAME}/cards/{cid}', {}, 'D|card-detail')
        fetch(f'{GAME}/cards/{cid}/prints', {}, 'D|card-prints')
        fetch(f'{GAME}/cards/{cid}/prices', {'range': rng.choice(['7d', '30d', '1y', '2y', '3y', 'all', None])},
              'D|card-prices')
        fetch(f'{GAME}/cards/{cid}/sealed', {}, 'D|card-sealed')
        fetch(f'{GAME}/cards/{cid}/precons', {'page': 1, 'page_size': psize()}, 'D|card-precons')
        fetch(f'{GAME}/cards/{cid}/combos', {}, 'D|card-combos')
        fetch(f'{GAME}/cards/{cid}/rulings', {}, 'D|card-rulings')
        fetch(f'{GAME}/cards/{cid}/art-tags', {}, 'D|card-art-tags')
    words = ['sol', 'dragon', 'bolt', 'the', 'elf', 'commander', 'secret', 'lair', 'ring',
             'jace', 'sol ring cmr', 'cmr 129', 'bloomburrow', 'legends', 'x', 'of', 'ar',
             'black lotus', 'collector booster', 'starter', 'a b c', 'fire ice', 'zz',
             'lightning', 'modern horizons', '2024', 'bundle', 'fo', 'gift']
    for w in words:
        fetch(f'{GAME}/search', {'q': w, 'limit': rng.randint(5, 10)}, f'D|search|{w}')
        fetch(f'{GAME}/card-names', {'q': w, 'limit': rng.randint(8, 25)}, f'D|card-names|{w}')
        fetch(f'{GAME}/art-tags', {'q': w, 'limit': rng.randint(8, 50)}, f'D|art-tags|{w}')
        fetch(f'{GAME}/cards/preview', {'q': w, 'limit': rng.randint(6, 25)}, f'D|preview|{w}')
    for q in ('kw:flying', 't:creature', 'art:animal', 'unique:cards', 'usd>=50', 'f:commander'):
        for s in ('name', 'usd', 'edhrec', 'released'):
            fetch(f'{GAME}/cards/preview', {'q': q, 'sort': s, 'limit': rng.randint(6, 25)},
                  f'D|preview|{q}|{s}')
    fetch(f'{GAME}/art-tags', {}, 'D|art-tags-all')
    fetch(f'{GAME}/keywords', {}, 'D|keywords')
    fetch(f'{GAME}/formats', {}, 'D|formats')
    fetch(f'{GAME}/status', {}, 'D|status')
    # Sealed products
    pf = fetch(f'{GAME}/products/facets', {}, 'D|product-facets')[0] or {}
    ptypes = [None]
    for v in pf.values() if isinstance(pf, dict) else []:
        if isinstance(v, list):
            for t in v:
                if isinstance(t, dict) and 'type' in t:
                    ptypes.append(t['type'])
                elif isinstance(t, dict) and 'key' in t:
                    ptypes.append(t['key'])
    product_ids = []
    for s in ('name', 'price', 'released'):
        for d in ('asc', 'desc'):
            for q in (None, 'booster', 'commander deck', 'secret lair'):
                ps = psize()
                data, _ = fetch(f'{GAME}/products', {'q': q, 'sort': s, 'dir': d, 'page': 1,
                                                     'page_size': ps}, f'D|products|{q}|{s}|{d}|p1')
                tot = (data or {}).get('total') or 0
                for p in (data or {}).get('data', [])[:3]:
                    product_ids.append(p['id'])
                if tot > ps:
                    fetch(f'{GAME}/products', {'q': q, 'sort': s, 'dir': d,
                                               'page': rng.randint(2, -(-tot // ps)),
                                               'page_size': ps}, f'D|products|{q}|{s}|{d}|rand')
    for t in rng.sample(ptypes, min(6, len(ptypes))):
        fetch(f'{GAME}/products', {'type': t, 'page': 1, 'page_size': psize()}, 'D|products-type')
    for code in rng.sample(codes, 8):
        fetch(f'{GAME}/products', {'set': code, 'page': 1, 'page_size': psize()}, 'D|products-set')
    rng.shuffle(product_ids)
    for pid in product_ids[:20]:
        fetch(f'{GAME}/products/{pid}', {}, 'D|product-detail')
        fetch(f'{GAME}/products/{pid}/contents', {}, 'D|product-contents')
        fetch(f'{GAME}/products/{pid}/containers', {}, 'D|product-containers')
        fetch(f'{GAME}/products/{pid}/cards/sections', {}, 'D|product-card-sections')
        for s in ('name', 'usd', 'number', 'rarity'):
            fetch(f'{GAME}/products/{pid}/cards', {'page': 1, 'page_size': psize(), 'sort': s},
                  f'D|product-cards|{s}')
        fetch(f'{GAME}/products/{pid}/cards', {'q': 't:creature', 'page': 1, 'page_size': psize()},
              'D|product-cards-q')
        fetch(f'{GAME}/products/{pid}/prices', {'range': rng.choice(['30d', '1y', 'all', None])},
              'D|product-prices')
        fetch(f'{GAME}/products/{pid}/ev', {}, 'D|product-ev')
        fetch(f'{GAME}/products/{pid}/open', {'seed': rng.randint(1, 10**9)}, 'D|product-open')
    # Precons
    fetch(f'{GAME}/precons/facets', {}, 'D|precon-facets')
    slugs = []
    for s in (None, 'name', 'released', 'price', 'value', 'usd'):
        for q in (None, 'commander', 'dragon', 'starter'):
            ps = psize()
            data, rec = fetch(f'{GAME}/precons', {'q': q, 'sort': s, 'page': 1, 'page_size': ps},
                              f'D|precons|{q}|{s}|p1')
            tot = (data or {}).get('total') or 0
            for p in (data or {}).get('data', [])[:2]:
                slugs.append(p.get('slug'))
            if tot > ps:
                fetch(f'{GAME}/precons', {'q': q, 'sort': s, 'page': rng.randint(2, -(-tot // ps)),
                                          'page_size': ps}, f'D|precons|{q}|{s}|rand')
    for g in ('set', 'type', 'year', 'format'):
        fetch(f'{GAME}/precons/groups', {'group': g, 'page': rng.randint(1, 3),
                                         'page_size': rng.randint(6, 12)}, f'D|precon-groups|{g}')
    for code in rng.sample(codes, 6):
        fetch(f'{GAME}/precons', {'set': code, 'include_related': 'true', 'page': 1,
                                  'page_size': psize()}, 'D|precons-set')
    rng.shuffle(slugs)
    for slug in [s for s in slugs if s][:12]:
        fetch(f'{GAME}/precons/{slug}', {}, 'D|precon-detail')
        for a in ('stats', 'legality', 'mana', 'roles', 'bracket', 'tokens', 'combos'):
            fetch(f'{GAME}/precons/{slug}/{a}', {}, f'D|precon-{a}')
        fetch(f'{GAME}/precons/{slug}/goldfish', {'seed': rng.randint(1, 10**9)}, 'D|precon-goldfish')
    # Release calendar: random windows
    for _ in range(8):
        y, m = rng.randint(1996, 2026), rng.randint(1, 12)
        span = rng.choice([30, 90, 210, 360])
        import datetime
        a = datetime.date(y, m, 1)
        b = a + datetime.timedelta(days=span)
        fetch(f'{GAME}/releases', {'from': a.isoformat(), 'to': b.isoformat()}, f'D|releases|{span}')


if __name__ == '__main__':
    baseline()
    for ph in PHASES:
        {'A': phase_a, 'B': phase_b, 'C': phase_c, 'D': phase_d}[ph]()
    baseline()
    print('done')
