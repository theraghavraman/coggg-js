# Speed work, branch speed-2

Each change below has the numbers before and after, measured with the engine alone
(`cjs --shell run.js` in Octane 2, and JetStream 3 files run 20 times each), three
rounds, middle value. "GitHub ARM" is the Linux ARM64 runner of the kit's
shell-compare workflow (branch bench-speed-2 in theraghavraman/coggg); "local" is a
4-core x86-64 cloud machine, which is noisy (NavierStokes alone swings 8k to 15k).

A note on the macOS runner: a run where "old" and "new" were the same commit
(bbff959) still gave "new" +16% on Octane, because whichever version ran second in
each round was faster. The workflow now throws one run away first and swaps the order
in round 2. The Linux ARM runner gave the same commit within 1%.

## Profile of main (bbff959), Octane 2, local x86-64

Octane 6,310. 64% of the time is in machine code, 33% in the engine's Rust.
Top items by suite:

- Richards, Crypto, NavierStokes, zlib, Mandreel: over 80% machine code; what
  matters there is the code itself.
- Splay: 84% in the engine, mostly the collector (marking 31%, sweeping 8%).
- EarleyBoyer, RayTrace: dropping values (reference counts) and the collector.
- RegExp: 67% in the engine, mostly compiling machine code for the many regexps
  and the regexp search itself.
- PdfJS: joining and flattening strings.
- CodeLoad: the parser (91%).
- Box2D: calls into native functions, parseInt.
- Typescript: the collector's marking and charCodeAt.

## 1. Values of 8 bytes

Before: a value was a 16-byte Rust enum (tag word plus payload). Now it is one
64-bit word: numbers are stored as their own bits, and everything else is a NaN
with a tag in the top 16 bits (undefined/null/booleans, objects, symbols,
environments, strings, BigInts, accessor pairs). Strings and BigInts keep their
reference count; the pointer sits in the low 48 bits. Registers, array elements and
property slots take half the room, and machine code moves a value in one instruction
and checks its kind with one compare of the high word.

`unsafe` is kept to two small blocks (value.rs: Clone/Drop and the view of a
counted pointer; string.rs: into_raw/from_raw/count_up), each with a SAFETY note.
lib.rs is now `#![deny(unsafe_code)]` instead of forbidding it outside the JIT.
Tests: value::tests (size is 8; each kind round-trips; every NaN becomes one NaN;
reference counts stay right through clone/drop; `from_bits` refuses counted bits,
which caught a double free during the work).

Numbers, local x86-64, three rounds, middle value:

| | main | 8-byte values |
|---|---:|---:|
| Octane 2, interpreter only | 1,470 | 1,858 (+26%) |
| Octane 2, with machine code (geometric mean of suites) | 6,622 | 6,932 (+5%) |
| Peak memory, tests/memory.rs "after a great many objects" | 283 MB | 221 MB |

Faster suites (with machine code): CodeLoad 1.39x, EarleyBoyer 1.25x, Splay 1.25x,
Mandreel 1.17x, Typescript 1.12x. Slower: RegExp 0.80x, Richards 0.96x (both within
this machine's noise on some rounds; checked again on GitHub ARM below).

GitHub ARM (Linux ARM64 runner, shell-compare run 53171325710, three rounds, middle
value): Octane 2 9,793 -> 10,077 (+3%). RayTrace 1.20x, EarleyBoyer 1.17x, Box2D
1.12x, Richards 1.09x, Typescript 1.09x; slower: PdfJS 0.86x, MandreelLatency
0.91x, Splay 0.94x, CodeLoad 0.96x. JetStream files: most 1.03x to 1.30x faster
(doxbee-async 1.30x, doxbee-promise 1.18x); hash-map 0.87x slower (see 2).

test262: 97,483 right, 1,123 wrong, the same as main. Engine tests and the programs
with `--features eager` pass; fmt and clippy clean.

One test changed: tests/memory.rs `after_a_great_many_objects` allowed the heap
to keep 2/3 of its peak after collecting; with the peak itself lower by a fifth, what
stays (the same 169 MB of live objects) is now a larger share of it, so the check
allows 4/5.

## 2. Strict equality in machine code

Found while looking at why hash-map got slower with 8-byte values: `===` between
two values of unknown kind called into the engine for everything but objects,
numbers included, and between strings always. hash-map compares `typeof` results
(`switch (typeof key)`), which are different strings most of the time.

Now machine code decides itself: two numbers by comparing them as numbers (so NaN
and minus zero come out right), the same bits as equal, different kinds as not
equal, and two strings that are both atoms (every `typeof` result and every string
constant in code is one) by their atom numbers. Only strings that aren't atoms and
big numbers go to the engine. `Value::same` in Rust does the same with bits.

Test: tests/programs/machine-code.js ("strict" and "types" lines, checked against
Node), value::tests::same_is_strict_equality.

Local x86-64, hash-map.js 20 iterations: main 2,240 ms, 8-byte values 2,370 ms,
with this 1,590 ms. A `typeof` loop: main 212 ms, now 187 ms. test262 parts for
`===`, `!==`, `switch`, `typeof`, `Object.is`: unchanged, all right.
