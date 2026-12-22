#!/usr/bin/env python3
"""Lay out the art and clips for the BOOTY GAMES drive: art.py <media folder> <new Art folder>

Copies the files that the catalog (BOOTY_CATALOG) names, and only those, to where Booty looks for them. A file that is
already there and right is left alone, so an interrupted run can be started again. The media folder is only read.
"""

import hashlib
import os
import re
import shutil
import sqlite3
import sys
from pathlib import Path


def wanted(catalog):
    """Path under the media folder, and the SHA-1 the catalog has for it, if any."""
    db = sqlite3.connect(f"{Path(catalog).resolve().as_uri()}?mode=ro", uri=True)
    files = {path: None for (path,) in db.execute("SELECT poster_path FROM clips")}
    files.update(db.execute("SELECT path, sha1 FROM media WHERE path IS NOT NULL"))
    # The same rule as the library's: every path starts with media/, which becomes Art/ on the card.
    for path in files:
        if not re.fullmatch(r"media(/[A-Za-z0-9_-][A-Za-z0-9._-]*)+", path):
            sys.exit(f"the catalog names a file that cannot go on the card: {path}")
    if len({path.lower() for path in files}) != len(files):
        sys.exit("two files differ only in capitals, which the card cannot hold")
    return {path.removeprefix("media/"): sha1 for path, sha1 in files.items()}


def sha1(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha1").hexdigest()


def main():
    media, art = map(Path, sys.argv[1:])
    files = wanted(os.environ["BOOTY_CATALOG"])
    wrong, size = [], 0
    for path, known in sorted(files.items()):
        source, target = media / path, art / path
        if not source.is_file():
            wrong.append(f"missing: {path}")
            continue
        right = known or sha1(source)
        if not target.is_file() or sha1(target) != right:
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, target)
            if sha1(target) != right:
                target.unlink()
                wrong.append(f"not the file the catalog knows: {path}")
                continue
        size += target.stat().st_size
    print("\n".join(wrong), end="\n" if wrong else "")
    print(f"{len(files) - len(wrong)} of {len(files)} files, {size / 1e9:.2f} GB, in {art}")
    print("Copy the folders inside it into Art on the BOOTY GAMES drive.")
    sys.exit(bool(wrong))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main()
