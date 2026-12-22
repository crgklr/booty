# The blind exam

Written from DragonMinded's source only (commit 7283a49, arcadeutils 0.1.11). It makes seeded cases, runs the unmodified original on them, and writes down everything observable. A port answers the same questions; `check` compares.

## Running it

```sh
./setup.sh                                  # offline; makes ../../.cache/exam
P=../../.cache/exam/py3.14/bin/python
nice $P exam.py make --seed 7               # questions.jsonl and answers.jsonl in ../../.cache/exam/runs/7
nice $P exam.py make --seed 7 --scale 10    # ten times the random cases
nice $P exam.py make --real --dir DIR       # the owner's game files (BOOTY_TEST_ROMS or ~/Code/booty/roms), opened read-only
nice $P exam.py check answers.jsonl port.jsonl --show 40   # exit 0 only when every case matches
nice $P exam.py cover                       # branches of the original reached; needs Python 3.14
nice $P exam.py replay questions.jsonl      # the original again, from the files alone
nice $P tcp.py questions.jsonl answers.jsonl [--longest 5]   # network scripts over real TCP on 127.0.0.1
nice $P short_send.py                       # the original losing data on a slow connection
python3 inventory.py > inventory.tsv
```

`--only "naomi.rom" "patch files"` limits the suites. The same seed gives the same files; another seed gives other random cases and other random data in the fixed ones. `EXAM_PYTHONS="3.14 3.12" ./setup.sh` adds a second Python. `setup.sh` needs `uv` with pycryptodome and typing_extensions in its cache, and stops if they are missing.

| File | Job |
|---|---|
| `gen_rom.py`, `gen_settings.py`, `gen_net.py`, `gen_real.py` | the cases |
| `original.py` | every operation, as a call to the original: the exact meaning of each `op` |
| `peer.py` | the pretend cabinet and clock the original runs against |
| `values.py` | how values are written |
| `compare.py` | what counts as the same |
| `unreached.tsv` | branches no case can reach, each with the reason |
| `real-answers.jsonl`, `real-questions.jsonl` | the 15 game files on Dec 22, 2026: parsed headers and hashes |

## What an adapter does

Read `questions.jsonl`, one JSON object a line. For each, start with nothing (no objects, no message.py state, no environment variables), do the steps in order, and print one line. Never read `answers.jsonl`.

```json
{"id":"naomi.rom/7","kind":"read","steps":[{"op":"rom.new","as":"r","data":{"b":"4e41"}},{"op":"rom.valid","h":"r"}]}
{"id":"naomi.rom/7","results":[{"ok":null},{"ok":false}]}
```

- `"as":"x"` keeps the step's result as object `x`; the result is then `{"ok":null}`, unless it is plain bytes. `"h":"x"` uses it. An operation that changes an object changes it for later steps, **also when it fails halfway**.
- A step whose object was never made, or whose `index` is past the end, answers `{"skipped":true}`.
- Steps after an error still run.

### Values

| Written | Means |
|---|---|
| `{"b":"0aff"}` | bytes |
| `{"b":[{"hex":".."},{"fill":0,"n":9},{"rand":5,"n":9},{"asset":"trojan"}]}` | input bytes in pieces: hex, one byte repeated, random, and `homebrew/settingstrojan/settingstrojan.bin` |
| `{"h":"f"}` where bytes go | the kept object, a FileBytes or bytes |
| `{"len":n,"sha256":".."}` | answer bytes longer than 512; an adapter may write them in full |
| `[[key,value],..]` | a dictionary, in its order |
| enum | the member's name |
| date | `[year,month,day]` |

`rand` is xorshift32: `x = seed` (0 means 1); for each byte `x ^= x<<13; x ^= x>>17; x ^= x<<5` on 32 bits, then the low 8 bits. Lists longer than 300 are shortened by the comparer, on both sides. Integers can be negative or over 32 bits, on purpose: the original refuses them with an error, and where it refuses is part of the answer. `values.out` shows the fields of each object.

