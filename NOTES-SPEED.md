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

## 3. The first four properties inside the object

The collector's profile on Splay showed the time going to waiting for memory: an
object's properties were a list of their own somewhere else, so marking an object
touched two places, and so did reading a property in machine code. Now the first
four properties live inside the object (`slots.rs`: `inline`, then `rest` for the
others, and `len` for all). Machine code reads a known property with one address
computation (`slot_known`), a property found at run time with one comparison more
(`slot_at`), and adds one (`push_slot`, `add_property`) without growing anything
for the first four. Still all safe Rust outside machine code.

An object is now 120 bytes instead of 80 (four properties inside, one count).
Objects with no properties, arrays most of all, pay for room they don't use.

Test: slots::tests (the places, counts of strings let go of, room), and
machine-code.js "wide" (seven properties from a constructor, six private fields,
properties added by key at run time, read back by name and by key; checked against
Node). tests/memory.rs `after_a_great_many_objects` now checks that what stays after
everything is let go of is the object places themselves (they hold the room for
the first properties now), not that it is under four fifths of the peak.

GitHub ARM, shell-compare run 53176916091, speed-2 (8-byte values and strict
equality) against this, three rounds, middle value:

| | before | after |
|---|---:|---:|
| Octane 2 | 9,612 | 10,155 (+6%) |
| Splay / SplayLatency | 3,284 / 3,115 | 3,932 / 3,962 (1.20x / 1.27x) |
| Box2D | 20,501 | 24,110 (1.18x) |
| EarleyBoyer | 8,250 | 9,249 (1.12x) |
| PdfJS | 7,093 | 7,766 (1.09x) |
| MandreelLatency | 8,407 | 8,015 (0.95x) |
| doxbee-promise (ms, lower is better) | 744 | 904 (0.82x) |
| doxbee-async (ms) | 323 | 377 (0.86x) |

The promise tests make many short-lived small objects; with bigger objects the
collector marks and sweeps more memory (profile: `trace`, `weight`, page faults).

Memory, tests/memory.rs (a million objects of three properties, each with an
array of one): peak 221 MB with 8-byte values, 255 MB with this (283 MB on main).

What didn't work on the way: the first try made the `arguments` object through a
`Vec` and converted it, which made RayTrace 17% slower on GitHub ARM; it now
fills the places directly.

## 4. Holes in arrays in machine code

Counting what machine code handed to the engine in hash-map (a build with
`--features stats`) showed 2.7 million reads of `this._elementData[index]` going
the slow way per 5 iterations: the array was made with `new Array(capacity)`, so
most places are holes, and machine code handed every hole to the engine. A hole
reads as `undefined` unless a prototype has that element; now machine code gives
`undefined` itself when the array is a plain one (its shape is that of `[]`, so
its prototype is `Array.prototype`), neither `Array.prototype` nor
`Object.prototype` had numbered properties when the code was made, and the epoch
(which moves whenever a prototype changes) is still the same.

Test: machine-code.js "holes" (holes before and after `Array.prototype[2]` and
`Object.prototype[3]` are set, a subclass whose prototype has an element; checked
against Node). test262 unchanged (97,483).

GitHub ARM, run 53184116379, the commit before against this: Octane 2 7,295 ->
7,394 (1.01x, within noise), hash-map 1,858 -> 1,811 ms (1.03x), Splay 1.05x,
PdfJS 0.96x. Smaller than the count of slow calls suggested: on that runner
hash-map was already 1.13x faster than main from change 2.

## 5. Values written in one store

A sample of Richards by machine-code address (with `CJS_ASM` dumping the code)
put 13% of all samples on one instruction: a 64-bit load of a value that had just
been written as two 32-bit halves (the truth value of a comparison, then copied).
The processor can't hand a load two separate stores, so the load waits until both
reach memory. Since 8-byte values (change 1), every boolean, `undefined`, `null`,
empty place, new object, scope and object number was written that way. Now each
is put together in a register and written with one 8-byte store
(`store_other`, `store_tagged`, `have_bool`, `have_object`).

