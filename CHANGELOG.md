# Changelog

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
