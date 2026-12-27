//! Kinyras: a small language that runs straight as machine code, for editing heavy computations without waiting for a build.
//!
//! `syntax` reads the text, `traits` writes traits as choices, `check` resolves names and types and makes `tir`, `jit` turns it into machine code,
//! `rust_out` into Rust source (`lean` finds the copies it can leave out, `plain` makes it pleasant to read) and `slang_out` into shader source. `rt` is what machine code calls while it runs.
//! `wasm` takes the place of the machine code when Kinyras runs in a web page, and `page` of what `files` cannot ask there.
//! `slow` finds where the time goes.
//! `key` tells whether code is unchanged, `memo` reruns only as far as values really change, and `store` keeps the records.
pub mod check;
pub mod data;
pub mod files;
#[cfg(target_family = "wasm")]
mod page;
pub mod jit;
pub mod live;
pub mod key;
pub mod lean;
pub mod lend;
pub mod memo;
pub mod par;
pub mod plain;
pub mod plug;
pub mod rt;
pub mod run;
pub mod rust_out;
pub mod serial;
pub mod slang_out;
pub mod slow;
pub mod store;
pub mod syntax;
pub mod text;
pub mod tir;
pub mod traits;
#[cfg(target_family = "wasm")]
pub mod wasm;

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
