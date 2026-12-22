# Porting by hill climb

Craig's rule: every port ends at 1:1 parity with its source, reached by a measured loop. This applies to `rom` and `netdimm`. libnaomi is not ported: it stays in C, kept whole in `preserved/`.

## The judge
The original code, run unmodified, is the only source of right answers. Never type an expected value by hand or take it from the Rust version.

## The inventory
Before porting, list every public function, constant, message, option, error and side effect of the source in `parity/inventory.tsv`: source file and line, name, Rust counterpart, cases, state. Generate the list with a tool (Python `ast`, `ctags`, `nm`), not from memory. Nothing leaves the list. An item Booty never calls is still ported.

## The score
`parity/run` feeds the same inputs to both versions and compares everything observable: returned bytes, errors (which kind, on which input), and for network code the exact bytes and their order. It prints and appends to `parity/scores.tsv`:

- **covered**: inventory items with at least one comparing case / all items
- **matching**: cases that match / all cases
- **branches**: branches of the source reached by the cases

Inputs: the source's own tests, real files where there are any, every edge the source branches on, and seeded random inputs, including damaged ones. The usual run takes about a minute; a longer one with fresh seeds runs before each milestone.

## The loop
1. Run. Take the largest group of misses.
2. Find the cause in the source. Fix it in Rust.
3. Run again. **Keep the change only if no previously matching case broke and the score rose.** Otherwise undo it.
4. Commit with the score in the message. Repeat.

It ends when covered and matching are both 100%, every reachable source branch is hit or listed with the reason it cannot be, and three runs with fresh seeds find nothing new.

## What is not allowed
- Dropping, loosening or skipping a case to raise the score.
- Comparing less than everything observable.
- Special-casing test inputs.
- Calling something matched that was not run. Say what could not be tested, and why.

## Bugs in the source
Parity comes first: reproduce the behavior and list it in `parity/deviations.md` with evidence. Two deliberate differences are allowed, each listed there: a panic, hang or memory fault becomes a typed error, and streaming replaces loading a whole file. The coordinator decides on any other.

## The final check
The coordinator reruns the judge with seeds and inputs the porter has not seen, and reads the inventory against the source.
