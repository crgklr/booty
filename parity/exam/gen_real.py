"""Cases on the owner's game files: headers of all, everything for a few. Only results and hashes are kept."""
from gen_rom import make_eeprom, read_all
from original import ROMS, SRC, BinaryDiff
from values import b

FULL = ["marvel_vs._capcom_2.bin", "guilty_gear_x_ver._1.5.bin", "Capcom_vs_SNK_Millenium_Fight_2000_Pro.bin"]


def real_cases(r, n):
    if not ROMS.is_dir():
        raise SystemExit(f"no game files at {ROMS}; set BOOTY_TEST_ROMS")
    trojan = {"b": [{"asset": "trojan"}]}
    probe = [{"op": "sp." + x, "h": "p"} for x in ("serial", "has_eeprom", "eeprom_info", "get_eeprom", "has_sram", "header")]
    patches = [(p.name, p.read_text().splitlines()) for p in sorted((SRC / "patches").iterdir()) if p.suffix in (".binpatch", ".patch")]
    for game in sorted(p.name for p in ROMS.iterdir() if p.suffix.lower() == ".bin"):
        start = [{"op": "fb.open", "as": "f", "game": game}, {"op": "len", "h": "f"}, {"op": "rom.new", "as": "r", "data": {"h": "f"}}]
        yield game + " header", [*start, *read_all(), {"op": "sp.new", "as": "p", "rom": {"h": "f"}, "trojan": trojan}, *probe, {"op": "mg.new", "as": "m", "files": "builtin"}, {"op": "mg.from_rom", "as": "w", "h": "m", "rom": "r", "region": "REGION_USA"}, {"op": "dump", "h": "w"}, {"op": "mg.to_eeprom", "h": "m", "settings": "w"}]
        with open(ROMS / game, "rb") as f:
            size, f_serial = f.seek(0, 2), (f.seek(0x134), f.read(4))[1]
            f.seek(0)
            from arcadeutils import FileBytes
            whole = FileBytes(f)
            fits = [(name, lines) for name, lines in patches if BinaryDiff.size(lines) in (None, size) and BinaryDiff.can_patch(whole, lines)[0]]
        for name, lines in fits:
            yield f"{game} patch {name}", [start[0], {"op": "diff.patch.keep", "as": "g", "data": {"h": "f"}, "lines": lines}, *([{"op": "sha256", "h": "g"}] if game in FULL else [{"op": "slice", "h": "g", "start": 0, "stop": 0x500}, *[{"op": "slice", "h": "g", "start": at & ~0xFFF, "stop": (at & ~0xFFF) + 0x1000} for at in sorted({int(x.split(":")[0], 16) for x in lines if not x.startswith("#")})[:20]]])]
        if game not in FULL:
            continue
        yield game + " crc", [start[0], {"op": "nd.crc", "data": {"h": "f"}}]
        for op in ("gp.force_freeplay", "gp.force_no_attract_sound"):
            yield f"{game} {op}", [start[0], {"op": op + ".keep", "as": "g", "data": {"h": "f"}}, {"op": "sha256", "h": "g"}]
        yield game + " settings", [start[0], {"op": "sp.new", "as": "p", "rom": {"h": "f"}, "trojan": trojan}, {"op": "sp.put_eeprom", "h": "p", "eeprom": b(make_eeprom(r, f_serial, game=r.randbytes(30)))}, *probe, {"op": "sp.put_sram", "h": "p", "sram": {"b": [{"rand": 5, "n": 0x8000}]}}, *probe,
                                   {"op": "sp.data.keep", "as": "g", "h": "p"}, {"op": "len", "h": "g"}, {"op": "sha256", "h": "g"}, {"op": "nd.crc", "data": {"h": "g"}}]


SUITES = {"real games": (real_cases, 0)}
