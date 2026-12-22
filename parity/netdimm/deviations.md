# Where `booty-netdimm` differs from the original

Everything here is checked by `parity/netdimm/run` unless it says otherwise. Case names are the judge's.

## Deliberate differences

1. **A packet always goes out whole.** The original calls `socket.send` once and ignores how much was taken (`netdimm.py:377`). With a slow receiver and a full send buffer the system takes only part, the rest is lost, and the cabinet reads the next header out of the middle of the game. Rust sends the rest, or fails with `Error::Send`. When the system takes everything, the bytes are the same. **Decided by the coordinator**, who saw the original lose 2,778 of 8,392,196 bytes. *Evidence here:* cases `send in halves` (simulated) and `tcp slow reader and small buffer` (a real connection; each run of the judge prints how much of the game arrived from each version), both in `known.tsv`; Rust tests `a_slow_receiver_and_a_small_buffer_lose_nothing` and `a_receiver_that_stops_is_an_error`.
2. **A closed connection is noticed at once.** The original asks a closed socket again and again, using a whole processor core, and fails after 10 seconds (`netdimm.py:300`). Rust fails the same way immediately. The judge compares the error and the bytes, and does not count those 10 seconds.
3. **No endless waiting.** Where the original can wait forever, Rust ends with `Error::Stuck`: after 60 seconds in which nothing moved, or on the 101st packet in a row that holds nothing new. While sending a packet, only a program that asks for something further along than ever before counts as moving, so one that goes back and forth is given up too (case `hang send packet back and forth`). The judge requires that the original waited over a minute at that same step, and that everything up to there was the same. Only homebrew programs on the cabinet can cause this; sending a game never does. Cases `hang ...`, `receive packet from nobody`, `receive packet 765`.
4. **No endless data.** An answer over 16 MB, or over 64 MB of unfinished messages, ends with `Error::TooMuchData`. Every message and every part of one counts for 128 bytes besides its data, so parts without data reach the limit too. The original collects both until memory runs out. Checked by Rust tests only (`an_endless_answer_is_cut_off`, `unfinished_messages_have_a_limit`), because the original cannot finish.
5. **Streaming.** `send` reads from any reader and needs the total beforehand. `receive` writes to any writer, so on an error the writer already holds the first part, where the original returns nothing. A reader or writer that fails gives `Error::Source` or `Error::Sink`.
6. **Python's own errors have names.** `struct.error` is `RegisterSize` or `OutOfRange`, `zlib.error` is `Zlib`, and `ValueError` from the cipher is `Unaligned`. The judge compares the kind and the moment, not Python's wording. Times inside printed lines may differ by a microsecond, because the two languages add up small numbers differently.
7. **A connection that is late stays closed.** After a connection attempt times out, the original keeps the socket, and uses it if the cabinet answers later: `parity/exam/late_connect.py` on branch `exam` shows its next call working on 127.0.0.1. Rust closes it, so every later call fails to send, as it does in the original when the cabinet never answers. Rust test `a_connection_that_comes_late_is_not_used`. `cabinetd` makes a new `NetDimm` for each connection, so it never meets this.
8. **Timeouts are 64-bit numbers.** A larger one in `NETDIMM_TIMEOUT_SECONDS` becomes the largest. Both versions then refuse to connect, but the debug text shows another number (case `env timeout '99999999999999999999'`, listed in `known.tsv`). Digits outside ASCII, which Python's `int()` accepts, count as not a number.
9. **Global variables became `Messenger`.** The original keeps message counters per process. Rust keeps them per `Messenger`, so two conversations cannot mix.
10. **Argument types.** Rust's numbers have a size, so a number that is negative or too large does not compile. The original finds out while running. Of the cases of the blind exam (`parity/exam`) it refuses 32 and accepts 37: it cuts message ids over 16 bits and sends them (`netdimm.message/256`, `/257`), cuts values for the status registers to 24 bits (`/130`), takes any number for a checksum (`/6`), returns nothing for a chunk of negative length (`netdimm.netdimm/465`), and sends nothing, without an error, for a chunk at a negative place that holds no data (`netdimm.netdimm/336`). A Rust caller has to cut the number itself.
11. **A log callback cannot fail.** In the original an error in the callback comes out of `send` and stops it halfway (`netdimm.netdimm/474`). Rust's callback returns nothing, and stopping is what the progress callback is for.
12. **One kind of log callback.** The original calls `log(text, newline=...)`, and if that raises a `TypeError`, calls again as `log(text, end=...)`, for `print` (`netdimm.py:287`). Rust's gets the text and whether a line ends. The judge runs the original both ways and compares the lines, but the second call has no counterpart, so the inventory counts it as `different` and not as covered.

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