Test: machine-code.js "written" (truth values, objects from `new` and literals, the
function itself, `new.target`, a class's parent; checked against Node); the eager
programs run with debug assertions (which check the scratch register is free).
test262 unchanged (97,483).

GitHub, shell-compare run against the commit before, three rounds, middle value:

| | ARM before | ARM after | Mac before | Mac after |
|---|---:|---:|---:|---:|
| Octane 2 | 7,342 | 7,336 (1.00x) | see below | |
| Richards | 6,121 | 6,601 (1.08x) | 7,844 | 9,373 (1.19x) |
| PdfJS | 5,022 | 5,439 (1.08x) | 6,174 | 5,439 (0.88x) |
| Box2D | 14,055 | 12,396 (0.88x) | 18,020 | 15,638 (0.87x) |
| hash-map (ms) | 1,801 | 1,789 (1.01x) | 1,460 | 1,274 (1.15x) |

On the Mac, round 3 of Octane stopped with exit 70 (the engine's thread
panicked) during Mandreel, for both builds alike, so the Octane score there is
missing; that is being looked into (see below). Box2D came out 10 to 17% lower
in "new" in each of the last four ARM runs of different changes, which suggests
the runner or the order rather than these changes; not settled.

## 6. `arguments` passed on without the object

Sampling RayTrace with perf on GitHub's ARM machine (the `profile` input of the
kit's shell-compare workflow) showed more than half its time outside machine
code: making `arguments` objects, freeing them in young collections (17% in the
sweep alone) and copying them. Every `new` of its classes runs
`function () { this.initialize.apply(this, arguments); }`, a common way to pass
a call on in older code and in compiled class code (`_super.apply(this,
arguments)`).

The inliner already knew this shape (`inline::Pass`: `arguments` made, moved
next to `apply`, used for nothing else, parameters unchanged until the call)
and left the object out when such a function was done in place of a call. Now
the function's own machine code leaves it out too. At the call, `pass_args`
checks that it is really `Function.prototype.apply` and a function of the
program's, and calls it with the arguments from where they are (the
parameters and the extra ones). Anything else (apply replaced, a native or
a class as target, no room), and the object is made then and the call done as
before; so also when machine code leaves for the interpreter between the two
(`Vm::left`).

Test: programs/pass-arguments.js (apply replaced sees a real Arguments object,
native and class targets, 300 arguments, a getter that changes the target
partway; same as Node). test262 unchanged (97,483).

GitHub, against the commit before, three rounds, middle value:

| | ARM before | ARM after | Mac before | Mac after |
|---|---:|---:|---:|---:|
| Octane 2 | 7,539 | 7,649 (1.01x) | 10,626 | 10,982 (1.03x) |
| RayTrace | 9,553 | 12,062 (1.26x) | 16,428 | 22,274 (1.36x) |
| PdfJS | 5,720 | 5,927 (1.04x) | 7,766 | 8,737 (1.13x) |
| Typescript | 22,757 | 21,893 (0.96x) | 35,826 | 31,267 (0.87x) |

Typescript has two such functions and, counted with the stats build, never
makes the object or leaves there; locally (Intel) it is the same before and
after (four rounds each: 20,051 to 20,743 before, 19,610 to 20,920 after). Its
lower numbers on GitHub are not explained yet.

## 7. A crash after memory was given back (also on main)

Whole Octane runs on GitHub stopped now and then with exit 70 (the engine's
thread panicked), about 22 seconds in, during Mandreel: three times in some
thirty runs, on ARM and Mac, in both builds compared. Mandreel alone never did.
With the panic's message kept (the kit's run.sh now keeps it), it was an
index past the end in `Vm::unpin`: machine code keeps the numbers of the
functions it calls, to know when one is gone; a whole collection can give
back the places behind the last object in use (after PdfJS's many objects are
gone), and a function that was there is then not only free but past the end.
It is looked for with `get` now.

Test: memory.rs `functions_called_from_machine_code_may_be_gone_with_their_places`
(panicked before the fix).

## 8. Arguments passed on without a list in between

`pass_args` (change 6) first gathered the arguments in a new list, then put
them in place. Now they are copied straight from the parameters and the extra
ones to where the function called expects them (the parameters are always
below the registers of the call, which `Pass::find` checks; the copy checks it
again). Test: programs/pass-arguments.js (300 arguments, fewer than the
parameters, none).

GitHub ARM against the commit before: RayTrace 11,952 to 12,641 (1.06x), PdfJS
1.09x, Octane 7,192 to 7,283 (1.01x); nothing below 0.99x.

## Tried and dropped

