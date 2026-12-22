# Where `booty-netdimm` differs from the original

Everything here is checked by `parity/netdimm/run` unless it says otherwise. Case names are the judge's.

## Deliberate differences

1. **A packet always goes out whole.** The original calls `socket.send` once and ignores how much was taken (`netdimm.py:377`). With a slow receiver and a full send buffer the system takes only part, the rest is lost, and the cabinet reads the next header out of the middle of the game. Rust sends the rest, or fails with `Error::Send`. When the system takes everything, the bytes are the same. **Decided by the coordinator**, who saw the original lose 2,778 of 8,392,196 bytes. *Evidence here:* cases `send in halves` (simulated) and `tcp slow reader and small buffer` (a real connection; each run of the judge prints how much of the game arrived from each version), both in `known.tsv`; Rust tests `a_slow_receiver_and_a_small_buffer_lose_nothing` and `a_receiver_that_stops_is_an_error`.
2. **A closed connection is noticed at once.** The original asks a closed socket again and again, using a whole processor core, and fails after 10 seconds (`netdimm.py:300`). Rust fails the same way immediately. The judge compares the error and the bytes, and does not count those 10 seconds.
3. **No endless waiting.** Where the original can wait forever, Rust ends with `Error::Stuck`: after 60 seconds in which nothing moved, or after 100 packets in a row that held nothing new. The judge requires that the original waited over a minute at that same step, and that everything up to there was the same. Only homebrew programs on the cabinet can cause this; sending a game never does. Cases `hang ...`, `receive packet from nobody`, `receive packet 765`.
4. **No endless data.** An answer over 16 MB, or over 64 MB of unfinished messages, ends with `Error::TooMuchData`. The original collects it until memory runs out. Checked by a Rust test only, because the original cannot finish.
5. **Streaming.** `send` reads from any reader and needs the total beforehand. `receive` writes to any writer, so on an error the writer already holds the first part, where the original returns nothing. A reader or writer that fails gives `Error::Source` or `Error::Sink`.
6. **Python's own errors have names.** `struct.error` is `RegisterSize` or `OutOfRange`, `zlib.error` is `Zlib`, and `ValueError` from the cipher is `Unaligned`. The judge compares the kind and the moment, not Python's wording. Times inside printed lines may differ by a microsecond, because the two languages add up small numbers differently.
7. **A connection that is late stays closed.** After a connection attempt times out, the original keeps the socket, and could go on to use it if the cabinet answered later. Rust closes it. Every later call then fails to send, as it does in the original when the cabinet never answers. Not testable without a network that delays connections.
8. **Timeouts are 64-bit numbers.** A larger one in `NETDIMM_TIMEOUT_SECONDS` becomes the largest. Both versions then refuse to connect, but the debug text shows another number (case `env timeout '99999999999999999999'`, listed in `known.tsv`). Digits outside ASCII, which Python's `int()` accepts, count as not a number.
9. **Global variables became `Messenger`.** The original keeps message counters per process. Rust keeps them per `Messenger`, so two conversations cannot mix.
10. **Argument types.** Addresses and values are unsigned 32-bit numbers, so what Python only refuses while running does not compile.

## Kept, although it looks like a mistake

- After a failed connection the object is useless: every later call skips connecting and fails to send (`netdimm.py:314`). Make a new `NetDimm` for each job, as `cabinetd` does.
- A register that reads as all ones counts as valid for the send status, because its checksum happens to fit (`message.py:29`). A program that is not there then looks like a packet of 4095 bytes.
- The two-second limit on reading a register does not apply to zeros (`message.py:67`; Python binds `and` before `or`). See 3 for where Rust stops.
- `reboot` sets a time limit of 10, though the original's note says the firmware takes only values below 10. Its key-chip workaround does the same.
- Message lengths over 65535 wrap around.
- "Key code must by 8 bytes in length" is the original's spelling.

## Additions

`NetDimm::identify` asks one question to recognize a NetDIMM. `send` returns the checksum, and stops when the progress callback says so. `Messenger::resume` sets the first number. `pretend` is the pretend cabinet.

## What this does not prove

The pretend cabinets were written from the same notes as the port. Parity shows that the Rust version does what the original does. It says nothing about how a real NetDIMM behaves, and nothing was run on one.
The original's macOS path is ported but was not run. Its other half, `ALTERNATE_TIMEOUT_HANDLING`, was.
