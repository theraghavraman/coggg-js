# CoGgg JS

A JavaScript engine written from scratch, in Rust, with **no dependencies**,
and with **its own compiler to machine code** for Intel, AMD and ARM
processors, Apple's among them. It is the engine inside the
[CoGgg browser](https://github.com/theraghavraman/coggg), and it works on its
own.

- **Today's JavaScript.** Of the official suite (test262) version 0.5.0 passes 97,483
  of the 98,606 runs it tries, 98.86 %: all but one of those about the language itself.
  [CONFORMANCE.md](CONFORMANCE.md) has the parts, the suite's commit and what is left out.
- **`Intl` for 449 languages and regions, and `Temporal`**, new in 0.5. Nearly all of
  what fails is here; more than half of it wants the Chinese and the Korean calendar.
- **WebAssembly**, including garbage-collected types, exceptions, SIMD, tail
  calls and 64-bit memories. All 64,136 official checks that it runs pass.
- **TypeScript files run as they are**, without a build step.
- **What runs often becomes machine code** while it runs, on Linux, macOS and
  Windows: JavaScript, regular expressions and WebAssembly.
- **Several worlds in one memory.** Pages in frames each have their own
  `Array`, `Object` and so on, and still use each other's objects directly,
  as the language says (`Vm::new_realm`).
- **Made for hostile code.** Time, memory and depth have limits that a program
  can't get around, in machine code too. All `unsafe` code is in two places,
  the machine code compiler and the allocator; built without them
  (`--no-default-features`), there is none, and Rust's compiler sees to it.

## Try it

    cargo build --release
    ./target/release/cjs                      # ask for lines and run each
    ./target/release/cjs program.js           # also .mjs, .ts, .mts
    ./target/release/cjs program.wasm         # WASI programs: Rust, Go, C, C++ …
    ./target/release/cjs module.wasm fib 20   # one exported function
    ./target/release/cjs --no-jit program.js  # without machine code

In a program of your own (see `examples/embed.rs`), with this in its
`Cargo.toml`:

```toml
coggg-js = { git = "https://github.com/theraghavraman/coggg-js", tag = "v0.5.0" }
```

```rust
let mut vm = coggg_js::vm::Vm::new();
vm.limits.until = Some(Instant::now() + Duration::from_secs(2));
let v = vm.run_script("[1, 2, 3].map(x => x * 2).join()", "hello.js")?;
println!("{}", vm.inspect(&v));   // '2,4,6'
```

## What runs on it

Tried with real programs, not only with test suites:

| | |
|---|---|
| Frameworks, in the browser | React 19, Vue 3.5, Svelte 5, Solid 2, Angular 22, Preact, Lit, Alpine, htmx, Stimulus, Mithril, petite-vue; sites made with Next.js 16, Nuxt, SvelteKit and Astro |
| Rust 1.97, Go 1.27, C++ | compiled to WebAssembly, run with `cjs` |
| Python 3.14 (Pyodide) | in the browser; it needs about 20 seconds to start |
| MoonBit | its own compiler, 5 MB of JavaScript, runs on the engine; so do the programs it makes |
| TypeScript | types, enums, namespaces, parameter properties; not decorators, JSX or CommonJS (`import x = require()`) |

Rattle, Anthropic's language with proofs, has not been tried: its compiler
makes programs for x86-64 Linux, and the unofficial way from there to
WebAssembly was not run here.

## How fast

Octane scores, higher is better, all measured on the same two-core cloud
machine; runs vary by some 15 %:

| | CoGgg JS 0.3 | only interpreted | version 0.1 | QuickJS-ng | Boa 0.22 | V8 12.4 (Node 22) |
|---|--:|--:|--:|--:|--:|--:|
| Richards | 8600 | 1085 | 1156 | 932 | 253 | 49,197 |
| DeltaBlue | 5851 | 1262 | 1220 | 945 | 232 | 105,200 |
| Crypto | 11,266 | 1721 | 1737 | 1322 | 260 | 51,186 |
| RayTrace | 4241 | 1679 | 1176 | 1937 | 401 | 81,621 |
| EarleyBoyer | 5417 | 3783 | 1770 | 2450 | 442 | 76,153 |
| RegExp | 893 | 933 | 549 | 431 | 60 | 10,567 |
| Splay | 1864 | 2035 | 1027 | 3366 | 584 | 9,699 |
| NavierStokes | 22,319 | 2330 | 2627 | 2466 | 623 | 55,391 |
| Typescript | 14,299 | 11,598 | 10,298 | 12,077 | – | 69,184 |

So: programs that mostly calculate run at a fifth to two fifths of Chrome's
speed, those made of many small functions and objects at a twentieth to a
sixth. Chrome's engine has had many more years of work.

Version 0.5 puts small functions inside others, as Chrome's engine does. Measured on a
third machine, one after the other, the better of two runs:

| Octane | 0.4 | 0.5 | V8 12.4 (Node 22) | times slower |
|---|--:|--:|--:|--:|
| Richards | 5,765 | 7,300 | 31,648 | 4.3 |
| DeltaBlue | 3,709 | 4,595 | 73,960 | 16.1 |
| Crypto | 7,119 | 7,161 | 35,257 | 4.9 |
| RayTrace | 1,778 | 6,988 | 37,480 | 5.4 |
| EarleyBoyer | 2,638 | 3,381 | 41,524 | 12.3 |
| RegExp | 970 | 952 | 6,391 | 6.7 |
| Splay | 2,225 | 1,850 | 8,676 | 4.7 |
| NavierStokes | 14,000 | 15,434 | 30,213 | 2.0 |
| Box2D | 9,208 | 10,180 | 75,365 | 7.4 |
| Gameboy | 8,889 | 14,645 | 66,944 | 4.6 |
| Typescript | 10,630 | 17,303 | 57,747 | 3.3 |
| Mandreel | 1,205 | 3,866 | 17,550 | 4.5 |

On average (geometric, with the two latency scores) 0.5 is 5.1 times slower than V8,
0.4 was 7.3 times. Splay is a sixth slower than with 0.4: it keeps
changing a large old tree, which collecting new objects apart doesn't suit.

Version 0.4 is quicker at three things. Measured on another, slower machine,
with 0.3 and 0.4 beside each other:

| Octane | 0.3 | 0.4 |
|---|--:|--:|
| RegExp | 636 | 1149 |
| EarleyBoyer | 3573 | 4642 |
| RayTrace | 2779 | 3221 |
| Splay | 2222 | 2581 |
| DeltaBlue | 4251 | 4868 |

| Making objects, billionths of a second | 0.3 | 0.4 |
|---|--:|--:|
| `new Point(x, y)` | 53 | 18 |
| `new Derived(a, b)`, with `super(a)` | 259 | 53 |
| `{x, y}` | 44 | 14 |
| `[]` | 35 | 15 |
| `{...o, z}` | 238 | 72 |
| `[a, b] = [b, a]` | 283 | 63 |
| one element in `map(x => ({v: x}))` | 321 | 133 |

| WebAssembly, thousandths of a second | 0.3 | 0.4 | Node 22 |
|---|--:|--:|--:|
| multiplying matrices | 1411 | 176 | 51 |
| SHA-256 | 991 | 61 | 147 |
| sorting | 598 | 135 | 107 |
| Mandelbrot | 117 | 13 | 17 |
| calls through a table | 621 | 116 | 71 |

(The kernels are in `tests/programs/kernels.c`. Node starts with its quick
compiler and changes to the better one while they run.)

What a single step took in version 0.3, in billionths of a second:

| | machine code | interpreted | Node 22 |
|---|--:|--:|--:|
| `a[i]` | 1.2 | 15 | 0.9 |
| `const {a, b} = q` | 3.0 | 54 | 0.6 |
| calling a function | 4.9 | 23 | 0.7 |
| a getter | 38 | 100 | 0.6 |
| `new Point(x, y)` | 40 | 54 | 3.0 |
| one element in `forEach` | 70 | 101 | 2.0 |

## What it doesn't have

- Machine code of its own for WebAssembly's vectors: each instruction on them
  is a call of the engine.
- In TypeScript: decorators, JSX, CommonJS forms.
- Real threads that share memory: `SharedArrayBuffer` and `Atomics` work, but
  only within one engine. The browser's workers each have an engine of their
  own and send each other messages.

## Tests

They run on Linux, macOS and Windows after every change, and on Linux with
Rust 1.85, the oldest version the engine is made for.

    cargo test --release
    # the official suites, at the commits in tests/suites/versions.txt
    cargo install wasm-tools --locked --version 1.264.0
    scripts/conformance.py
    # one of them, or a part of it, from a copy of your own
    cargo run --release --bin test262 -- PATH/TO/test262 built-ins/Map
    cargo run --release --bin wasmspec -- FOLDER      # made by wasm-tools json-from-wast

The suites run after every change too, and nothing may fail that isn't in
`tests/suites/known-failures.txt`. The numbers of a release are in
[CONFORMANCE.md](CONFORMANCE.md).

`--collect-every BYTES` makes `test262` run the garbage collector all the
time, which finds values that something forgot to keep; with
`--profile checked` all of Rust's own checks are on as well.

Machine code is tested by making it at once instead of after a while
(`--features eager`): with 0.4 the whole suite passed that way too, on x86-64
and, in an emulator, on ARM. `tests/programs/random.js` writes random programs that
are mean to a compiler that guesses, and `random-regexps.js` tries random
regular expressions; what they print is compared with and without machine
code, and with Node.

The one about the language that fails, `assign-to-global-undefined.js` in strict
mode, wants an error for a variable that disappears between two halves of one
assignment. Version 0.4 passed 82,499 of 82,500 runs, but the tests about `Temporal`
(4,638) and the folder about `Intl` (3,436) were left out then, so the two numbers
can't be compared. Still left out are 1,269 files: some that need several threads,
tail calls (which Chrome and Firefox don't have either) and proposals that aren't in
the language yet; the list is at the top of `src/bin/test262.rs`.

## Releases

1. Put the new version in `Cargo.toml` and write `CHANGELOG.md`. Run
   `scripts/conformance.py --update`, which writes `CONFORMANCE.md`.
2. Push to `main` and wait for the Test workflow: its last job, **release check**,
   passes only when every system did, macOS among them.
3. Push the tag, `v` and the version. The workflow runs once more for the tag and
   checks that it matches. CoGgg may only be released with an engine whose commit
   has passed on every system.

GitHub sometimes finds no Mac for a job and cancels it after a quarter of an hour.
The workflow "Retry macOS" then asks again, up to four times; after that, "Re-run
failed jobs" on the run's page does the same by hand.

How it works inside is in [DESIGN.md](DESIGN.md).

## Licence

MIT or Apache-2.0, whichever you like. `src/unicode.bin` is made from the
Unicode Character Database, and `locales.bin`, `order.bin` and `breaks.bin` in
`src/intl/` from it and from the Common Locale Data Repository (CLDR), all under the
[Unicode licence](LICENSE-UNICODE). `zones.bin` is made from the time zone
database, which is in the public domain.
