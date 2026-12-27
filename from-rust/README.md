# From Rust

Turns Rust into Kinyras, and shows that both give the same answers. It moves what it can and says why the rest stayed.

```
cd from-rust && cargo build --release
kin-from-rust write <root> <out> crates
```

`<root>` is a Rust workspace, `crates` a folder of crates in it. In `<out>` you get:

- `all.kin`: every item that could be moved, with its old place above it. The Kinyras checker has accepted it as one program.
- `left.tsv`: every item that stayed, how long it is, why, and where the reason was found.
- `blocks.tsv`: the reasons, the biggest first. `language` is something Kinyras lacks, `converter` something this program
  cannot do yet, `checker` a text that was written and refused.
- `marks.tsv`: places where another way of computing would probably be faster.

`kin-from-rust show <root> <place>,<place> crates` prints the Kinyras of single items.

## Are the answers the same?

That a text passes the checker says nothing about its answers. So the Rust program's own tests decide:

```
cp -r <root> <copy>
kin-from-rust compare <root> <copy> crates
cd <copy> && KIN_COMPARE_LOG=/tmp/logs/a.log cargo test
kin-from-rust report <copy> /tmp/logs
```

In the copy every moved function runs as before, and then once more as Kinyras exports it, with the same arguments. Results
and changed arguments must be equal to the bit. Not every call is compared: the first 48 of a function, then ever fewer,
for about two seconds a function and test program. Arguments of more than two million numbers are left out.

- Functions that no test calls are listed as `never ran`. They are not moved in any useful sense: read them, or write a test.
- Functions that take a closure, `const fn` and functions made by a macro have no comparison of their own. They count when
  a function that calls them agreed.
- `rustc` may refuse a wrapped function. Write its place into `kin-skip.txt` in the copy and run `compare` again.

## Marks

A mark is a question, not a result: nothing is run or measured. The rules look for what made computations faster when they
were rewritten by hand.

| kind | what it says |
|---|---|
| `again` | the same value is worked out more than once |
| `scan` | everything is looked at and little of it is used |
| `alloc` | new memory in every round |
| `layout` | rows that are lists of their own, or one list walked once for every axis |
| `core` | a long loop on one core whose rounds seem not to need each other |
| `sort` | a whole sort for a few places of it |

The first column counts the loops around the place, so start at the top. How often a function really runs is not known:
many marks are right and still not worth the work.

## What it writes

Strings, `HashMap` and `BTreeMap` (both become `map`, which is always in the order of its keys), `Result`, `?`, `format!`, `parse`,
`bail!` and `thiserror` enums. serde's attributes become `as data`: names, `tag`, `default`, `skip_serializing_if`, unknown fields.

## Files and the clock

A function that uses files or the clock, or calls one that does, becomes an `act`; everything else stays a `value`. `std::fs`,
`Path`, `PathBuf`, `Instant`, `Duration`, `SystemTime`, `std::env` and `io::Error` are known.

- Acts are not compared with the old Rust: doing it twice would write twice. Read them, or compare the folders they leave.
- The reason of a failure is text and reads the same on every system. It is not the text of Rust's `io::Error`.
- A path becomes a `str`. Comparing, ordering and `strip_prefix` of paths go by names in Rust and by letters in Kinyras, so an
  item that does it stays. `parent` of `a/..` and an ending after a last dot differ as well.
- On Windows Rust joins names with `\` and Kinyras with `/`, as on every system. The comparison takes the two for the same.
- Times become seconds in `f64`. `fs::copy` no longer gives the number of bytes.
- Open files (`File`, `BufReader`), `read_dir` with its entries, other programs and streams stay.

## Traits and `Arc`

A trait becomes a trait, with an `impl` for every type of the program that has it. Its methods stay values of their own, and `&dyn T`,
`Box<dyn T>`, `impl T` and `G: T` all become the trait. `impl Into<String>`, `AsRef<Path>` and `impl Display` become text.
`Arc<T>` stays in fields and is left out elsewhere: there it changes no answer.

- Functions that take or give a trait have no comparison of their own, like those that take a closure.
- Traits with types, constants or generics of their own stay, and so do those of Rust itself other than the operators of vectors.
- `std::thread::scope` stays. Write `for par` or `par(a, b)` by hand.

## Limits

- A `HashMap` is gone through in the order of its keys. Where the Rust went through it in the order of its hashes, that answer
  was never the same twice.
- `serde_json::Value` becomes `Json`. Values of other types from other crates stay, such as `anyhow::Error` with its chain.
- What a shape borrows (`&'a str`) becomes a copy, which is always right but can be slower. Where it matters, put `&` into the
  Kinyras by hand. A shape that holds `&mut` stays.
- It reads the source and guesses types on its own, without `rustc`. A type it cannot find is a reason to leave the item.
- `u64` becomes `int`, which has a sign. Division and remainder are written so that the upper half still comes out right.
  Comparisons are not, and `u64::MAX` becomes the largest `int`.
- Two things differ although nothing was moved wrongly, because Rust itself leaves them open: which zero `min` and `max`
  give for `0.0` and `-0.0`, and the last digits of `powi`, which the compiler may work out in advance. They show as `differs`.
- What it writes is as fast as the Rust was, not faster.
