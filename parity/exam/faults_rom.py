#!/usr/bin/env python3
"""Does the exam still bite? Puts one small fault at a time into a copy of the rom port and expects misses.

    faults_rom.py make     write .cache/exam/faults-rom/N, each a copy with one fault
    ../../dev.sh sh parity/exam/faults_rom.sh     build and run them (seed 1)
    faults_rom.py judge    count what each one breaks; exits 1 when a fault goes unnoticed"""
import contextlib
import io
import shutil
import sys
from pathlib import Path

TOP = Path(__file__).resolve().parent.parent.parent
OUT = TOP / ".cache/exam/faults-rom"
FAULTS = [
    ("binary_diff", "pub const CHUNK_SIZE: i64 = 1024", "pub const CHUNK_SIZE: i64 = 1023", "differences joined over another border"),
    ("binary_diff", "differences.sort_by_key(|difference| difference.offset);", "", "a patch is applied in the order written"),
    ("binary_diff", "difference.offset + 1).max()", "difference.offset).max()", "needed amount one short"),
    ("byte_util", "swap(data, 4)", "swap(data, 2)", "words swapped as pairs"),
    ("changes", "if covered < other.len()", "if covered + 1 < other.len()", "a last changed byte forgotten when runs meet"),
    ("file_bytes", "pub const BLOCK: i64 = 0x8000", "pub const BLOCK: i64 = 0x4000", "blocks of 16 KB"),
    ("file_bytes", "let to = if to == from { to + 1 } else { to };", "let to = to + 1;", "a slice that no longer misses changes in its last block"),
    ("file_bytes", "self.lengths.file = self.lengths.file.min(size);", "", "a cut file still shows its old bytes"),
    ("file_bytes", "shared.writes += 1;", "", "clones keep working after the file was written"),
    ("data", "usize::from(filler).checked_mul(count)", "Some(count)", "looks for room as the author meant"),
    ("eeprom", "running = running.wrapping_add(0x1021_0000)", "running = running.wrapping_add(0x1020_0000)", "another checksum"),
    ("eeprom", "(1..=28).contains(&defaults.coin_setting)", "(1..=27).contains(&defaults.coin_setting)", "coin setting 28 left out"),
    ("eeprom", "1..=42 => length as u8", "1..=41 => length as u8", "42 bytes of settings refused"),
    ("eeprom", "blank_is_valid {\n        return true;", "blank_is_valid {\n        return false;", "blank settings refused"),
    ("generic_patch", "0xEC, 0x31, 0x0C, 0x60, 0x04, 0x1E, 0x43", "0xEC, 0x31, 0x0C, 0x60, 0x04, 0x1E, 0x44", "one free play pattern wrong"),
    ("header", "data[0x4FF] = 0xFF;", "", "an empty header differs"),
    ("header", "raw[1] & 2 != 0", "raw[1] & 1 != 0", "silence read from the wrong bit"),
    ("header", "unwrap_or(&texts[0])", "unwrap_or(&texts[7])", "garbage text number gives the last text"),
    ("rom_patch", "0 | 1 | 0xDDDD_DDDD", "0 | 1", "an unarmed trojan is not recognized"),
    ("rom_patch", "date / 100 % 100", "date / 100 % 1000", "month with a digit of the year"),
    ("rom_patch", "0xCF, &options", "0xCF, &debug", "options and debugging mixed up"),
    ("rom_patch", "section.length <= Self::MAX_TROJAN_SIZE", "section.length < Self::MAX_TROJAN_SIZE", "a section of just the largest size is skipped"),
    ("rom_patch", "u64::from(entry) < u64::from(start) + u64::from(section.length)", "u64::from(entry) <= u64::from(start) + u64::from(section.length)", "the entry may lie just past a section"),
    ("rom_patch", "        executable.sections.push(Section {\n            offset: end_of(&data)?", "        executable.sections.insert(0, Section {\n            offset: end_of(&data)?", "the trojan is loaded first"),
    ("settings/model", "(half & 0xF) as u8", "(half & 0x7) as u8", "half bytes lose a bit"),
    ("settings/model", "default.or(setting.current)", "setting.current.or(default)", "a read-only setting keeps its value"),
    ("settings/model", "parsed.entry(setting.name.to_lowercase()).or_insert(setting.current);", "parsed.insert(setting.name.to_lowercase(), setting.current);", "the last of a name counts"),
    ("settings/parse", "nth(9)", "nth(8)", "eight characters cut from a copied default"),
    ("settings/parse", "for (sign, mark) in [(1, '+'), (-1, '-')]", "for (sign, mark) in [(-1, '-'), (1, '+')]", "minus before plus"),
    ("settings/parse", "beside + usize::from(placing.after)", "beside + usize::from(!placing.after)", "before and after swapped"),
    ("settings/parse", "text.contains(\" to \")", "false", "a range with a dash is accepted"),
    ("settings/naomi", "eeprom.set_length(settings.game.length()? as i64)?;", "", "game settings are left out of the EEPROM"),
    ("settings/json", ".rev().find(|(name, _)| name == key)", ".rev().find(|(name, _)| name.eq_ignore_ascii_case(key))", "keys in any case"),
    ("text", "matches!(chars.next(), Some('x' | 'X'))", "matches!(chars.next(), Some('x'))", "0X refused"),
    ("text", "'\\u{1c}'..='\\u{1e}' | ", "", "old control characters end no line"),
]
# These are asked with port_image.py's made-up games instead (make them first: runs/fake).
IMAGE = [
    ("file_bytes", "out[from_file..].fill(0);\n        self.changes.lay_over(at, out);\n        Ok(count)", "out[from_file..].fill(0);\n        self.changes.lay_over(at - at % BLOCK, out);\n        Ok(count)", "changes laid as if every read began at a block"),
    ("changes", "if run_end <= start {", "if run_end <= start || at < start {", "a change that began before the read is lost"),
    ("prepare", "attaching && serial", "!attaching && serial", "the protection patch is left out"),
    ("prepare", "choose(&header, *region, choices)?", "choose(&header, Region::ALL[0], choices)?", "always the first region"),
    ("rom_patch", "pub const SRAM_LOCATION: u32 = 0x20_0000;", "pub const SRAM_LOCATION: u32 = 0x20_0004;", "SRAM goes to another place"),
]


