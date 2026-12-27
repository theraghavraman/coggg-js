# The official suites

<!-- Written by scripts/conformance.py --update -->

Engine: [**0.5.0**](https://github.com/theraghavraman/coggg-js/tree/v0.5.0), on x86-64 Linux, with machine code. Every number here is from
this version; what fails is listed in
[tests/suites/known-failures.txt](tests/suites/known-failures.txt).

| Suite | Commit | Right | Wrong | Share | Left out |
|---|---|--:|--:|--:|--:|
| [test262](https://github.com/tc39/test262) | [`3bdf15a6e2`](https://github.com/tc39/test262/tree/3bdf15a6e251c469fea90cc613486b84272785a7) | 97,483 | 1,123 | 98.86 % | 1,269 files |
| [WebAssembly](https://github.com/WebAssembly/testsuite) | [`8e2554a536`](https://github.com/WebAssembly/testsuite/tree/8e2554a5363cfc97c12b99604cde12bd04c4e11c) | 64,136 | 0 | 100.00 % | 1,290 checks |

## JavaScript (test262)

A file counts twice when it is to be run in strict mode as well, and once when it is
left out. The 1,123 runs that go wrong are of 562 files.

| Part | Right | Wrong | Share | Files left out |
|---|--:|--:|--:|--:|
| The language (`language`) | 44,082 | 1 | 99.99 % | 558 |
| The library (`built-ins`) | 37,134 | 16 | 99.95 % | 657 |
| `Temporal` (`built-ins/Temporal`) | 9,010 | 246 | 97.34 % | 0 |
| Old habits of the web (annex B) (`annexB`) | 1,283 | 0 | 100.00 % | 35 |
| `Intl` (`intl402`) | 2,526 | 196 | 92.79 % | 4 |
| `Temporal` with `Intl` (`intl402/Temporal`) | 3,448 | 664 | 83.85 % | 15 |

Left out, by the first reason that applies (the list is at the top of
`src/bin/test262.rs`). The folders `test/staging` and `test/harness` aren't run at
all and aren't counted.

| Needs | Files |
|---|--:|
| import-defer | 252 |
| source-phase-imports | 251 |
| Atomics.waitAsync | 101 |
| await-dictionary | 89 |
| iterator-chunking | 82 |
| joint-iteration | 82 |
| immutable-arraybuffer | 72 |
| several threads | 66 |
| ShadowRealm | 64 |
| iterator-includes | 44 |
| IsHTMLDDA | 35 |
| error-stack-accessor | 35 |
| tail-call-optimization | 35 |
| decorators | 24 |
| canonical-tz | 19 |
| Iterator.prototype.join | 18 |

## WebAssembly

The 259 files at the top of the suite, made into binary modules by wasm-tools
1.264.0. Left out:

- 1,290 checks that a module in the text format is refused: the engine reads the
  binary format only. Up to 0.5.0 `wasmspec` counted these as right without trying them.
- The folder `proposals`, which isn't part of the standard yet. It isn't counted.
