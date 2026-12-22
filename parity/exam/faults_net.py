#!/usr/bin/env python3
"""Does the exam still bite? Puts one small fault at a time into a copy of the netdimm port and expects misses.

    faults_net.py make     write .cache/exam/faults/N, each a copy with one fault
    ../../dev.sh sh parity/exam/faults_net.sh     build and run them (seed 1)
    faults_net.py judge    count what each one breaks; exits 1 when a fault goes unnoticed"""
import contextlib
import io
import shutil
import sys
from pathlib import Path

TOP = Path(__file__).resolve().parent.parent.parent
OUT = TOP / ".cache/exam/faults"
FAULTS = [
    ("netdimm", "let mut sequence = 2u32", "let mut sequence = 1u32", "games start at piece 1"),
    ("netdimm", "chunk, next == total)?", "chunk, false)?", "the last piece is not marked"),
    ("netdimm", "let crc = !crc.sum();", "let crc = crc.sum();", "checksum not inverted"),
    ("netdimm", "chunk.length() <= 10", "chunk.length() < 10", "empty pieces accepted"),
    ("netdimm", "u64::from(GAME_RECORD), &[0; 32], false)?;", "u64::from(GAME_RECORD), &[0; 32], true)?;", "the wipe is marked last"),
    ("netdimm", "READ_LIMIT: Duration = Duration::from_secs(10)", "READ_LIMIT: Duration = Duration::from_secs(11)", "11 seconds instead of 10"),
    ("netdimm", "        report(progress, address, total)?;\n        let crc", "        let crc", "no last progress call"),
    ("netdimm", "key.iter().rev().copied()", "key.iter().copied()", "key not turned around"),
    ("netdimm", "PeekPoke::Short if address & 1", "PeekPoke::Short if address & 2", "wrong alignment for two bytes"),
    ("netdimm", "dimm.send_time_limit(10)", "dimm.send_time_limit(9)", "9 minutes after a reboot"),
    ("netdimm", "stream.write_all(&wire).map_err(Error::Send)", "stream.write(&wire).map(drop).map_err(Error::Send)", "data lost as in the original"),
    ("netdimm", "self.link = Link::Dead;", "self.link = Link::None;", "works again after a failed connection"),
    ("netdimm", "0 | 1 => CrcStatus::Checking", "0 => CrcStatus::Checking", "status 1 unknown"),
    ("types", "{:x}.{:02x}", "{:x}.{:x}", "version 4.1 for 4.01"),
    ("message", "value == 0 || (value == u32::MAX &&", "(value == 0 || value == u32::MAX) && (", "the time limit also counts for zeros"),
    ("message", "MAX_EMPTY_READS: u32 = 10", "MAX_EMPTY_READS: u32 = 11", "one more empty read"),
    ("message", "first.checked_add(1).unwrap_or(1)", "first.checked_add(2).unwrap_or(1)", "looks two numbers ahead"),
    ("message", "MAX_MESSAGE_TIMEOUT: Duration = Duration::from_secs(3)", "MAX_MESSAGE_TIMEOUT: Duration = Duration::from_secs(4)", "4 seconds instead of 3"),
    ("message", "        if status & 0xFFF > 0 {", "        if status & 0xFFF > 3 {", "a packet begun is not started over"),
    ("message", "data.len() as u16, (index", "(data.len() as u16).wrapping_add(1), (index", "length one too high"),
    ("message", "compressed.len() + 4 < data.len()", "compressed.len() + 4 <= data.len()", "compresses when it gains nothing"),
    ("message", "self.receive_sequence > 1 && self.finished(1)", "self.receive_sequence > 2 && self.finished(1)", "a restart at 2 goes unseen"),
]


def make():
    shutil.rmtree(OUT, ignore_errors=True)
    for n, (file, old, new, _) in enumerate(FAULTS):
        shutil.copytree(TOP / "crates/netdimm/src", OUT / str(n) / "src")
        shutil.copy(TOP / "crates/netdimm/Cargo.toml", OUT / str(n))
        path = OUT / str(n) / "src" / f"{file}.rs"
        text = path.read_text()
        assert text.count(old) == 1, (old, text.count(old))
        path.write_text(text.replace(old, new))
    (OUT / "count").write_text(str(len(FAULTS)))


def judge():
    import port_net
    missed = 0
    for n, (*_, what) in enumerate(FAULTS):
        for f in ("questions", "answers", "questions-fit", "answers-fit"):
            (OUT / str(n) / f"{f}.jsonl").unlink(missing_ok=True)
            (OUT / str(n) / f"{f}.jsonl").symlink_to(TOP / f".cache/exam/runs/1/{f}.jsonl")
        text = io.StringIO()
        with contextlib.redirect_stdout(text):
            caught = port_net.judge(OUT / str(n))
        cases = [int(line.split("'miss': ")[1].split("}")[0].split(",")[0]) if "'miss'" in line else 0 for line in text.getvalue().splitlines() if "cases {" in line]
        first = next((line.split(" MISS")[0] for line in text.getvalue().splitlines() if " MISS" in line and "/" in line), "")
        print(f"{'caught' if caught else 'UNNOTICED':9} {cases[0]:4} cases  {what}   ({first})")
        missed += not caught
    print(f"{len(FAULTS) - missed} of {len(FAULTS)} faults caught")
    return 1 if missed else 0


if __name__ == "__main__":
    sys.exit(make() if sys.argv[1] == "make" else judge())
