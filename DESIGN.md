# How CoGgg JS works

For those who want to work on it. Sizes and names are of version 0.4.

## The way of a program

    text ─ lexer ─ parser ─► tree ─ resolve ─ compiler ─► code ─ run ─► values

1. **Lexer** (`lexer.rs`) and **parser** (`parser.rs`, `parse_expr.rs`,
   `parse_ts.rs`) make a tree (`ast.rs`). Early errors are found here. For
   TypeScript the same parser reads types and forgets them; enums, namespaces
   and parameter properties become ordinary tree.
2. **Resolve** (`resolve.rs`) decides for each variable whether a register
   will do, or whether a function inside uses it, so that it must be in
   memory. A direct `eval` or `with` puts all variables it can see in memory.
3. The **compiler** (`compiler.rs` for statements, `comp_expr.rs` for
   expressions, patterns and classes) makes code for a register machine.
   Functions are compiled when they are first called; until then only their
   tree is kept.
4. **Run** (`run.rs`) is one loop over the instructions (`code.rs`).

## Code

An instruction is 8 bytes. It names up to four registers, one byte each, or
fewer and a number. There are some 190; many exist because two steps often
come together (`a < b` and a jump, `x + 1`, `this.name(…)`).

Registers are 250 at most. Two things keep functions of any size within that:
variables that find no register go to memory, and a deeply nested expression
puts what it has so far aside in a list (`Stash`, `Unstash`) and goes on with
the same registers. `Comp::ground` says from where on that is safe: above the
variables and above whatever an exception handler would need.

## Values and objects

`Value` is one 64-bit word (`value.rs`). A number is stored as its own bits;
everything else is a NaN whose top 16 bits say what it is: undefined, null,
booleans, objects, symbols, environments, strings, big integers and accessor
pairs. Objects are a number: their place in one large array, the heap
(`heap.rs`). Strings and big integers are shared by counting, and their value
holds the pointer in the low 48 bits. Code reads a value through `get()`,
which gives an ordinary enum (`V`) to match on. The only `unsafe` outside
machine code is there and in `string.rs` (counting those pointers up and
down); a stale object number can lead to the wrong object, never to memory
that isn't an object. Machine code checks a kind with one comparison of the
high half of the word and moves a value in one instruction.

- **Shapes.** Objects with the same properties made in the same order share a
  shape: the list of names and where each is. An instruction that reads a
  property remembers the last shape it saw and the place, and then needs one
  comparison (`Ic` in `code.rs`).
- **Properties** are kept in order of the shape: the first four inside the
  object itself, the others in a list of their own (`slots.rs`).
- **Arrays** keep their elements in a `Vec<Value>`; holes are a value of their
  own that no program can see.
- **Strings** are 8 or 16 bits a character, whichever is enough. Joining two
  long ones only notes the two halves; they are put together when a character
  is wanted.

## Memory

A mark-and-sweep collector. It starts when what was allocated since the last
time is about as much as was alive then, but not before 8 MB. The roots are
the registers of all running functions, globals, jobs that wait, and
`vm.temps`.

**Most collections are small.** An object that is alive when a collection ends
is *old*, and stays marked. The next one looks only at the objects made since,
from the roots and from the old objects that were written to in between; the
others can't lead to a new one. What dies old is found by a whole collection,
which comes when the old ones have grown by about as much as there were.
So whatever writes a value into an object must go through the functions in
`heap.rs`, which put an old object on the list of the changed; machine code
does it, too. A place that forgets it shows up with `--collect-every` and with the
random programs.

Small pieces come from `alloc.rs` if the program that uses the engine says so
(`cjs` does): lists of free pieces, one for each size and thread. Nothing in
that file may allocate, not even `std::sync::Mutex`, which does on macOS.

**The rule for functions written in Rust:** an object you hold in a Rust
variable while you allocate or call anything must be reachable, so give it to
`vm.keep(&value)` or `vm.guard(id)`; what `alloc` and `call` return is kept
already. All of it is let go when your function returns. Forgetting it shows
up at once with `test262 --collect-every 150`, which collects after every 150
bytes.

Generators and async functions keep a copy of their registers while they wait.

An object nobody uses stays on the heap's list, empty but for a little room for
properties or elements, and its number goes to `Heap::free` or
`Heap::free_arrays`; scopes do the same with `env_free`. Making an object is
taking the last number off such a list. The lowest numbers are taken first, so
that objects stay together, and when much more is free than used the end of the
list is given back.

