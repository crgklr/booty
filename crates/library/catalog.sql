-- The catalog, made by booty-next/tools/build_db.py: every game, whether or not anyone owns it. Read-only in the app and safe to ship. Nothing here belongs to an owner:
-- favorites, settings, history and cabinets live in owner.db (crates/library/migrations).
-- Paths are relative to this project; the first part, media/, is the app's BOOTY_MEDIA folder. Colors are #RRGGBB. Boxes are fractions of the picture.
PRAGMA foreign_keys=ON;
-- Craig's painting of each system ships with the app under the system's slug; system_crops are parts of it.
CREATE TABLE systems(id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, position INTEGER NOT NULL, description TEXT,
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
  -- version: what tells this one from the others of the same game (variant_of). controls: in words, NULL when not known.
  -- special: a normal cabinet cannot be fitted for it; needs_note says why. refused_by: a cabinet set to this region will not start it.
  version TEXT, controls TEXT, special INTEGER NOT NULL DEFAULT 0 CHECK(special IN(0,1)), needs_note TEXT, memory_mb INTEGER CHECK(memory_mb IN(256,512,1024)), refused_by TEXT CHECK(refused_by IN('japan','usa')),
  field TEXT, text TEXT, accent TEXT, accent_text TEXT, colors_by TEXT CHECK(colors_by IN('hand','rule','system')));
-- What has to be fitted beyond a joystick and buttons. The words are Need in crates/library/src/model.rs.
CREATE TABLE game_needs(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, need TEXT NOT NULL, PRIMARY KEY(game_id, need));
-- Systems whose hardware can start it by netboot.
CREATE TABLE game_runs_on(game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, system_id INTEGER NOT NULL REFERENCES systems(id), PRIMARY KEY(game_id, system_id));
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
-- The part of a gameplay clip to play, and its still: the frame on screen at start_ms, so nothing changes when the video begins. That frame is a keyframe:
-- jumping to it is cheap. end_ms is the last full picture before the closing fade, or before
-- the first black frame.
CREATE TABLE clips(media_id INTEGER PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE, start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL, chosen_by TEXT NOT NULL CHECK(chosen_by IN('hand','rule')),
  poster_path TEXT NOT NULL, poster_width INTEGER NOT NULL, poster_height INTEGER NOT NULL, CHECK(0<=start_ms AND start_ms<end_ms));
-- Pictures that flip inside the logo at the start, in order of rank. Every game has at least one, and any selection of them keeps the brightness from jumping.
CREATE TABLE splash(rank INTEGER PRIMARY KEY, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, media_id INTEGER NOT NULL REFERENCES media(id),
  x0 REAL NOT NULL, y0 REAL NOT NULL, x1 REAL NOT NULL, y1 REAL NOT NULL, chosen_by TEXT NOT NULL CHECK(chosen_by IN('hand','rule')), CHECK(0<=x0 AND x0<x1 AND x1<=1 AND 0<=y0 AND y0<y1 AND y1<=1));
-- Short hand-written words on a game's page; most games have none. play_style is shown instead of the number of players. line is one sentence;
-- a game with roster_words (who is in it, in capitals, by row) has no line.
CREATE TABLE page_words(game_id INTEGER PRIMARY KEY REFERENCES games(id) ON DELETE CASCADE, play_style TEXT, line TEXT);
CREATE TABLE roster_words(game_id INTEGER NOT NULL REFERENCES page_words(game_id) ON DELETE CASCADE, row INTEGER NOT NULL, position INTEGER NOT NULL, word TEXT NOT NULL, PRIMARY KEY(game_id, row, position));
-- Who to thank on the About page, in order, and for what.
CREATE TABLE credits(position INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, url TEXT);
CREATE TABLE credit_gives(credit INTEGER NOT NULL REFERENCES credits(position) ON DELETE CASCADE, gave TEXT NOT NULL CHECK(gave IN('words','facts','pictures','video','tools')), PRIMARY KEY(credit, gave));
-- How a file is recognized (spec section 7). inside: the title in the file, as letters and digits only (see scan_roms.plain).
-- 'file' was read from a real file, 'list' is from published lists, 'name' is only one of the game's names. rank orders games sharing a title.
-- certainty: a title that only one source gives, that is inferred, or that is just a name never beats a known filename.
CREATE TABLE inside_titles(inside TEXT NOT NULL, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, evidence TEXT NOT NULL CHECK(evidence IN('file','list','name')), rank INTEGER NOT NULL,
  certainty TEXT NOT NULL CHECK(certainty IN('confirmed','two sources','one source','inferred','name')), source TEXT, PRIMARY KEY(inside, game_id));
-- Inside titles that mislead. game_id NULL: says nothing, look further.
CREATE TABLE inside_corrections(inside TEXT PRIMARY KEY, game_id INTEGER REFERENCES games(id) ON DELETE CASCADE, reason TEXT NOT NULL);
-- The four-character code in a file. Placeholders that many games share (ABC0) are left out.
CREATE TABLE serials(serial TEXT NOT NULL, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, certainty TEXT NOT NULL CHECK(certainty IN('confirmed','two sources','one source','inferred')), source TEXT, PRIMARY KEY(serial, game_id));
-- size is NULL where only the SHA-1 was published. source is 'own file' for files we have.
CREATE TABLE fingerprints(sha1 TEXT PRIMARY KEY, size INTEGER, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, filename TEXT NOT NULL,
  header_title TEXT, original_title TEXT, header_serial TEXT, header_date TEXT, checked_at TEXT NOT NULL, source TEXT NOT NULL);
CREATE INDEX fingerprint_sizes ON fingerprints(size);
CREATE TABLE file_patches(sha1 TEXT NOT NULL REFERENCES fingerprints(sha1) ON DELETE CASCADE, patch TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN('unlock','free play','mute attract','other')), state TEXT NOT NULL CHECK(state IN('fits','already in file')), PRIMARY KEY(sha1, patch));
CREATE TABLE known_files(filename TEXT PRIMARY KEY COLLATE NOCASE, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, label TEXT);
PRAGMA user_version=3;
