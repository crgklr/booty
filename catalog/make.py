#!/usr/bin/env python3
"""Makes catalog/booty.db, the catalog that ships, from the working catalog.

    catalog/make.py [working.db]            make it
    catalog/make.py --check [working.db]    only say whether it is up to date

Everything the programs read is listed in KEEP. Whatever is not listed does not ship: notes on where a value came from,
values that were not chosen, doubts to look into, trailers.
"""
import datetime, json, os, pathlib, re, sqlite3, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(os.environ.get('BOOTY_ROOT', pathlib.Path.home() / 'Code/booty-next'))
VERSION = 3
BOX = 'x0 y0 x1 y1'
KEEP = {
    'systems': 'id slug name position description field text accent accent_text',
    'system_crops': 'system_id used_for ' + BOX,
    'games': 'id title sort_title system_id variant_of year release_date genre developer publisher players_max modes description screen '
             'main_title rest_of_title version controls special needs_note memory_mb refused_by field text accent accent_text',
    'game_needs': 'game_id need',
    'game_runs_on': 'game_id system_id',
    'game_sources': 'game_id source platform',
    'media': 'id game_id kind path source source_id width height seconds bytes sha1 position is_primary',
    'crops': 'game_id used_for media_id ' + BOX,
    'clips': 'media_id start_ms end_ms poster_path poster_width poster_height',
    'splash': 'rank game_id media_id ' + BOX,
    'page_words': 'game_id play_style line',
    'roster_words': 'game_id row position word',
    'credits': 'position name url',
    'credit_gives': 'credit gave',
    'inside_titles': 'inside game_id rank certainty',
    'inside_corrections': 'inside game_id',
    'serials': 'serial game_id certainty',
    'fingerprints': 'sha1 size game_id',
    'known_files': 'filename game_id',
}
PRIVATE = re.compile(r'/home/|/Users/|~/|file://|craig|password|passwd|\bssid\b|\bdevid\b|[\w.]+@[\w-]+\.\w', re.I)
LINK = re.compile(r'https?://|www\.', re.I)


def make(working, out):
    source = sqlite3.connect(f'file:{working}?mode=ro', uri=True)
    if source.execute('PRAGMA user_version').fetchone()[0] != VERSION:
        sys.exit(f'{working} is not a version {VERSION} catalog')
    db = sqlite3.connect(out, isolation_level=None)
    source.backup(db)
    source.close()
    db.execute('PRAGMA foreign_keys=OFF')
    for (table,) in db.execute("SELECT name FROM sqlite_master WHERE type='table'").fetchall():
        if table not in KEEP:
            db.execute(f'DROP TABLE {table}')
            continue
        columns = [row[1] for row in db.execute(f'PRAGMA table_info({table})')]
        keep = KEEP[table].split()
        if missing := set(keep) - set(columns):
            sys.exit(f'{table} has no {missing}')
        if table == 'game_sources':
            db.execute("DELETE FROM game_sources WHERE source<>'screenscraper'")
        if table == 'media':
            db.execute('DELETE FROM media WHERE path IS NULL')
            db.execute("UPDATE media SET source='igdb' WHERE source LIKE 'igdb,%'")
        if table == 'known_files':
            # Several names in one, as a list had them. No file is called that, and each name is also there by itself.
            db.execute("DELETE FROM known_files WHERE filename LIKE '% / %'")
        for column in columns:
            if column not in keep:
                db.execute(f'ALTER TABLE {table} DROP COLUMN {column}')
    db.execute('PRAGMA journal_mode=DELETE')
    db.execute('VACUUM')
    problems = [row for row in db.execute('PRAGMA integrity_check') if row != ('ok',)] + db.execute('PRAGMA foreign_key_check').fetchall()
    problems += private(db, pathlib.Path(out).read_bytes())
    db.close()
    if problems:
        sys.exit('not fit to ship: ' + '; '.join(map(str, problems)))


def private(db, raw):
    """Anything that must never ship. A login is never repeated here, only that one was found."""
    found = []
    for table in KEEP:
        for row in db.execute(f'SELECT * FROM {table}'):
            for value in filter(lambda v: isinstance(v, str), row):
                if PRIVATE.search(value) or table != 'credits' and LINK.search(value):
                    found.append(f'{table}: {value[:80]}')
    secrets = set()
    for file in (ROOT / 'private').glob('*.json'):
        secrets |= {str(v) for v in json.loads(file.read_text()).values()}
    for file in (ROOT / 'private').glob('*.env'):
        secrets |= {line.split('=', 1)[1].strip(' "\'') for line in file.read_text().splitlines() if '=' in line}
    # Short ones, such as the program's own name, would be found by chance.
    if any(len(secret) > 5 and secret.encode() in raw for secret in secrets):
        found.append('a login from the private folder')
    return found


def number(path):
    """Tells a newer list from an older one: the day, and which one of that day. The app compares it with the list on the site."""
    db = sqlite3.connect(f'file:{path}?mode=ro', uri=True)
    return db.execute('PRAGMA application_id').fetchone()[0]


def content(path):
    db = sqlite3.connect(f'file:{path}?mode=ro', uri=True)
    return list(db.iterdump())


def main():
    words = sys.argv[1:]
    check = '--check' in words
    working = next((w for w in words if not w.startswith('--')), ROOT / 'data/booty.db')
    out = HERE / 'booty.db'
    with tempfile.TemporaryDirectory(dir=HERE) as folder:
        new = pathlib.Path(folder) / 'booty.db'
        make(working, new)
        same = out.exists() and content(new) == content(out) and number(out) > 0
        if check:
            sys.exit(0 if same else 'catalog/booty.db is out of date: run catalog/make.py')
        if not same:
            today = int(datetime.date.today().strftime('%Y%m%d')) * 100 + 1
            db = sqlite3.connect(new)
            db.execute(f'PRAGMA application_id={max(today, number(out) + 1 if out.exists() else 0)}')
            db.close()
            new.chmod(0o644)
            new.replace(out)
    print(f'{out}: {out.stat().st_size} bytes, {"as it was" if same else "new"}')


main()
