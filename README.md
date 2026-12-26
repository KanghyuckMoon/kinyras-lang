# Kinyras

**A language for developing heavy computations without waiting for the compiler after every edit.**

Rust is fast once it is built. But each time you change a line, you wait for the build, and then for every test to
compute everything again. Kinyras is for that part of the work: you edit, and the checks answer right away.

- **No build step.** Source goes straight to machine code in a few milliseconds.
- **Only what changed is computed again.** Results are kept between runs. After an edit, Kinyras reruns the steps whose
  code or input really changed, and stops as soon as a result comes out the same as before.
- **Export to Rust when you are done.** `kin rust` writes the program as Rust source, so your product does not need Kinyras.

It is an early experiment, good for number-heavy code such as geometry, simulation and procedural generation. It is not
a general-purpose language yet: see [what is missing](#what-is-missing).

## Try it

You need a recent stable [Rust](https://rustup.rs) (1.98 or later). Kinyras has been tested on 64-bit Linux and on Windows 11.

```
git clone https://github.com/KanghyuckMoon/kinyras-lang
cd kinyras-lang
cargo build --release
target/release/kin check examples/terrain.kin
```

The first run computes everything:

```
3 checks, 3 passed. read 0.4 ms, prepare 0.2 ms, check 625.7 ms (of which compiling 5.5 ms, 6 KB)
steps run: 14, skipped as unchanged: 0
```

Now open `examples/terrain.kin`, change the evening sun in the last check from `[1.0, 0.2, 0.1]` to `[1.0, 0.3, 0.1]`,
and run it again. The terrain is not eroded a second time:

```
3 checks, 3 passed. read 0.6 ms, prepare 0.2 ms, check 4.8 ms (of which compiling 2.0 ms, 1 KB)
steps run: 3, skipped as unchanged: 11
```

## What it looks like

```
value Ball { at: v3, speed: v3 = [0.0, 0.0, 0.0], bounces: int = 0, }

value highest(balls: [Ball]) -> f32 { max(0.0, max(for b in balls { b.at.y })) }

check the_highest_ball_wins {
    let balls = [Ball { at: [0.0, 2.0, 0.0] }, Ball { at: [0.0, 5.0, 0.0] }];
    must highest(balls) == 5.0;
}
```

If you know Rust, you can already read it. There are no borrows, lifetimes, modules or imports, and every value is
passed as a copy. A mistake is reported with the place, the reason and a fix:

```
K030 ball.kin:1
  value f(x: f32) -> int { x + 1.0 }
                             ^
  what: expected int, found f32
  why:  types are never converted silently
  fix:  convert with int(x) (drops the fraction)
```

The whole language is described in [docs/LANGUAGE.md](docs/LANGUAGE.md).

## Examples

| | |
|---|---|
| [examples/tour.kin](examples/tour.kin) | the language in one page |
| [examples/terrain.kin](examples/terrain.kin) | a pipeline in stages, to see what is skipped after an edit |
| [examples/host.rs](examples/host.rs) | calling Kinyras from Rust, with a value computed by Rust: `cargo run --release --example host` |
| [examples/compare.sh](examples/compare.sh) | the same edits timed in Kinyras and in Rust |

## Commands

| | |
|---|---|
| `kin check file.kin.. [-- part of a name]` | runs the checks |
| `kin run name file.kin.. [-- JSON ..]` | computes one value and prints it as JSON |
| `kin rust file.kin.. [-- tests json]` | prints the program as Rust. `tests` adds the checks as `#[test]`, `json` adds serde to the shapes |

```
target/release/kin run path examples/tour.kin -- '{"at":[0,2,0]}' 0.1 3
```

Windows shells need the inner quotes escaped: `'{\"at\":[0,2,0]}'` in PowerShell 5.1, `"{\"at\":[0,2,0]}"` in cmd.

## How fast is it?

**You can measure this yourself.** `examples/compare.sh` makes three edits to the terrain example and times each one from
saving the file until all checks have finished. The Rust side is the same program exported by `kin rust`, built with
`rustc -O` as a single file. Median of 5 runs on a 4-core cloud Linux machine, and on a Windows 11 PC (Ryzen 9 7900, in
Git Bash, with everyday apps open):

| edit | Kinyras, Linux | Rust, Linux | Kinyras, Windows | Rust, Windows |
|---|---|---|---|---|
| a limit in a check | 11 ms | 391 ms | 63 ms | 619 ms |
| the last stage | 13 ms | 379 ms | 70 ms | 703 ms |
| the slow stage | 655 ms | 392 ms | 657 ms | 612 ms |

These times include starting the program. The Windows times are from a slightly older version of the Rust export. We have not looked into why the two quick edits take longer on Windows.

The last row is the honest other side: when an edit really changes the expensive part, it has to be computed, and Kinyras
machine code is slower than optimised Rust.

**You cannot check these numbers yourself**, because the programs are private. We moved two geometry computations from a
3D modelling project from Rust to Kinyras, and measured on 4-core cloud Linux machines:

- *UV unwrapping, 1,470 lines of Rust.* Median from edit to finished checks over 10 edits: **Kinyras 6.9 s, Rust 40.9 s**.
  - The 10 edits were made up for the test, spread over the stages. They are not from real history.
  - The Rust tests also build every result twice to see that it is repeatable. Without that, Rust takes 28.7 s.
  - The best edits took 0.1 s and the worst, which changed an early stage, 34 s.
- *Another geometry computation, 2,164 lines of Rust.* Over 12 real edits: 0.16 s, and 1.57 s with skipping turned off.
  Rust takes about 8.5 s; that figure is estimated from a few builds, not measured edit by edit.

In both, results matched the Rust originals to the bit.

What it costs:

- **Computing everything from scratch, Kinyras took about 1.3 times as long as Rust** on the UV computation (54.4 s against
  42.6 s on one core).
- It used up to 242 MB of memory there, against 34 MB for Rust, and 57 MB on disk for kept results.
- Skipping helps when a computation has stages. If it is one long loop, an edit inside means running all of it again.

## What is missing

- Recursion, `match`, enums, generics, methods and modules
- Reading files, the network, graphics, windows, threads: only numbers in, numbers out. Anything else has to come from a
  host program written in Rust
- Shaders and GPU code
- Checking of physical units
- An optimising release build of its own. The way to ship is to export Rust
- Editor support, a debugger, a package manager
- Testing on macOS
- A stable language: anything may still change

The words `ask`, `fact` and `step`, a tolerance in `same`, and ways marked `trial` are read by the parser but do nothing yet.

[ROADMAP.md](ROADMAP.md) says what comes next.

## How it works

`syntax.rs` reads the text, `check.rs` resolves names and types into the tree in `tir.rs`, and `jit.rs` turns that into
machine code with [Cranelift](https://cranelift.dev). `key.rs` gives every step a key made from its code, `memo.rs`
decides what to run again, and `store.rs` keeps results on disk. `rust_out.rs` writes Rust. `rt.rs` holds what machine
code calls while running, `data.rs` converts to and from JSON, `run.rs` ties it together, and `std.kin` is the small
standard library.

`cargo test` checks that skipping never gives a wrong answer, and that the examples and the manual still work.

Designed and built with Claude Opus 5.6.

## Licence

[MIT](LICENSE)
