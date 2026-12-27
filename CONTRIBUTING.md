# Contributing

Thank you for looking. Kinyras is young and looked after in spare time, so an answer can take a while.

## Telling us something

Open an issue. The best reports hold the whole `.kin` text (as short as you can make it), what you ran, what you got and what you
expected. "I tried to write X and gave up at Y" is a good report too.

A wrong answer is the worst bug there is. If `kin check` differs from the exported Rust, or a run with kept results differs
from one with `KIN_STORE=off`, please say so in the title.

## Changing something

Small fixes: open a pull request straight away. For new words in the language, a new dependency or more than about 300 lines,
open an issue first, so that nobody works in vain.

1. `cargo build --release && cargo test --release` must pass. It takes a few minutes the first time.
   One file of tests alone: `cargo test --release --test export`. Lines that say `panicked` in a run that passes come from tests of
   failures. There is no formatter to run: keep the style of the lines around yours.
2. Add a test that fails without your change. Language tests are `.kin` files in `tests/ok`; every example in
   `docs/LANGUAGE.md` marked `kin` is run too.
3. What the machine code computes, `kin rust` and `kin rust .. -- plain` must compute too, **to the bit**. If you add something to
   `jit.rs`, add it to `rust_out.rs` and `key.rs`, and give `slang_out.rs` either the same or a clear error.
4. An error message says what, why and how to fix it.
5. If you claim that something is faster, say how you measured it, on what, and what got slower.

## How a change gets in

Work happens in a separate development repository, and this one receives a copy of it from time to time. So an accepted pull
request is not merged with the button. It is carried over, tested, and comes back here with the next copy, in a commit that names you
as co-author. Then the pull request is closed with a link to that commit. If you want a different name or address in the commit, say so.

## AI

Most of Kinyras was written with an AI, and yours may be too. You answer for it all the same: run it, read it, and
say in the pull request what you checked yourself. Pull requests that nobody has run are closed.

## Licence

By sending a change you agree that it is published under the [MIT licence](LICENSE) of this project, and you confirm that you may
give it. Name the source and licence of anything you did not write yourself.
