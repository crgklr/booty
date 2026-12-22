"""Real games. The usual run looks at what each call can change; the milestone run reads every game whole."""
import glob, os

from cases import PATTERNS, ROMS, patch_files
from naomi import NaomiEEPRom, NaomiRom, NaomiRomRegionEnum
from naomi.settings import NaomiSettingsManager
import source


def cases(make, whole):
    manager, patches = NaomiSettingsManager(source.BUILT_IN), patch_files()
    paths = sorted(glob.glob(ROMS + "/*"))
    if not paths: raise SystemExit(f"no games in {ROMS}")
    for path in paths:
        size = os.path.getsize(path)
        look = [[0, 0x1000], [size - 0x10000, size + 0x20000]]
        image = {"rom": path, "look": look}

        def fit(lines):
            """The parts of the file a patch touches."""
            spots = [int(l.split(":")[0], 16) for l in lines if not l.startswith("#")]
            return {"rom": path, "whole": whole, "look": look + [[s - s % 16, s + 512] for s in spots[:8]]}
        with open(path, "rb") as f: rom = NaomiRom(f.read(0x500))
        # Every patch that is meant for a file of this size, forward and back.
        for name, lines in patches.items():
            says = source.BinaryDiff.size(lines)
            if says not in (None, size): continue
            ok = {}
            for reverse in (False, True):
                yield {"op": "diff", "fn": "can_patch", "file": True, "lines": lines, "reverse": reverse, "image": image}
                yield {"op": "diff", "fn": "patch", "file": True, "lines": lines, "reverse": reverse, "image": {**fit(lines), "whole": False}}
        for fn in PATTERNS: yield {"op": "generic", "fn": fn, "file": True, "image": {**image, "look": look + [[s.offset, s.offset + s.length] for s in rom.main_executable.sections[:1]]}}
        trojan = "default"
        for region in (NaomiRomRegionEnum.REGION_JAPAN, NaomiRomRegionEnum.REGION_USA):
            settings = manager.from_rom(rom, region)
            next(s for s in settings.system.settings if s.name == "Coin Assignments").current = 0x1A
            for s in settings.game.settings:
                if s.name == "Character Unlock Level": s.current = 4
            e = manager.to_eeprom(settings).hex()
            again = NaomiEEPRom.default(rom.serial).data.hex()
            yield {"op": "patcher", "fn": "steps", "file": True, "trojan": trojan, "image": {**image, "whole": whole},
                   "steps": [["has_eeprom"], ["has_sram"], ["put_eeprom", e, False], ["get_eeprom"], ["eeprom_info"], ["data"], ["put_sram", [32768, "5a00"]], ["get_sram"], ["put_eeprom", again, True], ["get_eeprom"], ["rom"], ["data"]]}
            choices = [["system", "Coin Assignments", "#27 (Free Play)"]] + [["game", s.name, "Full Unlock"] for s in settings.game.settings if s.name == "Character Unlock Level"]
            fitting = [lines for lines in patches.values() if source.BinaryDiff.size(lines) == size and [d for d in lines if not d.startswith("#")]]
            # Marvel vs. Capcom 2 is always read whole: it is the one that has to be right.
            all_of_it = whole or (rom.serial == b"BBG0" and region == NaomiRomRegionEnum.REGION_USA)
            for patch in [[], *([p] for p in fitting)]:
                yield {"op": "send", "image": {"rom": path, "whole": all_of_it and not patch, "look": look}, "patches": patch, "choices": choices, "region": region.value, "sram": None}
        if whole and size < 1.3e8:
            # The same as plain bytes in memory, for the games small enough for that.
            for fn in PATTERNS: yield {"op": "generic", "fn": fn, "image": {"rom": path}}
            yield {"op": "patcher", "fn": "steps", "trojan": trojan, "image": {"rom": path}, "steps": [["put_eeprom", e, False], ["get_eeprom"], ["data"]]}
