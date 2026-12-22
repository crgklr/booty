#!/usr/bin/env python3
"""Does Booty's `Image` give the bytes the original tools send, for the owner's games with patches, settings and SRAM?

    port_image.py ask FOLDER      write FOLDER/requests.jsonl and FOLDER/expected.jsonl (needs BOOTY_TEST_ROMS)
    adapter-rom/target/release/exam-adapter-rom --image FOLDER/requests.jsonl > FOLDER/images.jsonl
    port_image.py judge FOLDER
    port_image.py fake FOLDER     made-up games to use as BOOTY_TEST_ROMS
    port_image.py hostile FOLDER  a game made to waste time

The expected image is made by the original, in the order of `_handle_patches` in netboot/hostutils.py, and read in two
ways: in the 32 KB blocks the original sends, and as the plain file with the original's own list of changes laid over
it, which no slip in `FileBytes.__getitem__` can touch. Both must agree. Only hashes are written down."""
import hashlib
import json
import os
import random
import sys
import zlib
from pathlib import Path

import original
from gen_rom import make_eeprom
from original import ROMS, SRC, BinaryDiff, FileBytes, gp, ns, rom, rp
from values import b, blob, compact

BLOCK = 0x8000
PATCHES = {p.stem: p.read_text() for p in sorted((SRC / "patches").iterdir()) if p.suffix in (".binpatch", ".patch")}
FIRST = {b"BAC0": "CrazyTaxi_noprotect", b"BAU0": "Jambo_Safari_noprotect"}


def lines(text):
    return [d.strip() for d in text.splitlines() if d.strip()]


def fits(data, text):
    return BinaryDiff.can_patch(data, lines(text))[0]


