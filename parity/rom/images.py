"""What the source builds for each of Craig's games and the choices Booty can make. Run by parity/rom/images.

Which patches a game has comes from the catalog, not from Booty's own list, so this checks that list too."""
import glob, hashlib, json, os, sqlite3, zlib

from arcadeutils import FileBytes
from arcadeutils.binary import BinaryDiff
from cases import ROMS
from naomi import NaomiRomRegionEnum
import source

FREE_PLAY = ["system", "Coin Assignments", "#27 (Free Play)"]
UNLOCK = ["game", "Character Unlock Level", "Full Unlock"]
MVC2 = 146


def build(path, patches, choices):
    lists = []
    for name in patches:
        with open(f"{os.environ['PARITY_SOURCE']}/patches/{name}") as f: lists.append(f.read().splitlines())
    with open(path, "rb") as f: here = [n for n, l in zip(patches, lists) if not BinaryDiff.can_patch(FileBytes(f), l)[0]]
    request = {"image": {"rom": path}, "patches": lists, "choices": choices or None, "region": NaomiRomRegionEnum.REGION_JAPAN.value, "sram": None}
    image = source.prepared(request)
    crc, sha1 = 0, hashlib.sha1()
    # In the pieces the source sends.
    for at in range(0, len(image), 0x8000):
        piece = image[at:at + 0x8000]
        crc = zlib.crc32(piece, crc)
        sha1.update(piece)
    return {"size": len(image), "crc": ~crc & 0xFFFFFFFF, "sha1": sha1.hexdigest(), "applied": [p for p in patches if p not in here], "already_in_file": here, "settings_written": choices}


db = sqlite3.connect("file:/data/booty.db?mode=ro&immutable=1", uri=True)
out = []
for path in sorted(glob.glob(ROMS + "/*")):
    row = db.execute("SELECT f.game_id, f.sha1, g.title FROM fingerprints f JOIN games g ON g.id=f.game_id WHERE f.filename=? AND f.source='own file'", [os.path.basename(path)]).fetchone()
    game, sha1, title = row
    has = lambda kind: [p for p, in db.execute("SELECT patch FROM file_patches WHERE sha1=? AND kind=? ORDER BY patch", [sha1, kind])]
    unlock, free, mute = has("unlock"), has("free play"), has("mute attract")
    mvc2 = game == MVC2
    # The setting is the better free play and the surer unlock, where there is one (spec 4.11).
    def add(options, patches, choices):
        wanted = {"unlock": False, "free_play": False, "mute_attract": False, "settings": {}, **options}
        out.append({"game": game, "title": title, "options": wanted, **build(path, patches, choices)})
        print(title, options, out[-1]["applied"], out[-1]["already_in_file"], choices, flush=True)
    add({}, [], [])
    if unlock: add({"unlock": True}, unlock, [UNLOCK] if mvc2 else [])
    if free: add({"free_play": True}, [] if mvc2 else free, [FREE_PLAY] if mvc2 else [])
    if mute: add({"mute_attract": True}, mute, [])
    if free and mute: add({"unlock": bool(unlock), "free_play": True, "mute_attract": True}, unlock + ([] if mvc2 else free) + mute, [UNLOCK, FREE_PLAY] if mvc2 else [])
    if mvc2: add({"unlock": True, "settings": {"Region": "USA", "Difficulty": "8 (Hard)"}}, unlock, [["game", "Difficulty", "8 (Hard)"], ["game", "Region", "USA"], UNLOCK])
with open("/app/crates/cabinetd/tests/service/images_by_source.json", "w") as f: json.dump(out, f, indent=1); f.write("\n")
