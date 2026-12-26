//! Kinyras: a small language that runs straight as machine code, for editing heavy computations without waiting for a build.
//!
//! `syntax` reads the text, `check` resolves names and types and makes `tir`, `jit` turns it into machine code,
//! and `rust_out` into Rust source. `rt` is what machine code calls while it runs.
//! `key` tells whether code is unchanged, `memo` reruns only as far as values really change, and `store` keeps the records.
pub mod check;
pub mod data;
pub mod jit;
pub mod key;
pub mod memo;
pub mod rt;
pub mod run;
pub mod rust_out;
pub mod store;
pub mod syntax;
pub mod tir;

use syntax::Pos;

/// One mistake: place, code, what, why, how to fix it.
#[derive(Clone, Debug)]
pub struct Fail {
    pub pos: Pos,
    pub code: &'static str,
    pub what: String,
    pub why: String,
    pub fix: String,
}

impl Fail {
    pub fn new(pos: Pos, code: &'static str, what: impl Into<String>, why: impl Into<String>, fix: impl Into<String>) -> Fail {
        Fail { pos, code, what: what.into(), why: why.into(), fix: fix.into() }
    }
}