### Results

- `ok`: the value.
- `err`: `type`, `msg`, `by`, `at`, and `cause` when the original used `raise .. from`. `by` is `source` for an error the original raises itself, `python` for one Python raised under it. The adapter writes `type`, `msg`, `filename` and `context` where they apply, and `cause` in the same form. For `python` errors only the type is compared (`struct.error`: number does not fit or wrong length; `IndexError`; `KeyError`; `ValueError`; `TypeError`; `AttributeError`; `UnicodeDecodeError`; `UnicodeEncodeError`; `UnboundLocalError`; `OSError`; `zlib.error`; `TimeoutError`; `ConnectionResetError`; `ConnectionRefusedError`; `BrokenPipeError`).
- `out`: text printed, with times as `<time>`. `log`: `[text, newline]` for each log call. `progress`: `[done, total]` for each call.
- `hang`: the original would never return. No case in seeds 1 to 3 does.

`check` says `match`, `text` (only the wording of a `source` error differs) or `miss`. The exit code is 0 only when all match.

### Network cases

`net` lists the connections in order. The adapter plays the cabinet for each, following `steps`; `tcp.py`'s `play` is that in 40 lines.

| Step | Meaning |
|---|---|
| `["r",n]` | wait until n bytes in all have arrived on this connection |
| `["s",bytes]` | send, as one piece |
| `["t",x]` | wait x seconds |
| `["eof"]` | stop sending, keep the connection |
| `["rst"]` | reset the connection |
| `["sendfail",n]` | the client's send fails (broken pipe) once n bytes were taken |
| `["sendmax",n]` | each send takes at most n bytes and says so |
| none left | say nothing more, keep reading |

`"connect":"refused"` or `"timeout"` means that connection is never made. A connection not in the list is refused. The answer has `wire`: for each connection, everything the client sent, cut into packets by their own length field.

- `seconds` is how long the case takes on a real clock. Waits sit at least 0.2 seconds to either side of a limit (0.4 for the 10-second read limit). Reading after `eof` spins for the full 10 seconds in the original.
- `model_only` cases need a transport that fails on demand; real TCP cannot give them exactly.
- `only_info` cases differ from others only in `info`, which records socket calls and time and is not compared.
- `zlib` marks cases whose bytes depend on the compressor.

## The Rust port of netdimm

`adapter/` answers the netdimm questions with `crates/netdimm`. It is a package of its own, outside the workspace. `adapter/prepare.sh` copies the crate to `.cache/exam/port` and appends the calls in `adapter/opened/`, which reach its private functions and counters; the crate's own text is not changed.

```sh
adapter/prepare.sh
../../dev.sh sh -c 'cd parity/exam/adapter && cargo build --release --offline'
./run_net.sh 1                              # fit, ask and judge runs/1
adapter/target/release/exam-adapter --many  # programs that never stop: where the port gives up, and its most memory
../../dev.sh sh -c 'cd .cache/exam/runs/1 && /app/parity/exam/adapter/target/release/exam-adapter questions.jsonl --tcp 5.5 > tcp.jsonl'
$P port_net.py judge RUN                    # exit 0 when every difference has a rule
$P port_net.py judge RUN tcp                # the same for the run over real TCP
$P faults_net.py make; ../../dev.sh sh parity/exam/faults_net.sh; $P faults_net.py judge
$P late_connect.py                          # the original using a connection that came late
```

`port_net.py` holds one strict rule for each allowed difference. A question with a number that the port's types cannot hold is asked twice: once as it is, and once ("fit") without that step, so the rest of it still counts. The adapter answers such a step `{"unsupported": why}`.

## The Rust port of naomi and settings

`adapter-rom/` answers the other questions with `crates/rom`, in the same way: `adapter-rom/prepare.sh` copies the crate to `.cache/exam/port-rom` and appends `adapter-rom/opened/`.