def make():
    shutil.rmtree(OUT, ignore_errors=True)
    for n, (file, old, new, _) in enumerate(FAULTS + IMAGE):
        shutil.copytree(TOP / "crates/rom", OUT / str(n), ignore=shutil.ignore_patterns("tests", "examples"))
        path = OUT / str(n) / "src" / f"{file}.rs"
        text = path.read_text()
        assert text.count(old) == 1, (old, text.count(old))
        path.write_text(text.replace(old, new))
    (OUT / "count").write_text(str(len(FAULTS)))
    (OUT / "images").write_text(str(len(FAULTS + IMAGE)))


def judge():
    import port_rom
    missed = 0
    for n, (*_, what) in enumerate(FAULTS):
        for f in ("questions", "answers", "rom-questions-fit", "rom-answers-fit"):
            (OUT / str(n) / f"{f}.jsonl").unlink(missing_ok=True)
            (OUT / str(n) / f"{f}.jsonl").symlink_to(TOP / f".cache/exam/runs/1/{f}.jsonl")
        text = io.StringIO()
        with contextlib.redirect_stdout(text):
            caught = port_rom.judge(OUT / str(n))
        lines = text.getvalue().splitlines()
        cases = next(int(x.split("'miss': ")[1].split(",")[0].split("}")[0]) if "'miss'" in x else 0 for x in lines if " cases {" in x)
        first = next((x.split(" MISS")[0] for x in lines if " MISS step" in x), "")
        print(f"{'caught' if caught else 'UNNOTICED':9} {cases:4} cases  {what}   ({first})")
        missed += not caught
    import port_image
    for n, (*_, what) in enumerate(IMAGE, len(FAULTS)):
        for f in ("requests", "expected"):
            (OUT / str(n) / f"{f}.jsonl").unlink(missing_ok=True)
            (OUT / str(n) / f"{f}.jsonl").symlink_to(TOP / f".cache/exam/runs/fake/{f}.jsonl")
        text = io.StringIO()
        with contextlib.redirect_stdout(text):
            caught = port_image.judge(OUT / str(n))
        print(f"{'caught' if caught else 'UNNOTICED':9} images  {what}: {text.getvalue().splitlines()[-1]}")
        missed += not caught
    print(f"{len(FAULTS + IMAGE) - missed} of {len(FAULTS + IMAGE)} faults caught")
    return 1 if missed else 0


if __name__ == "__main__":
    sys.exit(make() if sys.argv[1] == "make" else judge())
