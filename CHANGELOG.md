# Changelog

## 0.3.2

- **Starts on macOS.** Every program with the engine's allocator, `cjs` among
  them, ended there before `main`: the allocator took a `std::sync::Mutex`,
  which on macOS allocates memory when it is first locked. It has a small lock
  of its own now, and a test that uses the allocator for a whole program.
- The tests run on Linux (Intel and ARM), macOS and Windows after every change.

## 0.3.1

- Cognet JS is now CoGgg JS, and the crate is `coggg-js`.