## Several worlds: realms

A page and the frames in it may use each other's objects, but each has its
own `Array`, its own `Object.prototype` and its own global variables. So one
`Vm` can hold several *realms* (`realm.rs`): `new_realm()` makes one,
`in_realm(r, f)` runs something in it. They share the heap, the shapes and
the names; what differs is in `World`, which is swapped when a function of
another realm is called. A function knows its realm (`Code.realm`,
`Native.realm`), and so does every prototype object that belongs to one, so
that `new other.Array()` makes an array of the other world. `let_go(r)` ends a
realm: it stays alive only as long as one of its functions is still held.

Machine code calls a function directly only if it is of the realm it was made
for.

## Reading once, running many times

Every page needs the browser's own scripts first. `read_script` reads them
once, `run_read` runs what was read in any engine of the same thread that was
begun with the same names (`Vm::with_atoms`).

## Machine code

`jit/` makes it, for functions that were called or went round a loop some
hundred times.

    code ─ flow.rs (what is still wanted where) ─ comp.rs ─ x64.rs or a64.rs ─► mem.rs

**It is the interpreter's equal, not its successor.** A function's registers
stay at their places on the engine's stack, and its `Frame` on the list of
frames. So machine code can stop at any instruction and the interpreter goes
on with it; a loop that runs already can go over to machine code; errors,
generators and the collector don't know the difference. Calling a function
from machine code is a new frame and a jump, never a call of the processor's,
so that the depth of a program is no matter of the real stack.

**It guesses.** `comp.rs` goes through a function noting, for each register,
what kind of value it has and where (`Rs`), again and again until what it
takes for true at the head of each loop holds on every way there. Numbers in
busy loops get a *home* in the processor. What can't be known is guessed: from
what the caches in `Code` have seen, and from the values that the registers
and the properties behind them have at that moment (`foresee`). The code
checks each guess, and if one is wrong it *leaves*: `Vm::left` notes what was
wrong, and after a dozen times the function is made anew without that guess.
What was learned is kept in `Learned::hints`, some bits for each instruction.

**Small functions are done in place** (`inline.rs`). Before a function is
compiled, the instructions of the small functions it calls are written into its
own list in the places of the calls. A called function's registers lie right
behind its arguments anyway, so there they are registers with higher numbers, and
every value is where a real call would have put it. Only the `Frame` is missing. It
is made when someone needs it: when the interpreter has to go on inside, and around
instructions that may call or throw. Up to six deep; `call`, `apply` and functions
that only pass their `arguments` on are seen through.

**Many kinds of objects at one place.** What an instruction has seen, up to a
few shapes, is compared in turn; for more there is a small table for all of them,
by shape and name.

**Ways out of it**, from cheap to dear: `light`, for what needs the engine but
can't call anything of the program's (a new object, joining strings): the
homes stay as they are. `heavy`: do the instruction the interpreter's way;
everything goes to the stack and is fetched again after. `leave`: the
interpreter goes on.

**Rules.**

- A guess may be wrong, a fact may not. `Rs` holds facts. If you add one, ask
  what `heavy`, `light`, `meet` and `convert` do to it.
- Nothing may be changed before the last `leave` of an instruction, as the
  interpreter does the whole instruction again.
- `clean` says that what is on the stack isn't counted. Letting go of a value
  without writing another one over it would let go of it twice.
- Objects that machine code knows by number must stay or be noticed when they
  go: `pins`.
- Where things are in memory is looked up at the start (`layout.rs`), and if
  something isn't as expected there is no machine code.

**Making objects** needs no call in the usual case: `Comp::take` takes a free
one from the heap's list, `construct` does all that `new` and `super()` do when
the constructor is known, and `Rs::room` remembers that a new object has room,
so that its properties are only written down.

Memory for code can be written or run, never both at once. On macOS a signed
program needs the entitlement `com.apple.security.cs.allow-jit`; without it,
or where a system forbids it, everything is interpreted.

## Limits

`vm.limits` has a time (and `more`, which is asked when that is up), a size for
the heap, a counter of the memory of the whole program that a host can lend, a
depth for calls, and extra time for WebAssembly. The interpreter and machine code look at them after a few
thousand jumps and calls, and built-in functions with loops call `vm.tick`. A stop is
`Halt::Stop`. It isn't an exception: no `catch` and no `finally` runs.

