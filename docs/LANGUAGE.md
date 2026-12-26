# The Kinyras language

Expressions are almost the same as in Rust. This page covers what is different.

## A program

```kin
value Lock { id: int, at: v3, width: [f32] = [], tie: str? = None, }
value ROOT_M -> f32 { 0.001 }
value grow(l: Lock, by: f32) -> Lock { Lock { at: l.at * by, ..l } }
value push_all(from: [Lock], id: &mut int, out: &mut [Lock]) {
    for l in from { id += 1; push(&mut out, Lock { id, ..l }); }
}
check it_grows {
    let l = Lock { id: 1, at: [1.0, 0.0, 0.0] };
    must grow(l, 2.0).at == [2.0, 0.0, 0.0], "said when it fails";
}
```

- `value Name { field: type, }` is a **shape**, like a struct. A field can have a default.
- `value name -> type { .. }` without parameters is computed once and used by name, without `()`.
- `value name(params) -> type { .. }` is a function.
- `check name { .. }` is a test. `must condition, "message";` stops it and shows the values on both sides.

The order of declarations and the names of files do not matter. All files given to `kin` form one program.

## Types

`int` (64 bits), `f32`, `f64`, `bool`, `str`, `v2`, `v3`, `[t]` (a list), `t?` (may be missing), `(a, b)` (a tuple), and shapes.

There is no `&` for reading, no lifetimes, `pub`, `use`, `as` or `mut`. Everything is a value, and passing it copies it.

**Numbers.** Convert with `f32(i)`, `f64(x)` and `int(x)` (drops the fraction). The three never mix silently. A decimal
literal is read as `f64` when the other side is `f64`.

**Vectors.** Write a `v3` as `[x, y, z]`. `+ - * /` work directly (`v * number`, `v + v`). Read a part with `v[0]` or `v.x`.
Parts are always `f32`. Because two or three decimals are read as a vector, a short list needs its type:
`let xs: [f32] = [1.0, 2.0];`.

## Names

- `let` never changes, `var` can. `let (a, b) = ..` takes a tuple apart.
- For a value that may be missing: `let Some(x) = e else { continue; };`, `if let Some(x) = e { } else { }`,
  `e ?? other`, `e.is_some()`, `e.is_none()`, `unwrap(e)`.
- `|a, b| expr` must be given a name, and can then be called or passed to a value whose parameter has type `any`. It can
  change a `var` outside it.

## Loops

- `for x in xs`, `for i in 0..n`, `0..=n`, `for (i, x) in enumerate(xs)`, `for (a, b) in zip(xs, ys)`, `while`.
- `for mut l in locks { l.order = 1; }` changes the items.
- `return`, `break` and `continue` work as in Rust.

**Gathering.** A loop inside `[ ]` makes a list, and `continue` skips an item. `sum max min count any all first` take a loop
the same way:

```kin
check gathering {
    let xs = [for i in 0..10 { if i % 2 == 1 { continue; } f32(i) }];
    must len(xs) == 5;
    must max(for x in xs { x }) == 8.0;
    must first(for x in xs { if x < 3.0 { continue; } x }) == Some(4.0);
}
```

`first` gives `None` when nothing is left. `min` and `max` of nothing give a very large and a very small number, so guard
them: `max(0.0, max(for ..))`.

## Changing an argument

Write `&mut` both in the call and in the parameter: `push(&mut out, x)`. Inside, use the plain name `out`, and write
`&mut out` to pass it on. For a field of such a parameter, `&mut p.xs`.

## Built in

- **Lists:** `len is_empty last push append truncate reverse sort`, `sort_by(&mut xs, |x| number)` (smallest first), slices `xs[a..b]`
- **Maths**, for `f32` and `f64`: `sin cos tan asin acos atan atan2 exp ln sqrt powf hypot abs floor ceil round trunc
  min max is_finite`. For `f32` only: `powi signum fract rem_euclid to_radians to_degrees`. `abs min max rem_euclid` also take `int`
- **Vectors:** `dot length cross norm_or(v, fallback) tangent_part(v, n)`
- **Blending:** `lerp clamp smoothstep`
- **Constants:** `PI TAU SQRT_2 MAX`
- **Bits of an `int`:** `bit_and bit_or bit_xor shl(a, n) shr(a, n)` (empty places become 0) `trailing_zeros reverse_bits`
- **Random numbers:** `var r = rng(seed, stream); rand(&mut r)` gives a number from 0 up to 1. The generator is PCG32, and
  the same seed always gives the same numbers

## Computing only what changed

`kin check` and `kin run` record, for every **step**, what it was given, which steps it called and what it gave. On the next
run a step is computed only if its code or its input has changed. If its result is the same as before, nothing that uses it
runs either. You do not have to write anything for this.

These are steps: checks, values without parameters, and values that loop inside and are not called inside a loop. Small
values are inlined where they are used. So splitting a long computation into several values makes later edits faster.

- To make a value a step even though it is called inside a loop, write `kept` after its type:
  `value param(..) -> Param kept { .. }`. Every call is then recorded and compared, so use it only for calls that take more than about 1 ms.
- Moving lines, comments, a field nobody reads, and a new field left at its default do not count as changes.
- Lists over 1 KB are stored once, however many steps use them.
- Results are kept in the folder `KIN_STORE`, or in `kinyras` inside your cache folder. `KIN_STORE=off` turns this off. The
  folder can be deleted at any time. A new build of `kin` starts afresh.

## Working with a Rust program

A Rust program loads sources with `run::load(sources, &[(name, function)])` and calls values with `Loaded::call`. See
[examples/host.rs](../examples/host.rs).

A value computed by the host is written with an empty body and a **way** marked `outside`:

```
value height(x: f32) -> f32 { }
way height.host outside;
```

- **Its answer must depend only on its arguments.** If the host holds data that differs between runs, such as a file, do
  not use `run::load`. Use `run::load_with` and include that data in `version`, or turn keeping off with `Mode::Off`.
- A shape with the single field `outside: int` stands for something the host holds. The number inside differs on every
  run, so the program cannot read, make or compare it (K039).
- `Mode::Watch` runs everything without skipping and records a hash of every result. Comparing its `memo.seen` with that of
  `Mode::On` shows whether anything was wrongly skipped.

In exported Rust, outside values are looked up in `super::outside`.
