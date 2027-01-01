//! CoGgg JS: a JavaScript engine written from scratch.
//!
//! There is no unsafe code in it, except in [`jit`], which makes machine code,
//! and in the few lines of `value.rs` and `string.rs` that keep a counted
//! string, big integer or getter in a value's 8 bytes; without the feature
//! `jit`, those lines are all.
#![deny(unsafe_code)]
// `!(a < b)` is not `a >= b` in a language with NaN, and `from_…` names
// what a value or a piece of text begins as.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::wrong_self_convention)]

#[cfg(feature = "jit")]
#[allow(unsafe_code)]
pub mod alloc;
pub mod ast;
pub mod bigint;
mod builtins;
pub mod cli;
pub mod code;
mod comp_expr;
pub mod compiler;
pub mod conv;
pub mod date;
pub mod heap;
mod inflate;
#[cfg(all(
    feature = "jit",
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(unix, all(windows, target_arch = "x86_64")),
))]
#[allow(unsafe_code)]
pub mod jit;
#[cfg(not(all(
    feature = "jit",
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(unix, all(windows, target_arch = "x86_64")),
)))]
#[path = "nojit.rs"]
pub mod jit;
pub mod lexer;
pub mod modules;
pub mod names;
pub mod object;
pub mod ops;
mod parse_expr;
mod parse_ts;
pub mod parser;
pub mod realm;
pub mod regexp;
pub mod resolve;
mod run;
pub mod slots;
#[cfg(feature = "stats")]
pub use run::stats;
pub mod stack;
pub mod string;
pub mod unicode;
pub mod value;
pub mod vm;
pub mod wasm;

pub use builtins::set_locale;
