-- The owner's data. The catalog can be replaced at any time without touching it.
-- game: 'g<catalog number>', or 'f<filename>' for a file the catalog does not know.
CREATE TABLE favorites(game TEXT PRIMARY KEY, position INTEGER NOT NULL) STRICT;
CREATE TABLE game_options(game TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(game, name)) STRICT;
-- id only ever goes up. It is the order of play: the Pi cannot be trusted to know the date.
CREATE TABLE plays(id INTEGER PRIMARY KEY AUTOINCREMENT, game TEXT NOT NULL, cabinet INTEGER REFERENCES cabinets(id) ON DELETE SET NULL,
  result TEXT NOT NULL DEFAULT 'sending' CHECK(result IN('sending','loaded','failed','cancelled')), bytes_per_second INTEGER) STRICT;
CREATE INDEX plays_game ON plays(game, id);
CREATE TABLE cabinets(id INTEGER PRIMARY KEY, name TEXT NOT NULL, system TEXT NOT NULL, address TEXT NOT NULL DEFAULT '', key_chip INTEGER NOT NULL DEFAULT 1,
  skip_memory_check INTEGER NOT NULL DEFAULT 0, region TEXT, monitor TEXT) STRICT;
CREATE TABLE app_settings(name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
-- Games the random pick has already shown this time round.
CREATE TABLE random_seen(game TEXT PRIMARY KEY) STRICT;
-- What was read from each file, so an unchanged file is never read again. Safe to lose.
CREATE TABLE file_cache(path TEXT PRIMARY KEY, size INTEGER NOT NULL, modified INTEGER NOT NULL, facts TEXT NOT NULL, sha1 TEXT) STRICT;
