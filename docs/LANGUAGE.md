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
- `check name { .. }` is a test. `must condition, "message";` stops it and shows the values on both sides of a comparison, and the
  numbers and other single values that have a name there.

The order of declarations and the names of files do not matter. All files given to `kin` form one program.

## Types

`int` (64 bits), `u8`, `u16`, `u32`, `i32`, `f32`, `f64`, `bool`, `str`, `v2`, `v3`, `[t]` (a list), `[t; 4]` (an array), `t?` (may be
missing), `(a, b)` (a tuple), `t!` (may have failed), `map<k, v>`, `set<k>`, `&t` (borrowed), `Json`, shapes, and choices.

Nothing needs `&` for reading, lifetimes, `pub`, `use`, `as` or `mut`. Everything is a value, and passing it copies it. To hold a value
without a copy there is `&t`, see [Borrowing](#borrowing). Some habits from
Rust are understood all the same: `xs: &[f32]`, `let mut x`, `n as f32`, `x.sqrt()` for `sqrt(x)`.

**Numbers.** Convert with `f32(i)`, `f64(x)` and `int(x)` (drops the fraction). The three never mix silently. A decimal
literal is read as `f64` when the other side is `f64`.

**Small integers.** `u8`, `u16`, `u32` and `i32` are for data whose width matters: bytes, colours, hashes, what a file or the GPU reads.
Count and index with `int`. `+ - *` go around at the ends of every integer type, in any build. Convert with `u8(x)`, `u32(x)`, `int(x)`:
between integers the lowest bits are kept, and a decimal number stops at the ends (`u8(300.0)` is 255). A number in the text takes the
type wanted where it stands, and one that does not fit is an error (K046). `0xff` is read too.

**Arrays.** `[t; n]` has its length in its type and lies where it is held, without memory of its own. One is made where that type is
wanted: `[a, b, c]`, `[x; n]`, or `[for i in 0..n { .. }]` with exactly `n` rounds and no `continue` (K047). `xs[i]`, `len(xs)`, `for`, `==` work
as with lists, `xs[..]` or `xs[1..3]` gives a list, and `push` does not work. `[f32; 2]` and `[f32; 3]` are `v2` and `v3`.

```kin
value SHADES -> [u8; 4] { [0, 85, 170, 255] }
value hash(x: u32) -> u32 { var h = x * 0x9e3779b1; h = bit_xor(h, shr(h, 16)); h }
value unpack(rgba: u32) -> [u8; 4] { [for i in 0..4 { u8(shr(rgba, 8 * i)) }] }
check small {
    let a: u8 = 250;
    must a + 10 == 4;
    must unpack(0x04030201) == [1, 2, 3, 4];
    must hash(1) != hash(2) && max(for s in SHADES { s }) == 255;
}
```

**Strings.** `"..."` with Rust's escapes: `\n \t \r \0 \\ \" \u{e9}`. `==` and `< <= > >=` compare them byte by byte, as Rust does.

**Vectors.** Write a `v3` as `[x, y, z]`. `+ - * /` work directly (`v * number`, `v + v`). Read a part with `v[0]` or `v.x`.
Parts are always `f32`. Because two or three decimals are read as a vector, a short list needs its type:
`let xs: [f32] = [1.0, 2.0];`.

## Names

- `let` never changes, `var` can. `let (a, b) = ..` takes a tuple apart.
- For a value that may be missing: `let Some(x) = e else { continue; };`, `if let Some(x) = e { } else { }`,
  `e ?? other`, `e.is_some()`, `e.is_none()`, `unwrap(e)`.
- `|a, b| expr` must be given a name, and can then be called or passed to a value whose parameter has type `any`. It can
  change a `var` outside it.

## Choices and `match`

A **choice** is one of several alternatives, like an `enum`. Each can carry values, by name or by place:

```kin
value Paint { Clear, Grey(f32), Mix { a: v3, b: v3, by: f32 }, }
value colour(p: Paint) -> v3 {
    match p {
        Paint::Clear => [1.0, 1.0, 1.0],
        Paint::Grey(x) if x > 1.0 => [1.0, 1.0, 1.0],
        Paint::Grey(x) => [x, x, x],
        Paint::Mix { a, b, by } => lerp(a, b, by),
    }
}
check colours {
    must colour(Paint::Grey(0.5)).x == 0.5;
    must matches!(Paint::Grey(0.5), Paint::Grey(0.0..1.0));
}
```

- Patterns: `Paint::Mix { a, by: 0.5, .. }`, `Some(p)`, `None`, `(p, q)`, a name, `_`, numbers, words, `true`, ranges
  (`0..10`, `1..=9`, `10..`), a constant in capitals, and `p | q` (which makes no names).
- Every value needs an arm (K044), and an arm that can never be reached is an error (K045). A pattern that leaves a field out says so with `..`.
- The same patterns work in `if let`, `while let`, `let .. else` and `matches!(e, p)`.
- `==` compares choices. `int(c)` gives the place of the alternative, from 0, when none carries anything.
- A choice cannot hold itself directly. Hold it in a list: `Node { below: [Tree] }`.
- As JSON: `"Clear"`, `{"Grey": 0.5}`, `{"Mix": {"a": [0, 0, 0], ..}}`. Exported Rust has a real `enum`.

## Methods and traits

`impl` gives a shape or a choice methods. A **trait** says what several of them can do:

```kin
trait Ground {
    value height(&self, x: f32) -> f32;
    value slope(&self, x: f32) -> f32 { self.height(x + 1.0) - self.height(x) }
    value sink(&mut self, by: f32) { }
}
value Flat { level: f32, }
value Hill { top: f32, }
impl Ground for Flat {
    value height(&self, x: f32) -> f32 { self.level }
    value sink(&mut self, by: f32) { self.level -= by; }
}
impl Ground for Hill { value height(&self, x: f32) -> f32 { self.top - x * x } }
impl Hill { value new(top: f32) -> Self { Hill { top } } }

value steepest(all: [Ground]) -> f32 { max(for g in all { abs(g.slope(1.0)) }) }
check grounds {
    var flat = Flat { level: 2.0 };
    flat.sink(0.5);
    must flat.height(9.0) == 1.5 && steepest([flat, Hill::new(3.0)]) == 3.0;
}
```

- A method is a value named `Flat::height`. `x.height(1.0)`, `height(x, 1.0)` and `Flat::height(x, 1.0)` are the same call. The first
  parameter is `self`, `&self` or `&mut self`; without it, only the last form works. `Self` is the shape. A value without parameters
  is a constant of the shape: `Hill::LOW`.
- A method with a body in the trait can be left out in an `impl`. A missing one, one too many or one with other types is an error (K058).
- A type named after a trait holds **any shape that has it**, also in lists, maps, `?` and fields. `&impl Ground`, `&dyn Ground` and
  `Box<dyn Ground>` are other ways to write it. A shape becomes one by itself where one is wanted.
- It stays a value: a copy is a copy and `==` compares. Underneath it is a choice of all shapes with the trait, so
  `match g { Ground::Flat(f) => .., _ => .. }` takes the shape out again.
- A value such as `f(g: &Ground)` that only calls methods on `g` or passes it on is made once for each shape it is given, and then
  asks nothing while it runs.
- A trait has no types or generics of its own, and a method cannot take a second `Ground` as an argument.
- In exported Rust, methods are methods and a trait is an `enum`. To fill in a trait that the Rust program already has, see
  [Working with a Rust program](#working-with-a-rust-program).

## Values that can fail

`T!` holds either an answer, `Ok(x)`, or the reason there is none, `Err(why)` with a `str`. (`Result<T>` is read as the same.)
`Result<T, E>` has a reason of any type, such as a choice. `()!` is for what gives nothing but may fail: `Ok(())`.

- `e?` gives the answer, or leaves the value with the same `Err(why)`. The value itself must give `T!` with the same type of reason (K052).
  In a value that gives `T?`, `e?` on another `t?` leaves with `None`.
- `x.ok_or("why")` and `x.ok_or_else(|| ..)` turn a `t?` into `t!`, and `ok(r)` turns `t!` into `t?`.
  `r.map_err(|e| format!("lamp {i}: {e}"))?` says more, or changes the type of the reason. `is_ok is_err unwrap` work too.
- `match r { Ok(x) => .., Err(why) => .. }`, `let Ok(x) = r else { .. };`, `if let`, `matches!` and `==` work as with choices.
- `r ?? other` is for `t?` only: `ok(r) ?? other` drops the reason. `Ok(..)` and `Err(..)` need a place that says which `T!` is wanted (K032).

## Strings

A `str` is UTF-8 text that is copied like any other value. `"a\n"`, `r"a\n"` and `r#"say "hi""#` are read as in Rust. One character
is a `str` too, and may be written `'a'`; `b'a'` is its number, for the bytes of a string.

```kin
value fields(line: str) -> map<str, f32>! {
    var m: map<str, f32> = map();
    for part in split(line, ",") {
        let (k, v) = split_once(part, "=").ok_or(format!("no `=` in {part:?}"))?;
        let x: f32 = parse(trim(v)).map_err(|e| format!("{}: {e}", trim(k)))?;
        m[trim(k)] = x;
    }
    Ok(m)
}
check text_is_read {
    must fields("a = 1, b = 2.5") == Ok(map([("a", 1.0), ("b", 2.5)]));
    must fields("a = x") == Err("a: invalid float literal") && fields("a").is_err();
    must format!("{:>6.2}|{:?}|{:02x}", 3.14159, "a\"b", 10) == "  3.14|\"a\\\"b\"|0a";
}
```

- **Made** with `format!`, which knows everything Rust's does (`{x} {0} {:>8} {:08.3} {:w$} {:.1$} {:?} {:#?} {:x} {:e}`). `{:?}` writes any
  value. Also `a + b`, `s += "x"`, `push(&mut s, "x")`, `to_string(x)`, `join(xs, ", ")`, `repeat(s, n)`, `char(233)`.
- **Taken apart:** `split split_whitespace lines chars bytes` give lists, `split_once rsplit_once strip_prefix strip_suffix` a `t?`, and
  `find rfind` the place in bytes. `s[a..b]` counts bytes, and cutting a character in two stops the program. `len(s)` is in bytes.
  Also `trim trim_start trim_end replace to_lowercase to_uppercase` and the same two with `ascii`, `from_utf8(bytes)`, `code("a")`.
- **Asked:** `starts_with ends_with contains is_empty`. `is_alphabetic is_numeric is_alphanumeric is_whitespace is_uppercase is_lowercase`,
  and those with `ascii`, are true when every character is, and false for `""`. `== < >` compare, `match` takes strings.
- **Read** with `parse(s)`: the type wanted there says what (`int`, `f32`, `u8`, `bool`, ..), and it gives `T!`. The reason is Rust's.

There is no pattern in `split` or `replace` other than a string. `for c in chars(s) { if is_alphabetic(c) { .. } }` does the rest.

## Maps and sets

`map<k, v>` and `set<k>` are **always in the order of their keys**, in a loop, in files and in `{:?}`. The order cannot depend on how
they were filled. A key is a whole number, `bool`, `str`, or a `t?`, tuple, shape or choice of these (K053). For a decimal number use `bits(x)`.

```kin
value groups(xs: [int], by: int) -> map<int, [int]> {
    var m: map<int, [int]> = map();
    for x in xs { or_insert(&mut m, x % by, []); push(&mut m[x % by], x); }
    m
}
check maps_and_sets {
    let g = groups([5, 1, 4, 2, 3], 3);
    must g[2] == [5, 2] && len(g) == 3 && contains(g, 0) && get(g, 7).is_none();
    must [for (k, v) in g { k * 10 + len(v) }] == [1, 12, 22];
    must [for x in set([3, 1, 3]) { x }] == [1, 3];
}
```

- `map()` and `set()` are empty and need the type once. `map([(k, v), ..])` and `set([a, b])` are made from any list; the last value of a key stays.
- `m[k]` stops the program when there is no such key. `get(m, k)` gives a `v?`. `m[k] = v` adds or replaces, `m[k] += 1` needs the key.
- `insert(&mut m, k, v)` gives what was there before (for a set, whether it is new), `remove(&mut m, k)` what was removed.
  `or_insert(&mut m, k, v)` adds only where there is none. `len is_empty contains clear` too.
- `for (k, v) in m`, `for k in keys(m)`, `for v in values(m)`. The loop goes over the map as it was before, so the body may change it: `m[k] = ..`.
- Before a build, a map is a sorted list: finding is fast, but adding many keys in no order to a map of more than about 100 000 is slow. Gather a list and give it to `map(..)`.

## Reading and writing data

A shape or choice written `as data` can be read from JSON and TOML and written to them:

```kin
value Lamp as data { name: str, power: f32 = 1.0, colour: v3 = [1.0, 1.0, 1.0] omit, note: str?, }
value Scene as data open { lamps as "lamp": [Lamp] = [], }
value Step as data names "snake_case" tag "kind" { Wait, MoveTo { x: f32 }, }
value brightest(text: str) -> f32! {
    let s: Scene = read_toml(text)?;
    if is_empty(s.lamps) { return Err("no lamps"); }
    Ok(max(for l in s.lamps { l.power }))
}
check files {
    must brightest("[[lamp]]\nname = \"a\"\npower = 2.5\n") == Ok(2.5);
    must brightest("[[lamp]]\npower = 2.5\n") != Ok(2.5);
    must write_json([Step::Wait, Step::MoveTo { x: 0.5 }]) == "[{\"kind\":\"wait\"},{\"kind\":\"move_to\",\"x\":0.5}]";
}
```

- `read_json(text)` and `read_toml(text)` give `T!`; the type wanted there says what is read. The reason in `Err` names the line and column.
- `write_json(x)` and `write_json_pretty(x)` give `str`. `write_toml(x)` gives `str!`, since TOML cannot hold everything.
- A field with a default may be missing in the file, and so may a `t?`. Any other missing field is an error.
- A field the shape does not have is an error too, so that a misspelt setting is noticed. `as data open` passes over them.
- `field as "name": type` is the name in the file, for an alternative as well (`Box as "crate" { .. }`). `names "kebab-case"` renames all
  the fields of a shape, or all the alternatives of a choice. The styles are those of serde's `rename_all`.
- `field: type = default omit` leaves the field out while it is at its default. `omit` alone is enough for a `t?`.
- `tag "kind"` puts the name of the alternative in a field beside its own fields. Without it: `"Wait"`, `{"MoveTo": {"x": 0.5}}`.
- Numbers, strings, lists, arrays, tuples, `t?`, vectors, sets, and maps whose keys are `str` or whole numbers can be inside. Shapes inside must be `as data` themselves (K051).

Exported Rust derives serde's traits for these shapes, so its crate needs `serde` with `derive`, and `serde_json` (with
`float_roundtrip`, or the last digit of a number may differ) or `toml` 0.8 if the source reads or writes. Text, answers and error
messages are the same with and without a build. A Rust host can use the shapes with serde directly.
Reading and writing is not possible in a plug or a shader.

**JSON without a shape.** `Json` is a value of any kind, for a file whose shape is not known or a field that may hold anything:

```kin
value Tool as data { name: str, more: Json = json!({}), }
value asked(name: str, n: int) -> Json { json!({ "name": name, "sizes": [n, n * 2, 0.5], "note": null }) }
value first_size(j: Json) -> int { as_int(j["sizes"][0]) ?? 0 }
value kind(j: Json) -> str { match j { Json::Str(s) => s, Json::List(v) => "a list", Json::Map(_) => "a map", _ => "something else" } }
check loose {
    let j = asked("a", 3);
    must first_size(j) == 3 && first_size(json!(null)) == 0;
    must kind(j["name"]) == "a" && kind(j["sizes"]) == "a list" && is_null(j["nothing"]["here"]);
    must write_json(j) == "{\"name\":\"a\",\"note\":null,\"sizes\":[3,6,0.5]}";
    let t: Tool! = from_json(json!({ "name": "b" }));
    must unwrap(t) == Tool { name: "b" } && to_json(unwrap(t))["name"] == json!("b");
}
```

- `json!(..)` writes one, with any value of the program in it. A key is a string in quotes.
- `j["key"]` and `j[0]` give `Json::Null` where there is nothing. `as_str as_int as_u64 as_f64 as_bool as_array as_object` give `t?`,
  `is_null is_string is_number is_array is_object` give `bool`. Or use `match`: `Null Bool Int Num Str List Map`, and `U64` for a number
  from a file that is too large for `int`.
- `to_json(x)` and `from_json(j)` go between a `Json` and a shape `as data`. `read_json(text)` can give a `Json` too.
- Keys are kept in order. A part cannot be assigned to: build a new one.
- Exported Rust takes and gives `serde_json::Value`, and for `map<str, Json>` a `serde_json::Map`.

## Files and time

A `value` only computes: with the same arguments it always gives the same answer. What reads or writes files, or asks for the
time, is an `act`. It is written like a value, always with `()`, and the language keeps the two apart: a `value` that calls an act is an
error (K057). So the word `act` in front of a name tells that something outside the program is involved, and a game's tick or a replay,
written in values, cannot come to depend on a clock or a file.

```kin
value total(text: str) -> int! {
    var s = 0;
    for l in lines(text) { let n: int = parse(l)?; s += n; }
    Ok(s)
}
act add_up(from: str, to: str) -> int! {
    let n = total(read_text(from)?).map_err(|e| format!("{from}: {e}"))?;
    save_text(to, format!("{n}\n"))?;
    Ok(n)
}
check files_are_read_and_written {
    let dir = path_join(temp_folder(), format!("kin-manual-{}-{}", process_id(), unix_nanos()));
    let (a, b) = (path_join(dir, "a.txt"), path_join(dir, "b.txt"));
    must make_folder(dir) == Ok(()) && write_text(a, "1\n2\n") == Ok(());
    must add_up(a, b) == Ok(3) && read_text(b) == Ok("3\n");
    must add_up(b, dir) == Err(format!("{dir}: is a folder"));
    must read_text(path_join(dir, "c")) == Err(format!("{}: no such file or folder", path_join(dir, "c")));
    must remove_folder(dir) == Ok(true);
}
```

Read first, compute in values, write last. What an act does is never skipped: acts, and checks that use them, run every time. The values
they call are skipped as ever when the text they are given is the same.

- **Read:** `read_text(path)` (UTF-8 only), `read_bytes(path)`, and `find_text(path)`, which gives `None` when there is no such file.
- **Write:** `save_text(path, s)` and `save_bytes` replace a file whole: whenever the program stops, the old text or the new one is there,
  never half. Use them for what must not be lost. `write_text write_bytes` write in place, `append_text` adds at the end,
  `create_text` gives `false` and changes nothing when the file is there already.
- **Folders:** `list_folder(path)` (names in order), `make_folder` (and those above it), `is_file is_folder`,
  `remove_file remove_folder` (`false` when there was none; a folder goes with all that is in it), `move_file(from, to)`, `copy_file(from, to)`,
  `file_size`, `file_time` (when it was changed, as `unix_nanos`), `temp_folder()`.
- **Time:** `clock()` is seconds as an `f64` that only go forward: take the difference of two. `unix_nanos()` is the time of day, since 1970.
  `sleep(seconds)`. Also `process_id()` and `env_var(name)`, a `str?`.
- **Reasons** are the same on every system: the path, then `no such file or folder`, `is a folder`, `is not a folder`, `not allowed`,
  `already exists`, `no space left`, `is not a name for a file`, `in use by another program` or `not UTF-8 text at byte 7`. Others are the system's own.
- **Paths** are strings, and computing with them is for values too: `path_join path_folder path_name path_stem path_ending`. `/` and `\` both part
  names, on every system.

An act cannot be `kept` (K041), run in a `for par` (K040), be exported to a shader, or be swapped with `live` or `plug`. An act may hand
`|x| ..` with acts inside to a value that takes `any`. `kin run` runs an act like a value: it does what it says.

## Borrowing

`&x` is `x` without a copy, and `&t` its type. A shape, a list, a map or an answer can hold it:

```kin
value Animal { name: str, legs: int, sounds: [str], }
value Seen { who: &Animal, sounds: &[str], before: &Animal?, }
value longest(xs: [Animal]) -> &Animal? {
    var best: &Animal? = None;
    for x in xs { if len(x.name) > (match best { Some(b) => len(b.name), None => 0 }) { best = Some(&x); } }
    best
}
value seen(xs: [Animal]) -> [Seen] { [for (i, x) in enumerate(xs) { Seen { who: &x, sounds: &x.sounds, before: get(xs, i - 1) } }] }
check borrowing {
    let xs = [Animal { name: "ant", legs: 6, sounds: [] }, Animal { name: "crow", legs: 2, sounds: ["caw"] }];
    must unwrap(longest(xs)).legs == 2;
    let s = seen(xs);
    must s[1].sounds[0] == "caw" && s[0].before == None && unwrap(s[1].before).name == "ant";
}
```

- It is read like the value itself, and `clone(x)` copies it. What it leads to cannot be changed (K037).
- There are no lifetimes to write. What borrows may not be kept longer than what it borrows from, and what is borrowed may not change
  while the borrower is still used (K056). The message names both. Give the value a name with `let` first, or copy it.
- Where a value or a borrowed one could be meant, write the type: `let s: &str = ..`.
- A shape cannot lead to itself through `&t` (K042), what borrows cannot be read from a file (K051) or remembered with `kept 100` (K041).
- Exported Rust has real references, with lifetimes where Rust needs them. Not possible in a shader.

## Sharing

`Arc<T>` is a `T` that many can hold without a copy, such as a sound that ten players play:

```kin
value Sound { rate: int, at: [f32], }
value Player { sound: Arc<Sound>, from: int, }
value players(s: Sound, n: int) -> [Player] { let one = Arc::new(s); [for i in 0..n { Player { sound: one, from: i } }] }
check shared { let p = players(Sound { rate: 48000, at: [1.0, 2.0] }, 3); must p[2].sound.at[1] == 2.0 && len(p[0].sound.at) == 2; }
```

It reads like the value itself, goes where a `T` or `&T` is wanted, and a `T` becomes one where one is wanted. What it holds never
changes: copy it with `clone(x)`, change the copy and put that in. Without a build it is a plain value, and only exported Rust shares
the memory. `Arc<[f32]>` and `Arc<str>` are written so in Rust as well. Shapes for files cannot hold one.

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

**At the same time.** `[for par x in xs { .. }]` makes the same list with all cores, in `kin check` and `kin run` as well as in exported
Rust. The answer is the same with any number of cores, because an item may not change anything made outside the loop, nor `break`
or `return` out of it (K040). Use it for few, heavy items (a millisecond or more each): starting the cores costs time. If items
fail, the first one in order is reported. Without a build, the memory an item used is given back when the item is done, and cores
that other checks are using are left to them. `KIN_CORES=1` uses one core.

`par(a, b, ..)` computes **different** things at the same time and gives them as a tuple. The same rules hold:

```kin
value Song { low: [f32], high: [f32], }
value tone(n: int, step: f32) -> [f32] { [for i in 0..n { sin(f32(i) * step) }] }
value song(n: int) -> Song { let (low, high) = par(tone(n, 0.01), tone(2 * n, 0.1)); Song { low, high } }
check both { must len(song(10).high) == 20; }
```

Each part can be a block. Exported Rust starts a thread for every part but the first (`std::thread::scope`), so use it for parts of a
tenth of a millisecond or more. Threads that go on after the answer, locks and channels stay with the program around Kinyras.

## Changing an argument

Write `&mut` both in the call and in the parameter: `push(&mut out, x)`. Inside, use the plain name `out`, and write
`&mut out` to pass it on. For a field of such a parameter, `&mut p.xs`.

## Built in

- **Lists:** `len is_empty last push append truncate reverse sort`, `sort_by(&mut xs, |x| key)` (smallest first, equal keys stay in order; a key is a number, `str`, `bool` or a tuple of these), slices `xs[a..b]`
- **Maths**, for `f32` and `f64`: `sin cos tan asin acos atan atan2 exp exp2 exp_m1 ln ln_1p log2 sqrt powf hypot abs floor ceil round trunc
  min max is_finite`. For `f32` only: `powi signum fract rem_euclid to_radians to_degrees`. `abs min max rem_euclid` also take integers
- **Vectors**, for `v3` only (for a `v2` use `hypot(v.x, v.y)`): `dot length cross norm_or(v, fallback) tangent_part(v, n)`
- **Blending:** `lerp clamp smoothstep`
- **Constants:** `PI TAU SQRT_2 MAX`
- **Bits of an integer** of any type: `bit_and bit_or bit_xor shl(a, n) shr(a, n)` (empty places become 0) `trailing_zeros reverse_bits`,
  `bits(x)` gives the bits of an `f32`, and `from_bits(u)` the `f32` with the bits of a `u32`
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
- `kept` with a number is something else: exported Rust remembers that many answers. See below.
- Moving lines, comments, a field nobody reads, and a new field left at its default do not count as changes.
- Lists over 1 KB are stored once, however many steps use them.
- Results are kept in the folder `KIN_STORE`, or in `kinyras` inside your cache folder. `KIN_STORE=off` turns this off. The
  folder can be deleted at any time. A new build of `kin` starts afresh.

## Remembering answers in exported Rust

When neighbouring calls ask for the same thing, write `kept` and how many answers there is room for:

```kin
value corners(x: int, y: int, seed: int) -> [f32] kept 4096 {
    [for i in 0..4 { var r = rng(seed, 4096 * (x + i % 2) + y + i / 2); rand(&mut r) }]
}
```

The exported Rust looks the arguments up in a table before computing, and compares them to the bit, so the answers are the same.
Every thread has its own table; a new answer takes the place of an older one. A list is shared with the table, not copied, as long
as you only read it. If the arguments hardly ever come back, the table is given up.

A look-up costs a few nanoseconds and an answer that is not there some tens more. So use it where the same arguments come back
within a short while and computing takes longer than that, and measure with and without. `kin slow` names such values ("same again").
The parameters must be plain (no `&mut`). `kin check` and `kin run` compute every time, so their speed does not change.

You need not avoid slices or names for speed: exported Rust reads `let part = xs[a..b];` and `for x in xs[a..b]` in place when nothing
changes `xs` meanwhile, and hands a list over without a copy at its last use.

A short list of numbers whose length is written in the source, such as `let near = [for i in 0..8 { .. }];` (up to 64, one item per
round), costs no memory request in exported Rust as long as it is only read item by item. A value that ends with such a list hands it
over the same way. `rustc` then computes the items several at a time, so this is the way to write "eight at once".

## Finding what is slow

`kin slow file.kin..` runs the checks and prints, in some twenty lines, what to try first and where the time goes.
`-- part` picks checks by name. `-- value arguments` runs one value instead, each argument as JSON or as `@file.json`.

```
  12%  same again   pack.kin:193  value stamps(piece: Piece, g: f64) -> [Stamp] {
        4327 runs were given only 2506 different inputs. ..
```

| Word | What was seen | What usually helps |
|---|---|---|
| same again | a value or a `let` was given the same input again | compute it once, before the loop or into a list |
| one by one | a list whose items do not need each other, 2 ms or more | `[for par ..]` |
| mostly no | a value that gives a `bool`, true less than 2 times in 100 | after a no, jump to the nearest place that could be a yes |
| skipped | more than 80% of the rounds end in `continue` | sort or group the items first |
| memory | a line that makes or copies lists many times | make the list once |

- The percentage is the most that could go, not a promise. Try it, compare the answers and measure the exported Rust.
- Give it work of a real size: small checks point at other lines than the product does.
- It runs the work twice, in all 3 to 6 times as long as `kin run`, on one core. Loops marked `for par` count as already split.
- Shares are measured on Kinyras's own machine code. In exported Rust, copies and short loops can weigh less.

## Working with a Rust program

**Traits that some Rust already has.** `as rust "path"` after the name of a trait makes exported Rust implement that trait:

```
trait Source as rust "crate::Source" {
    value render(&mut self, out: &mut [f32]) -> bool;
    value skip(&mut self, frames: usize) -> bool { .. }
}
impl Source for Tone { value render(&mut self, out: &mut [f32]) -> bool { .. } }
```

gives `impl crate::Source for Tone`. All methods take `self`, and their types are those of the Rust trait: `usize` and `u64` are written as
such and are an `int` inside. A `&mut [T]` there is a part of a list, so the methods may change its items but not how many there are (K058).
A shape for one host alone stays a value: `render` can be checked without the host.

**Types that some Rust already has.** `as rust "path"` says that a shape or a choice is a type of the program that the exported Rust
goes into:

```
value Row as rust "crate::table::Row" { count: int, name: str }
value Kind as rust "other_crate::Kind" { Plain, Wide { by: int } }
```

- The exported Rust uses that type and does not define one. Its fields must be visible there, and it needs `Clone`, and `PartialEq` if compared.
- Fields may be left out: then values of it can be read and passed on, but not made. A choice needs all its alternatives.
- An `int` field may be any integer in Rust, such as `usize`. Only in the fields of a choice that is made here it must be `i64`.
- Kinyras cannot see the Rust type. `rustc` tells if the two do not fit.
- Combines with data: `value Row as data rust "crate::table::Row" { .. }`. Not possible in a plug.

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

### Rust to keep and edit

`kin rust file.kin -- plain` writes Rust for people who go on without Kinyras. Every value is one function, also the small
ones that the usual export writes out at every call. Names and comments stay, constants are `const`, and only the helpers
that are used come along, at the end of the file. A library value that takes several types, such as `clamp`, is
written once for each type that is used.

- The answers are the same as those of the usual export, with one difference: `int` arithmetic is written `a + b`. It goes around at the
  ends in a release build, and stops the program in a debug build. Smaller integers go around in both.
- `|a, b| expr` is still written out where it is used.
- Matches on choices with values are written as tests and small accessor functions, not as `match`.
- It cannot be combined with `live` or `plug`.

### Changing formulas while the program runs

`kin rust file.kin -- live=light,fall` exports as usual and gives the named values a door each, for a Rust program that has
the cargo feature `live`. Without that feature nothing is added.

```rust
const DOORS: Doors = Doors { doors: &live::DOORS, entries: live::ENTRIES, hosts: live::HOSTS };
kinyras::live::swap(sources, &[DOORS])?; // from now on light() and fall() run this source
kinyras::live::back(&[DOORS]);           // and now the compiled Rust again
```

- The program keeps everything it has loaded. Only the machine code behind the doors changes, which takes milliseconds.
- Whatever a named value calls changes with it. Name only the values that Rust code calls.
- Named values and the outside values they use take and give numbers, vectors and shapes, but no lists.
- When a type at the border or the set of outside values changed, `swap` says which, and the program must be built again. On
  any error the values that ran before stay.
- A program with several exported files gives all their sources and all their doors to one `swap`.
- See [tests/live.rs](../tests/live.rs).

### Changing heavy computations while the program runs

`live` takes no lists, and its code is not as fast as that of `rustc`. For values that work on lists for seconds, export with
`-- plug=balance,blur` instead (the same cargo feature `live`) and let the program take a library:

```rust
// compiles the sources as they are now if they changed (about a second), and runs them from now on
balance::plug::change(Path::new("../kinyras/target/release/kin"), &["balance.kin".into()], Path::new("target/kin"))?;
balance::plug::back(); // the compiled Rust again
```

- Only the exported file is compiled, by the `rustc` of the current folder and with full optimisation, so the values run as fast
  and give the same bits as after a full build.
- Name every value that Rust code calls: only those are `pub`. `&mut` parameters and outside values cannot be plugged.
- Program and library compare the types at the border and how they lie in memory. If they differ, the program must be exported
  and built again, and until then what ran before stays. A value that panics in the library panics in the program.
- `kin plug file.kin -- names library` makes such a library by hand, `plug::take(library)` loads it.
- A program that keeps what it made asks `key::whole` which values have changed code, their own or that of a value they call.
- See [tests/plug.rs](../tests/plug.rs).

## The same formulas in a shader

`kin slang file.kin -- shade,refract kin_` prints the named values and everything they need as one Slang file, with `kin_` in
front of every name. Include it in a shader, and the shader and the CPU run one source.

- Numbers, vectors, shapes, choices, tuples, arrays, `?` values, loops and `&mut` arguments can go. Lists, strings, `f64`, `u8`, `u16` and random
  numbers cannot (K050). The second number of `powi` must be written there, from 0 to 16.
- Outside values become functions the shader must have under the same name with the prefix. They are listed in a comment at the
  top. A shape with the single field `outside: int` becomes a struct the shader defines itself, such as the state of one pixel.
- `int` has 32 bits in a shader. `sin`, `exp`, `pow` and their like round as the GPU does, so those answers agree closely, not to
  the bit. Everything else in the export is the same arithmetic in the same order, as far as the shader compiler keeps it.
- `clamp` becomes the GPU's own `clamp`, one step instead of two branches. `lo` must not be above `hi`, and a value that is not a
  number comes out as one of the two ends instead of passing through.
- `[f32; 4]` is a `float4` there.
- `for unroll i in 0..4 { .. }` asks the shader compiler to write the rounds out one after another. It helps small inner loops and
  can hurt around them, so measure. Everywhere else it is a plain loop.
- A shader compiler inlines everything. An outside value that traces a ray costs its full size at every place that names it, so
  bring the branches together first and call it once. In one real shader a second place for a ray cost 18 % of the frame time.
- See [tests/slang.rs](../tests/slang.rs).
