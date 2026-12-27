![Kinyras: develop in Kinyras, ship Rust and shaders](assets/hero.png)

# Kinyras

**Develop in Kinyras. Ship Rust and shaders.**

Kinyras is a language for developing heavy computations: geometry, simulation, procedural generation, images. You edit,
and the checks answer right away, because nothing is built and only what the edit touched is computed again. When it
works, `kin rust` writes it as Rust that you can keep and edit, and `kin slang` writes formulas as shader code.

**[Try it in your browser](https://moonswork.stream/play/)**, with nothing to install.

## Why it exists

I develop with an AI, Claude Opus. Compiling and building took so long that every check had to wait for it, and that slowed the
whole development down. I made Kinyras to take that wait away.

- **No build step.** Source goes straight to machine code in milliseconds.
- **Only what changed is computed again.** Results are kept between runs. After an edit, Kinyras reruns the steps whose
  code or input really changed, and stops as soon as a result comes out the same as before.
- **You are not tied to it.** The exported Rust keeps your names, functions and comments, and needs nothing from Kinyras.

It is an early experiment, not a general-purpose language: see [what is missing](#what-is-missing). It is public because
[we would like help](#help-wanted).

![A mountain lake. Numbers in the source are changed, and each time the picture is drawn again](assets/demo.gif)

This is [examples/picture.kin](examples/picture.kin), about 150 lines, running on the CPU. On a 4-core cloud machine a new
picture shows about 0.2 seconds after you save. The first one takes about a second, and so does an edit of the erosion.
[Run it yourself](#see-it-move).

## Try it

You need a recent stable [Rust](https://rustup.rs) (1.98 or later). Kinyras has been tested on 64-bit Linux and on Windows 11.

```
git clone https://github.com/KanghyuckMoon/kinyras-lang
cd kinyras-lang
cargo build --release
target/release/kin check examples/terrain.kin
```

The command is called `kin`. It has nothing to do with [Kin](https://github.com/kin-lang/kin), a language in Kinyarwanda that has the same command and file ending.

Building takes one to three minutes, once. Then the first run computes everything:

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

Your times will differ, and a line with the slowest steps may follow.

### See it move

```
cargo run --release --example picture
```

Open http://localhost:7878, then change `SUN` or `WATER` at the top of `examples/picture.kin` in your editor and save. The
picture follows. A mistake is shown below the picture, with its place and a fix. Ctrl+C ends it.

### Take the Rust and go

```
target/release/kin rust examples/terrain.kin -- plain tests > terrain.rs
rustc -O --edition 2024 --test terrain.rs && ./terrain
```

That is for Linux and for Git Bash. Windows PowerShell 5.1 writes `>` in an encoding that `rustc` cannot read, so there:

```
cmd /c "target\release\kin rust examples/terrain.kin -- plain tests > terrain.rs"
rustc -O --edition 2024 --test terrain.rs
./terrain
```

`plain` writes Rust to read and edit: every value is a function of its own, comments stay, and only the helpers that are
used are included. `tests` adds the checks as `#[test]`.

```rust
/// Material slides down wherever the slope is steeper than `talus`
pub fn eroded(heights: &[f32], size: i64, talus: f32, rounds: i64) -> Vec<f32> {
    let mut h: Vec<f32> = heights.to_vec();
    for _round in 0..rounds {
        let mut next: Vec<f32> = h.to_vec();
        for y in 1..size - 1 {
            for x in 1..size - 1 {
                let k: i64 = y * size + x;
```

If you would rather keep the Kinyras source as the original and only build the Rust, leave `plain` out.

## What it looks like

```
value Ball { at: v3, speed: v3 = [0.0, 0.0, 0.0], bounces: int = 0, }

value highest(balls: [Ball]) -> f32 { max(0.0, max(for b in balls { b.at.y })) }

check the_highest_ball_wins {
    let balls = [Ball { at: [0.0, 2.0, 0.0] }, Ball { at: [0.0, 5.0, 0.0] }];
    must highest(balls) == 5.0;
}
```

If you know Rust, you can already read it. There are no lifetimes, modules or imports, and every value is
passed as a copy unless you write `&`. A mistake is reported with the place, the reason and a fix:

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
| [examples/picture.kin](examples/picture.kin) | a landscape drawn from that terrain, with its viewer in [picture.rs](examples/picture.rs). It needs both files: `kin check examples/terrain.kin examples/picture.kin` |
| [examples/host.rs](examples/host.rs) | calling Kinyras from Rust, with a value computed by Rust: `cargo run --release --example host` |
| [examples/compare.sh](examples/compare.sh) | the same edits timed in Kinyras and in Rust |

## Commands

| | |
|---|---|
| `kin check file.kin.. [-- part of a name]` | runs the checks |
| `kin run name file.kin.. [-- JSON ..]` | computes one value and prints it as JSON |
| `kin slow file.kin.. [-- part of a name]` | runs the checks and tells which lines take the time and what could be left out. A value's name and its arguments work too |
| `kin rust file.kin.. [-- tests json]` | prints the program as Rust. `tests` adds the checks as `#[test]`, `json` adds serde to the shapes |
| `kin rust file.kin.. -- plain` | Rust to keep and edit by hand. Can be combined with `tests` and `json` |
| `kin rust file.kin.. -- live=name,name` | Rust as in the first form, and a running Rust program built with its cargo feature `live` can swap the named values for ones compiled from changed source (`src/live.rs`) |
| `kin rust file.kin.. -- plug=name,name` | the same idea for heavy values that take and give lists: the changed file alone is compiled with `rustc` in about a second, by `kin plug` (`src/plug.rs`) |
| `kin plug file.kin.. -- name,name library` | compiles those values from changed source into a library for the running program |
| `kin slang file.kin.. -- name,name [prefix]` | prints formulas as [Slang](https://shader-slang.org), for a shader |

```
target/release/kin run path examples/tour.kin -- '{"at":[0,2,0]}' 0.1 3
```

Windows shells need the inner quotes escaped: `'{\"at\":[0,2,0]}'` in PowerShell 5.1, `"{\"at\":[0,2,0]}"` in cmd.

![One formula in Kinyras, and what it becomes in Rust and in Slang](assets/one-source.png)

## How fast is it?

![Heights, erosion, light: after an edit of the sun, only the light is computed again](assets/only-what-changed.png)

**You can measure this yourself.** `examples/compare.sh` makes three edits to the terrain example and times each one from
saving the file until all checks have finished. The Rust side is the same program exported by `kin rust`, built with
`rustc -O` as a single file. Median of 5 runs on a 4-core cloud Linux machine, and on a Windows 11 PC (Ryzen 9 7900, in
Git Bash, with everyday apps open):

| edit | Kinyras, Linux | Rust, Linux | Kinyras, Windows | Rust, Windows |
|---|---|---|---|---|
| a limit in a check | 20 ms | 413 ms | 67 ms | 603 ms |
| the last stage | 23 ms | 403 ms | 63 ms | 551 ms |
| the slow stage | 841 ms | 413 ms | 541 ms | 546 ms |

These times include starting the program. Another cloud machine of the same kind gave 11, 13 and 655 ms for Kinyras, so
measure on your own.

The last row is the honest other side: when an edit really changes the expensive part, it has to be computed, and Kinyras
machine code is slower than optimised Rust. Building the Rust costs time too, so on the Windows machine the two came out even.

What it costs:

- **Rust is usually faster once it is built.** Kinyras has a quick compiler, not an optimising one. For final speed, export.
- **Exported code that builds many short strings can take up to about 3.5 times as long** as Rust written by hand. Arithmetic does not have this cost.
- Skipping helps when a computation has stages. If it is one long loop, an edit inside means running all of it again.
- Kept results take disk space (`KIN_STORE=off` turns them off), and computing without a build takes more memory than Rust does.

## What is missing

- Recursion, generics, modules, and traits with types of their own or of Rust itself (operators for your shapes, iterators)
- Locks, atomics and channels. Work goes to all cores with `for par` and `par(a, b)`, and `Arc` shares a value that nobody changes
- The network, other programs, graphics, windows. Files and the clock are there (`act`), and JSON and TOML text can be read and
  written, also without a known shape. The rest has to come from a host program written in Rust
- Compute on the GPU by itself. Formulas can be exported to Slang for a shader, but buffers, textures and the start of the work
  are written in Slang by hand. In a web page, a picture can be exported whole as a WebGL 2 shader ([`web`](web))
- Checking of physical units
- An optimising release build of its own. The way to ship is to export Rust
- Editor support, a debugger, a package manager
- Testing on macOS
- A stable language: anything may still change

The words `ask`, `fact` and `step`, a tolerance in `same`, and ways marked `trial` are read by the parser but do nothing yet.

[ROADMAP.md](ROADMAP.md) says what comes next.

## Help wanted

The most useful thing you can do is **write something small in it and tell us where it hurt**: a message that did not help, a
word you expected, an edit that computed too much. [HELP_WANTED.md](HELP_WANTED.md) lists work that is ready to be picked
up, from an afternoon to a month. [CONTRIBUTING.md](CONTRIBUTING.md) says how changes get in.

## How it works

`syntax.rs` reads the text, `check.rs` resolves names and types into the tree in `tir.rs`, and `jit.rs` turns that into
machine code with [Cranelift](https://cranelift.dev). `key.rs` gives every step a key made from its code, `memo.rs`
decides what to run again, and `store.rs` keeps results on disk. `rust_out.rs` writes Rust, `plain.rs` makes it pleasant to read, and `slang_out.rs` writes Slang. `rt.rs` holds what machine
code calls while running, `par.rs` spreads `for par` over the cores, `text.rs` holds strings and maps, `files.rs` reaches files and the clock, `lend.rs` refuses what outlives its borrower, `data.rs` converts to and from JSON, `run.rs` ties it together, and `std.kin` is the small
standard library.

[`web`](web) builds the compiler for a web page, with nothing to install for the reader: there `wasm.rs` takes the place of the
machine code and writes WebAssembly. The [playground](https://moonswork.stream/play/) runs on it.

[`from-rust`](from-rust) is a program of its own: it turns existing Rust into Kinyras and compares the answers of both.

`cargo test` checks that skipping never gives a wrong answer, and that the examples and the manual still work.

Designed and built with Claude Opus 5.6.

## Licence

[MIT](LICENSE)
