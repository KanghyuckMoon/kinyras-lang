# Help wanted

Work that is ready to be picked up. Say in an issue that you are on it, so that two people do not do the same.

## No Rust needed

- **Write a program in Kinyras** and tell us where you got stuck. Things we have not tried: audio, statistics, physics with
  contacts, image filters, path finding, puzzles.
- **Read the manual as a newcomer.** What did you have to read twice in [docs/LANGUAGE.md](docs/LANGUAGE.md)?
- **Run it on macOS.** Nobody has. Does `cargo test --release` pass on Apple silicon?
- **Open the [playground](https://moonswork.stream/play/) on a phone, in Safari or in Firefox** and say what breaks. It was only tried in
  Chromium.
- **Run `examples/compare.sh`** on your machine and post the table with the processor's name, above all where Kinyras loses.

## An afternoon or a weekend

- **Colours in an editor**: a TextMate or tree-sitter grammar for `.kin`. The syntax is close to Rust's.
- **`kin check --watch`**: run the checks again whenever a file is saved. [examples/picture.rs](examples/picture.rs) shows how.
- **`plain`: `match` for choices.** Exported choices are read with small accessor functions. A real `match` would read better
  (`src/rust_out.rs`, `src/plain.rs`).
- **`plain`: closures.** `|x| ..` is written out at every use. When all uses have the same types it could be a closure or a function.
- **`plain`: indexes.** Turn `for i in 0..n` with `i as usize` in every line into `usize` where nothing can go below zero.
- **Short strings in exported Rust.** Code that builds many of them can take up to about 3.5 times as long as Rust written by hand.
  Which copies could be left out (`src/rust_out.rs`, `src/lean.rs`)?
- **More maths for `f64`**: `powi signum fract rem_euclid` exist for `f32` only.
- **Error messages**: find a mistake whose message sends you the wrong way, and fix the message.

## Longer

- **Faster machine code.** Kinyras uses Cranelift, which starts fast and optimises little. Bounds checks that can be proven
  away, and several numbers at a time (SIMD) for simple loops, are the two places to look. `kin slow` helps to find work that matters.
- **Steps inside a long loop.** Today an edit inside one long loop computes all of it again. What could be kept from round to round?
- **Whole GPU passes.** Formulas go to Slang; buffers, textures and dispatch do not. How should they look in the language?
- **A language server**: errors while typing, the type under the cursor, and jumping to a value.
- **A debugger that fits**: since every step's input is kept, one could step back in time. Nobody has tried.

## Questions we have no answer to

- Should there be modules, or are files and long names enough?
- Copies everywhere are easy to reason about. Where does it cost too much?
- What would make you trust skipped results? The cases we thought of are in `tests/skip.rs`. A test that
  changes programs at random and compares with computing everything is not there yet, and would be welcome.
