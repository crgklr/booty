# The catalog that ships

`booty.db` is what Booty knows about 173 arcade games: titles, facts, descriptions, colors, how each picture is cropped, how to
recognize a game file, and where each game's art can be had. The door and the companion app both use it. It holds no
games, art or video, and no logins.

It is an SQLite file, opened read-only. Its full schema is `crates/library/catalog.sql`; this one has only the tables and
columns the programs read.

## Making it

`catalog/make.py` makes it from the working catalog, which is not in this repository because it also holds notes and private
lists. The list of what is kept is at the top of the script. It stops if it finds a private path, a login or a stray link. `--check` says
whether the file is up to date. It is kept as a finished file rather than text so that a build on Mac or Windows needs no extra tool.

`cargo test -p booty-library --test shipped` checks it. With `BOOTY_CATALOG` set to the working catalog, it also checks that both give
the same shelf, pages, credits and art for every clue the catalog has.

## License and sources

The content of `booty.db` is under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/), apart from the code around it, which is
GPL-3.0. In short: name the sources, no commercial use, and share changes under the same license.

- [ScreenScraper](https://www.screenscraper.fr), CC BY-NC-SA 4.0: descriptions, facts, and the names, sizes and checksums of its art and video.
- [IGDB](https://www.igdb.com): descriptions, facts, and the numbers of its pictures.
- Facts about games and game files: DragonMinded, [MAME](https://www.mamedev.org), [Flycast](https://github.com/flyinghead/flycast),
  [WiPi Netbooter](https://github.com/chunksin/WiPiNetbooter), [CANTBoot](https://github.com/tugpoat/CANTBoot),
  [Arcade-Projects](https://www.arcade-projects.com), [Dolphin](https://dolphin-emu.org), [NAOMOX](https://github.com/metisnc/NAOMOX) and
  [Triforce Tools web GUI](https://github.com/sheeprine/triforcetools-webgui).

Chosen, corrected and brought together for Booty: which value to use, short words, colors, crops, and where each clip starts and ends.