- A cache of numbers written out as strings (1,024 entries by the number's bits):
  no difference measured locally on a loop of `'k' + (i % 1000)` and
  `String(i % 5000)` (818/578/773 ms against 861/557/552 ms); writing a whole
  number out is already cheap, so it isn't in.
- Keeping a string's count changes inline (`count_up`/`let_go` were marked cold
  after 8-byte values), to win back PdfJS: GitHub ARM run 53181982050 against
  speed-2 gave Octane 10,482 -> 10,475, PdfJS 1.03x, Typescript 0.94x. No
  difference, so it isn't in; why PdfJS is 14-18% slower than on main is still
  open (profile: `Array.prototype.slice` and string joins take a larger share).
- Letting the heap grow to 3 times what is alive (instead of 2) when whole
  collections take over a fifth of the time: Splay alone 1.17x on GitHub ARM, but
  Box2D 0.83x, CodeLoad 0.91x, RegExp 0.92x and Octane 0.99x (run 53188905178);
  locally Splay's peak memory went from 298 to 436 MB. Not in.
- Weighing live objects while marking instead of again when sweeping: Octane
  1.00x, Splay 0.95x on GitHub ARM (run 53191166157). Not in.
- Looking through young objects in the order they are in memory when
  sweeping (so memory is read in order): EarleyBoyer 0.90x, Splay 0.95x on
  GitHub ARM (run 53199815620). Not in.
- Young collections every 8 MB instead of 2 MB: GitHub ARM Octane 1.01x
  (EarleyBoyer 1.11x, RayTrace 1.07x, PdfJS 0.91x; run 53208569246), Mac 0.97x;
  every 4 MB: Splay 0.91x, Box2D 0.92x (run 53211065515). Not in.
- Keeping a whole number that was just made in its scratch register, so that
  using it at once doesn't go through a float and back: the machine code for
  DeltaBlue still had as many such round trips (6 in 95 pieces of code), so
  they come from somewhere else (how states are matched between
  instructions). Not in.

## Where things stand: main (bbff959) against speed-2

The engine alone (`cjs --shell`), Octane 2's own run.js and JetStream 3 files,
three rounds, middle value, shell-compare run 53206404335 (speed-2 at 6cdf668,
change 6). The runners differ from run to run (the same commit scored 6,671 on
one ARM runner and 9,793 on another), so only the ratio within one run counts.

| | GitHub ARM main | ARM speed-2 | GitHub Mac M1 main | Mac speed-2 |
|---|---:|---:|---:|---:|
| Octane 2 | 6,443 | 7,139 (1.11x) | 8,514 | 9,658 (1.13x) |
| Richards | 6,086 | 6,601 (1.08x) | 9,034 | 10,199 (1.13x) |
| DeltaBlue | 4,794 | 5,494 (1.15x) | 8,192 | 9,303 (1.14x) |
| RayTrace | 6,380 | 11,902 (1.87x) | 13,958 | 18,629 (1.33x) |
| EarleyBoyer | 4,027 | 5,480 (1.36x) | 6,551 | 9,265 (1.41x) |
| Splay | 2,678 | 2,999 (1.12x) | 2,428 | 3,516 (1.45x) |
| Box2D | 8,872 | 11,729 (1.32x) | 11,799 | 20,220 (1.71x) |
| Typescript | 18,346 | 19,290 (1.05x) | 23,547 | 29,184 (1.24x) |
| PdfJS | 4,901 | 5,032 (1.03x) | 7,818 | 7,591 (0.97x) |
| MandreelLatency | 8,186 | 7,353 (0.90x) | 9,266 | 9,699 (1.05x) |
| NavierStokes | 21,116 | 21,390 (1.01x) | 19,974 | 18,550 (0.93x) |
| zlib | 8,007 | 7,840 (0.98x) | 9,619 | 8,570 (0.89x) |
| hash-map (ms) | 2,093 | 1,807 (1.16x) | 1,491 | 1,113 (1.34x) |
| doxbee-promise (ms) | 1,210 | 1,346 (0.90x) | 1,008 | 1,110 (0.91x) |
| doxbee-async (ms) | 534 | 514 (1.04x) | 360 | 451 (0.80x) |

The Mac runner is noisy (the same build moves up to 10% per test between runs);
the ARM one within about 1%, except PdfJS and doxbee. The 2x target for Octane
is far off: this is +11 to +13%. What is left, biggest first: machine code
itself (an optimizing tier with register allocation across instructions; values
typed as whole numbers still go through floats), the collector (young objects
are swept one by one: RayTrace, EarleyBoyer, doxbee), calls that pass their
arguments on still go through the engine (RayTrace 7% on ARM), strings (PdfJS)
and compile time for big functions (RegExp).
