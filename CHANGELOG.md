# Changelog

## 0.6.0

- **Fixed: crashes in machine code.** A function that begins with a `do … while` loop
  read a stray address. A web page could cause that, so programs with 0.5 should update.
- **WebAssembly's vectors, objects and arrays are machine code** too, and so are `memory.copy`,
  `call_ref` and `return_call`. Its memory is collected in small steps.
- **Longer functions become machine code**, and those with long loops sooner. On ARM
  machine code may be longer than 1 MB.
- Private fields and methods are up to three times as fast. `DataView`, generators,
  `codePointAt`, calls of built-in functions and regular expressions that are only a text cost less.
- **Memory goes back**: modules, shapes and machine code go with their realm, large
  functions that nobody calls are kept as text, and the text of programs counts when it is decided
  whether to collect.
- **Threads that end leave their memory to others.** After 1,200 workers a page took 4.4 GB, now 0.4 GB. Making
  a worker takes up to a third longer for it.
- `limits.more`: a host may give a program more time when its time is up.
- Long searches, `trim`, `slice` and the like of huge texts and arrays heed the
  time limit. Comparing huge texts and writing out huge whole numbers don't yet.
- A program's own `exec` and getters of regular expressions are seen after the usual ones
  were used.
- `cjs --shell` has what tests for engines' shells use.
- **Fixed: built with Rust 1.85, programs could end with an illegal instruction** once
  machine code put small functions inside others.

## 0.5.0

- **`Intl`, for 449 languages and regions**, with the data of Unicode's CLDR
  48.2: numbers, money, units and percentages; dates, times and spans, in the
  calendars and time zones of the world; lists, plurals, relative times, names of
  languages, countries and currencies; comparing and sorting; and where letters,
  words and sentences end. `toLocaleString`, `localeCompare`,
  `toLocaleUpperCase` and the like follow it. Hindi was checked first.
- **`Temporal`**, all of it: plain dates and times, moments, time zones and spans.
- **Small functions are done in place** instead of being called, up to six deep,
  also through `call`, `apply` and passed-on `arguments`.
- **Objects that were just made are collected apart** from those that have been
  there for long, so that most collections look only at a few.
- In Octane the engine is 1.4 times as fast as 0.4 on average, RayTrace four
  times, Mandreel three times. Splay is a sixth slower.
- When a function's guesses prove wrong, code made before no longer misleads
  what is made after it; calls with too many arguments, properties read from texts
  and objects alike, and properties written to many kinds of objects stay in
  machine code.
- `coggg_js::set_locale` says which language is meant when a program names none.
- The library is about 3 MB larger, nearly all of it the data for languages. It is
  unpacked when a program asks for it; the first use takes about 30 ms.

## 0.4.0

- **WebAssembly is compiled to machine code.** Programs that calculate run
  five to sixteen times as fast as before: SHA-256, sorting, matrices, and a
  Rust program that sorts, hashes and formats. Vectors and garbage-collected
  objects are still done by the engine, called from machine code.
- **So are regular expressions**, once they are used often. Searching is up to
  four times as fast; Octane's RegExp nearly twice.
- **Objects are made in machine code.** `new Point(x, y)`, `{x, y}` and `[]`
  take a third to a half of the time, `new` of a class that extends another a
  fifth, `{...o}`, `[a, b] = [b, a]` and linked lists a fourth, and `map`
  less than half.
- A program that had many objects once isn't slowed down by the places they
  left: free places are used from the front, and the rest is given back.
- `Heap::live` is a function now, and `regexp::Program::exec` is told whether
  machine code may be used.

## 0.3.2

- **Starts on macOS.** Every program with the engine's allocator, `cjs` among
  them, ended there before `main`: the allocator took a `std::sync::Mutex`,
  which on macOS allocates memory when it is first locked. It has a small lock
  of its own now, and a test that uses the allocator for a whole program.
- The tests run on Linux (Intel and ARM), macOS and Windows after every change.

## 0.3.1

- Cognet JS is now CoGgg JS, and the crate is `coggg-js`.