```sh
adapter-rom/prepare.sh
../../dev.sh sh -c 'cd parity/exam/adapter-rom && cargo build --release --offline'
./run_rom.sh 1 2                            # ask and judge runs/1 and runs/2; exit 0 when every difference has a rule
$P unreachable.py                           # branches in parity/rom/unreachable.tsv that the cases reach all the same
$P faults_rom.py make; ../../dev.sh sh parity/exam/faults_rom.sh; $P faults_rom.py judge    # over runs/1
```

A rule in `port_rom.py` whose name starts with `UNDESCRIBED` is a difference that no entry of `parity/rom/deviations.md` tells of.

`port_image.py` checks `prepare` and `Image`. The original changes each game as `netboot/hostutils.py` does (patches, then EEPROM, then SRAM). Its result is read in blocks of 32 KB and again from the list of changes, and the two must agree. The port must give the same whole file and the same windows, among them reads that begin and end around a border of 32 KB. Only hashes are kept.

```sh
export BOOTY_TEST_ROMS=~/Code/booty/roms    # read only; four minutes
$P port_image.py ask DIR; adapter-rom/target/release/exam-adapter-rom --image DIR/requests.jsonl > DIR/images.jsonl; $P port_image.py judge DIR
$P port_image.py fake DIR/roms              # made-up games: the two that need a protection patch, settings attached already, odd lengths
$P port_image.py hostile DIR                # a game made to waste time; its requests.jsonl goes to the adapter with BOOTY_TEST_ROMS=DIR/roms
```

## Where the source is unclear, or leans on Python or the system

1. `sock.send` may take part of the data and the original ignores that (`netdimm.py:377`). `short_send.py` shows it.
2. The compressor. `send_message` uses `zlib.compress(level=9)` and sends compressed only if that is smaller. zlib 1.3.1 and zlib-ng, which Fedora's Python uses, gave different bytes for 77 of 400 samples and different lengths for 66. The compressed cases here give the same bytes with both.
3. "The default for setting .. could not be determined" lists names from a set, in an order that changes per run (`settings.py:139`). The comparer sorts them.
4. `NaomiSettingsManager.files` follows `os.listdir`, which has no order. Answers are sorted.
5. Definition files are opened as text: the system's encoding (UTF-8 here), and `\r\n` or `\r` become `\n`.
6. `str.splitlines` also ends lines at `\v \f \x1c \x1d \x1e \x85 U+2028 U+2029`; `strip` removes all Unicode spaces; `int()` takes `_`, `+`, `-`, spaces and digits of any script, and `0x` in base 16; `lower()` is full Unicode. File names compare by case.
7. `hex()` of a negative number, less two characters, prints `X5` for -5 in patch errors.
8. Error texts for wrong JSON contain Python's form of the value: `None`, `True`, `{'a': 1}`.
9. `FileBytes` opened read-only fails only when written back. A negative seek is an `OSError` on a file and a `ValueError` on memory; files are used here.
10. The connect timeout is 1 second, whatever timeout is asked for. On macOS, or with `ALTERNATE_TIMEOUT_HANDLING`, `setblocking(True)` cancels the timeout just set, so nothing times out.
11. `time.time()` is the wall clock, so a clock change moves the 2, 3 and 10 second limits.
12. message.py keeps its sequence numbers and half-received messages in module variables: one set for all cabinets.
13. pycryptodome accepts weak DES keys and ignores parity bits. Other libraries may not.
14. `4 bytes, default is value of X` with no condition builds 4,294,967,296 rules. It is not run here.
15. An `ArrayBridge` kept while the EEPROM's length changes goes on using the old length. Not a case.
16. Python 3.14.11 and 3.12.12 gave the same answers for all of seed 1.

## Not examined

- `naomi/settings/editor.py`, a terminal screen. It is in the inventory only.
- Branches in `unreached.tsv`, and Python-only misuse such as text where bytes go.
- What a real NetDIMM does: whether a firmware splits or orders answers this way, how it behaves while restarting or with a wrong key, real timing, and whether a patched game starts.
