-- The catalog, made by booty-next/tools/build_db.py: every game, whether or not anyone owns it. Read-only in the app and safe to ship. Nothing here belongs to an owner:
-- favorites, settings, history and cabinets live in owner.db (crates/library/migrations).
-- Paths are relative to this project; the first part, media/, is the app's BOOTY_MEDIA folder. Colors are #RRGGBB. Boxes are fractions of the picture.
PRAGMA foreign_keys=ON;
CREATE TABLE systems(id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, position INTEGER NOT NULL, description TEXT, art_path TEXT, art_width INTEGER NOT NULL, art_height INTEGER NOT NULL,
  field TEXT NOT NULL, text TEXT NOT NULL, accent TEXT NOT NULL, accent_text TEXT NOT NULL);
CREATE TABLE system_crops(system_id INTEGER NOT NULL REFERENCES systems(id), used_for TEXT NOT NULL CHECK(used_for IN('foot','square')),
  x0 REAL NOT NULL, y0 REAL NOT NULL, x1 REAL NOT NULL, y1 REAL NOT NULL, PRIMARY KEY(system_id, used_for), CHECK(0<=x0 AND x0<x1 AND x1<=1 AND 0<=y0 AND y0<y1 AND y1<=1));
CREATE TABLE games(
  id INTEGER PRIMARY KEY, title TEXT NOT NULL, sort_title TEXT NOT NULL, system_id INTEGER NOT NULL REFERENCES systems(id),
  variant_of INTEGER REFERENCES games(id), year INTEGER CHECK(year BETWEEN 1995 AND 2015), release_date TEXT,
  genre TEXT CHECK(genre IN('Fighting','Action','Sports','Horizontal shooter','Vertical shooter','Puzzle','Racing','Shooting','Other')),
  developer TEXT, publisher TEXT, players_max INTEGER CHECK(players_max BETWEEN 1 AND 8), modes TEXT,
  description TEXT, storyline TEXT, rating REAL, igdb_id INTEGER,
  screen TEXT CHECK(screen IN('horizontal','vertical')),
  main_title TEXT NOT NULL DEFAULT '', rest_of_title TEXT NOT NULL DEFAULT '',
  field TEXT, text TEXT, accent TEXT, accent_text TEXT, colors_by TEXT CHECK(colors_by IN('hand','rule','system')));
CREATE INDEX games_system ON games(system_id, sort_title);
-- Each source's own platform and game number, because sources split NAOMI and NAOMI GD-ROM and Booty does not.
CREATE TABLE game_sources(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, source TEXT NOT NULL, platform TEXT NOT NULL DEFAULT '', source_id TEXT NOT NULL, source_title TEXT, PRIMARY KEY(game_id, source));
CREATE TABLE game_aliases(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, alias TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY(game_id, alias));
CREATE TABLE game_tags(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, kind TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(game_id, kind, value));
CREATE TABLE game_companies(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, company TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN('developer','publisher','porting')), PRIMARY KEY(game_id, company, role));
-- Every value ever seen and where it came from. source='craig' always wins and survives rebuilds.
CREATE TABLE game_values(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, field TEXT NOT NULL, source TEXT NOT NULL, value TEXT NOT NULL, chosen INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(game_id, field, source));
CREATE TABLE review(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, field TEXT NOT NULL, reason TEXT NOT NULL, PRIMARY KEY(game_id, field, reason));
-- source_id with source is enough to download the file again; sha1 and bytes say whether a copy is already right.
CREATE TABLE media(id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN('cover','screenshot','artwork','title','logo','marquee','flyer','gameplay','trailer')), path TEXT, source TEXT NOT NULL, source_id TEXT NOT NULL,
  title TEXT, width INTEGER, height INTEGER, seconds REAL, bytes INTEGER, sha1 TEXT, position INTEGER NOT NULL DEFAULT 0, is_primary INTEGER NOT NULL DEFAULT 0,
  UNIQUE(game_id, kind, source, source_id), CHECK((kind='trailer')=(path IS NULL)));
CREATE UNIQUE INDEX one_primary ON media(game_id, kind) WHERE is_primary=1;
-- foot: the picture at the foot of a spine, 96 wide by 200 high; narrower spines take its middle. No rows: show the system's crops.
CREATE TABLE crops(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, used_for TEXT NOT NULL CHECK(used_for IN('foot','square','cover')), media_id INTEGER NOT NULL REFERENCES media(id),
  x0 REAL NOT NULL, y0 REAL NOT NULL, x1 REAL NOT NULL, y1 REAL NOT NULL, chosen_by TEXT NOT NULL CHECK(chosen_by IN('hand','rule')), PRIMARY KEY(game_id, used_for),
  CHECK(0<=x0 AND x0<x1 AND x1<=1 AND 0<=y0 AND y0<y1 AND y1<=1));
-- How a file is recognized (spec section 7). inside: the title in the file, as letters and digits only (see scan_roms.plain).
-- 'file' was read from a real file; 'name' is only the game's known names and never beats a known filename. rank orders games sharing a title.
CREATE TABLE inside_titles(inside TEXT NOT NULL, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, evidence TEXT NOT NULL CHECK(evidence IN('file','name')), rank INTEGER NOT NULL, PRIMARY KEY(inside, game_id));
-- Inside titles that mislead. game_id NULL: says nothing, look further.
CREATE TABLE inside_corrections(inside TEXT PRIMARY KEY, game_id INTEGER REFERENCES games(id) ON DELETE CASCADE, reason TEXT NOT NULL);
CREATE TABLE fingerprints(sha1 TEXT PRIMARY KEY, size INTEGER NOT NULL, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, filename TEXT NOT NULL,
  header_title TEXT, original_title TEXT, header_serial TEXT, header_date TEXT, checked_at TEXT NOT NULL);
CREATE INDEX fingerprint_sizes ON fingerprints(size);
CREATE TABLE file_patches(sha1 TEXT NOT NULL REFERENCES fingerprints(sha1) ON DELETE CASCADE, patch TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN('unlock','free play','mute attract','other')), state TEXT NOT NULL CHECK(state IN('fits','already in file')), PRIMARY KEY(sha1, patch));
CREATE TABLE known_files(filename TEXT PRIMARY KEY COLLATE NOCASE, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, label TEXT);
PRAGMA user_version=2;