Rust code that calls itself (the parser, `JSON.stringify`, regular
expressions, comparing types) asks `stack::low()` how much room is left on the
real stack and fails with an error that programs can catch.

## Regular expressions

`regexp.rs` compiles an expression to its own small code and searches with
backtracking and a stack in the heap. It counts its steps, so that an endless
search is stopped like an endless loop. A look at the first characters a match
can begin with skips most places.

What is used often, or on long text, is compiled further by `jit/re.rs`, once
for text of 8 bits a character and once for 16. It goes back over its choices
just the same, but each entry of its list ends with the address of the code
that deals with it. It knows a few things more: a run whose characters can't
begin what follows leaves no choices, and fixed text is compared four bytes at a
time. What it can't do stays with the matcher: the `u` and `v` flags on text of
16 bits, runs in a look behind, references without regard to case.

## Languages and dates

`Intl` and `Temporal` are written in JavaScript, in `src/intl/`. They are read when
a program first asks for them; until then there are only their names
(`surface.txt`), so that a program that needs neither pays nothing. `builtins/intl.rs` holds the state of their objects, asks the
library, and gives it the data:

| | |
|---|---|
| `locales.bin` | how each language writes numbers, dates, lists, names: CLDR, packed, each language only where it differs from its parent |
| `order.bin` | the order of letters: CLDR's root and what languages change in it |
| `breaks.bin` | where letters, words and sentences end: Unicode 17 |
| `zones.bin` | time zones since 1900 and their rules: tzdata 2026f |

`tools/locales/` makes them again from the published packages. Sorting in English and
other languages without letters of their own has a quick way in Rust
(`compare_plain`).

**How it was checked.** Random calls were given to this engine and to Node 22: numbers
are the same in 98%, dates in 96% or more, lists, plurals and relative times always,
sorted lists in all but 2 of 12,500. Node's data
is of another version. `Temporal` gave the same as a polyfill for it in over 99% of
25,000 calls; most of the rest follow a newer rule. The official tests for `Intl` and `Temporal` haven't been run yet.

## Modules

`modules.rs` follows the language's own algorithm, with cycles and top-level
`await`. Where files come from is the host's business (`Host::load_module`),
and a host may say `Later` and bring the text when it has it.

## WebAssembly

`wasm/module.rs` reads a module and `wasm/compile.rs` checks each function and
translates it in the same pass to instructions for registers: a value on
WebAssembly's stack has a register it belongs to, but constants and variables
stay where they are until something needs them there, which saves most of the
moving about. `wasm/run.rs` runs the result.

- A memory is the `Vec` of its `ArrayBuffer`. While a function runs, it is lent
  to the loop, so that a load is one bounds check and one read.
- Registers are 64 bits; a reference is an object's number with a mark on it.
  The collector looks at all registers and takes anything that looks like a
  reference for one.
- Types that are the same in shape are one type (`types.rs`), as the garbage
  collection proposal says, so that a cast is a comparison of two numbers and
  a short list.

Functions that are called often, or have loops that go on, are compiled from
those instructions to machine code by `jit/wa.rs`. The registers a function
uses most have a home in the processor. Each instruction is done in one of
three ways (`uses` says which): *here*, by *aid* of a function of the engine
that works on the registers in memory (vectors, objects), or by *leaving*: the
interpreter does this one instruction and hands over again. So the interpreter
stays the only place that knows how imports, exceptions, growing a memory and
the like work, and the two can take turns at every instruction. `liveness`
knows which homes are still wanted, so that only those go to memory before a
call or when leaving. A frame on the interpreter's own list has the address to
come back to (`Frame::back`).

`wasi.js` has as much of WASI preview 1 as programs need that print, read
their input, look at the clock and end; there are no files.

## Finding out what is slow

With `--features stats`, `cjs` tells more if these are set:

- `CJS_STATS`: what was interpreted, and what machine code had to ask the
  engine for, by line of the program. That is where to look first.
- `CJS_JIT=1`: each function that was made into machine code, and each guess
  that went wrong; `=2` also shows what was found out about each instruction.
- `CJS_ASM=FOLDER`: the machine code itself, for a disassembler.
- `CJS_CODE`: the instructions of each function.

Octane and the like are run with `cjs FILE`.