def border_patch(r, path, size):
    """Changes on both sides of block borders, in the first and last block, and one longer than a block."""
    out, used = [], []
    spots = [0x4F0, BLOCK - 3, 2 * BLOCK - 1, 5 * BLOCK, size // 2 // BLOCK * BLOCK - 2, (size - 1) // BLOCK * BLOCK - 4, size - 9]
    with open(path, "rb") as f:
        for at in spots:
            if any(a - 8 < at < z for a, z in [*used, (7 * BLOCK - 100, 8 * BLOCK + 200)]):
                continue
            used.append((at, at + 8))
            f.seek(at)
            old = f.read(8)
            new = bytes(x ^ r.randrange(1, 256) for x in old)
            out.append(f"{at:X}: {old.hex(' ').upper()} -> {new.hex(' ').upper()}")
        at = 7 * BLOCK - 100
        f.seek(at)
        old = f.read(BLOCK + 300)
        out.append(f"{at:X}: {old.hex(' ').upper()} -> {bytes(x ^ 0x5A for x in old).hex(' ').upper()}")
    return "\n".join(out)


def expected(q):
    f = open(ROMS / q["game"], "rb")
    data = FileBytes(f)
    serial = data[0x134:0x138]
    names = []
    texts = list(q["patches"])
    if (q["eeprom"] or q["sram"]) and serial in FIRST:
        texts.insert(0, [FIRST[serial], PATCHES[FIRST[serial]]])
    for name, text in texts:
        data = BinaryDiff.patch(data, lines(text))
        names.append([name, "Applied"])
    if q["free play"]:
        data = gp.force_freeplay(data)
    if q["silence"]:
        data = gp.force_no_attract_sound(data)
    trojan = rp.get_default_trojan()
    if q["eeprom"]:
        if "b" in q["eeprom"]:
            eeprom = blob(q["eeprom"])
        else:
            manager = ns.NaomiSettingsManager(ns.get_default_settings_directory())
            settings = manager.from_rom(rom.NaomiRom(data), original.REGIONS[q["eeprom"]["region"]])
            for half, name, label in q["eeprom"]["choices"]:
                setting = next(x for x in getattr(settings, half).settings if x.name == name)
                setting.current = next(v for v, text in setting.values.items() if text == label)
            eeprom = manager.to_eeprom(settings)
        patcher = rp.NaomiSettingsPatcher(data, trojan)
        patcher.put_eeprom(eeprom)
        data = patcher.data
    if q["sram"]:
        patcher = rp.NaomiSettingsPatcher(data, trojan)
        patcher.put_sram(blob(q["sram"]))
        data = patcher.data
    changes = sorted(data._FileBytes__patches.items())
    size = len(data)

    # Laid over by hand, kept in memory once.
    whole = bytearray(size)
    f.seek(0)
    kept = data._FileBytes__filelength
    f.readinto(memoryview(whole)[:kept])
    for at, value in changes:
        whole[at] = value
    sent = hashlib.sha256()
    for at in range(0, size, BLOCK):
        sent.update(data[at:at + BLOCK])
    truth = hashlib.sha256(whole).hexdigest()
    assert sent.hexdigest() == truth, (q["id"], "the original's own blocks differ from its changes")
    r = random.Random(q["id"])
    spots = [changes[0][0], changes[-1][0], *(r.choice(changes)[0] for _ in range(12))]
    windows = [[0, 0x500, 7]]
    for at in spots:
        start = max(0, at // BLOCK * BLOCK - r.randrange(1, 3 * BLOCK))
        windows.append([start, r.randrange(1, 5 * BLOCK), r.choice([1000, 4096, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK + 5])])
    windows += [[size - 5, 100, 3], [size, 10, 10], [size + BLOCK, 10, 10]]
    slips = sum(bytes(data[a:a + n]) != bytes(whole[a:a + n]) for a, n, _ in windows if a < size)
    f.close()
    q["windows"] = windows
    return {"length": [size, size], "crc": ~zlib.crc32(whole) & 0xFFFFFFFF, "sha256": truth, "patches": names,
            "windows": [hashlib.sha256(whole[a:a + n]).hexdigest() for a, n, _ in windows]}, slips, len(changes)


def ask(folder):
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    r = random.Random(7)
    slipped = 0
    with open(folder / "requests.jsonl", "w") as qf, open(folder / "expected.jsonl", "w") as af:
        for path in sorted(p for p in ROMS.iterdir() if p.suffix.lower() == ".bin"):
            size = path.stat().st_size
            with open(path, "rb") as f:
                data = FileBytes(f)
                serial = data[0x134:0x138]
                chosen, now = [], data
                for name, text in PATCHES.items():
                    if name in FIRST.values() or not fits(now, text) or BinaryDiff.needed_amount(lines(text)) == 0:
                        continue
                    chosen.append([name, text])
                    now = BinaryDiff.patch(now, lines(text))

                def works(change):
                    try:
                        change(now)
                        return True
                    except Exception:
                        return False
                final = now[0x134:0x138]   # a patch can change the serial
                free, silent = works(gp.force_freeplay), works(gp.force_no_attract_sound)
            game = r.randbytes(30)
            saved, plain = (b(make_eeprom(r, s, game=game)) for s in (final, serial))
            sram = {"b": [{"rand": r.randrange(1, 2**31), "n": BLOCK}]}
            choices = {"region": "REGION_USA", "choices": [["system", "Coin Assignments", "#27 (Free Play)"]]}
            base = {"game": path.name, "patches": chosen, "free play": free, "silence": silent, "eeprom": saved, "sram": sram}
            borders = [["borders", border_patch(r, path, size)]]
            for kind, q in (("everything", base), ("borders", {**base, "patches": borders, "eeprom": plain, "free play": False, "silence": False}), ("choices", {**base, "patches": [], "eeprom": choices, "sram": None}), ("SRAM only", {**base, "eeprom": None})):
                q = {"id": f"{path.name} {kind}", **q}
                try:
                    want, slips, n = expected(q)
                    want = {"ok": want}
                except Exception as e:  # noqa: BLE001  the original refuses; so must the port
                    want, slips, n = {"err": f"{type(e).__name__}: {e}"}, 0, 0
                    q["windows"] = []
                slipped += slips
                print(f"{q['id']}: {len(q['patches'])} patches, free play {q['free play']}, silence {q['silence']}, {n} changed bytes, {slips} windows the original's slice gets wrong" + (f", {want['err']}" if "err" in want else ""))
                qf.write(compact(q) + "\n")
                af.write(compact({"id": q["id"], **want}) + "\n")
    print(slipped, "windows in all where a long slice of the original loses changes")


def fake(folder):
    """Made-up games for what the owner's do not show: the two games with a protection patch, settings already
    attached at the end and in the middle, and lengths at and around a block border. All bytes are invented."""
    from gen_rom import make_header
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    r = random.Random(11)
    for serial, name in FIRST.items():
        text = PATCHES[name]
        with open(folder / f"{serial.decode()}.bin", "wb") as f:
            f.write(make_header(serial=serial))
            f.truncate(BinaryDiff.size(lines(text)))
            for line in lines(text):
                if not line.startswith("#"):
                    at, change = line.split(":")
                    f.seek(int(at, 16))
                    f.write(bytes.fromhex(change.split("->")[0]))
    for extra in (0, 1, -1, 27):
        data = bytes(make_header()) + r.randbytes(12 * BLOCK + extra - 0x500)
        (folder / f"plain{extra:+}.bin").write_bytes(data)
        for tail in (0, 5000):
            p = rp.NaomiSettingsPatcher(data, rp.get_default_trojan())
            p.put_sram(r.randbytes(BLOCK))
            p.put_eeprom(make_eeprom(r, b"BBG0", game=r.randbytes(20)))
            (folder / f"attached{extra:+}{'-middle' if tail else ''}.bin").write_bytes(p.data + r.randbytes(tail))


def hostile(folder):
    """A game that claims to hold settings already, in a section full of the byte that marks them: how long does
    the port look? One request for each size."""
    from gen_rom import make_header
    folder = Path(folder)
    (folder / "roms").mkdir(parents=True, exist_ok=True)
    load = rp.get_config(rp.get_default_trojan())[1]
    with open(folder / "requests.jsonl", "w") as f:
        for size in (1 << 16, 1 << 18, 1 << 20, 1 << 22):
            name = f"marks{size}.bin"
            (folder / "roms" / name).write_bytes(bytes(make_header(sections=((0x1000, size, load),), entry=load)) + bytes(0xB00) + b"\xEE" * size + bytes(64))
            q = {"id": name, "game": name, "patches": [], "free play": False, "silence": False, "sram": None, "windows": [],
                 "eeprom": b(make_eeprom(random.Random(1), b"BBG0"))}
            f.write(compact(q) + "\n")


def judge(folder):
    want, got = ({r["id"]: r for r in map(json.loads, open(Path(folder) / n))} for n in ("expected.jsonl", "images.jsonl"))
    bad = both = 0
    for key, w in want.items():
        g = got.get(key, {})
        same = w == g if "ok" in w else "err" in g
        both += "err" in w and "err" in g
        if "err" in w:
            print(f"refused by both: {key}\n   original {w['err']}\n   port     {g.get('err')}")
        if not same:
            bad += 1
            print("MISS", key, [k for k in w.get("ok", {}) if w["ok"][k] != g.get("ok", {}).get(k)], g.get("err"))
    windows = sum(len(w["ok"]["windows"]) for w in want.values() if "ok" in w)
    print(f"{len(want)} images, {len(want) - bad} the same ({both} refused by both), {bad} not; {windows} windows")
    return 1 if bad or len(got) != len(want) else 0


if __name__ == "__main__":
    sys.exit(hostile(sys.argv[2]) if sys.argv[1] == "hostile" else fake(sys.argv[2]) if sys.argv[1] == "fake" else ask(sys.argv[2]) if sys.argv[1] == "ask" else judge(sys.argv[2]))
