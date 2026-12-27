//! The exported Rust gives the answers the machine code gives, also in a build that stops on integer overflow.
use kinyras::{run, rust_out};
use std::process::Command;

const MORE: &str = r#"
value low_bits(n: int) -> int { shl(1, n) - 1 }
value wide(a: int, b: int) -> int { (a * b + a) - b }
value rows(n: int) -> [int] { var v: [int] = []; for i in 0..n { push(&mut v, i); } if n > 3 { return v; } v }
check wraps { must low_bits(63) == 9223372036854775807; must wide(shl(1, 62), 5) == shl(1, 62) * 6 - 5; must -shl(1, 63) == shl(1, 63); must abs(shl(1, 63)) == shl(1, 63); }
value squares(n: int) -> [int] { let by = [for i in 0..n { i }]; [for par i in 0..n { if i % 3 == 0 { continue; } var s = 0; for k in 0..i { s += by[i]; } s }] }
check at_once { let v = squares(100); must len(v) == 66; must first(for x in v { x }) == Some(1); must last(v) == 98 * 98; must len(squares(0)) == 0; }
value away(xs: [f32], by: f32) -> [f32] { let a = by * 2.0; [for i in 0..8 { abs(xs[i] * 2.0 - a) }] }
value sum_away(xs: [f32]) -> f32 { let d = away(xs, 1.0); let whole = away(xs, 0.0); sum(for i in 0..8 { d[i] }) + 100.0 * last(whole[..2]) }
value nearest_of(xs: [f32], at: int, by: f32) -> int {
    let a = xs[at..at + 8];
    let d = [for i in 0..8 { let e = abs(a[i] - by); if e < 9.0 { e } else { 99.0 } }];
    let far = [for i in 0..4 { let two = [for k in 0..2 { a[i + 4 * k] }]; two[0] + two[1] > 6.0 }];
    var best = 0;
    for i in 0..len(d) { if d[i] < d[best] { best = i; } }
    if far[best % 4] { best } else { best + 100 }
}
value kept_whole(n: int) -> [int] { let xs = [for i in 0..3 { i + n }]; let ys = [for i in 0..3 { i * n }]; var zs = [for i in 0..2 { n }]; push(&mut zs, xs[1]); append(&mut zs, ys); zs }
check short_lists {
    let xs = [for i in 0..16 { f32(i % 5) }];
    must nearest_of(xs, 0, 2.2) == 102 && nearest_of(xs, 8, 4.0) == 1;
    must sum_away(xs) == 18.0 + 200.0;
    must kept_whole(4) == [4, 4, 5, 0, 4, 8];
}
value Row { at: [int], name: str, }
value parts(xs: [int]) -> int { let a = xs[1..3]; let b = a[1..]; var n = 0; for x in xs[..2] { n += x; } n + a[0] * b[0] + len(a) }
value changed(xs: [int]) -> [int] { var v = xs[..]; let was = v[0..2]; v[0] = 9; push(&mut v, was[0]); append(&mut v, was); v }
value through(xs: [[int]]) -> int { var v = xs[..]; let row = v[0]; for mut r in v { r[0] = 7; } row[0] * 10 + v[0][0] }
value given(n: int) -> [Row] {
    var out: [Row] = [];
    var all = [for i in 0..n { i }];
    for i in 0..n { let own = all[i..]; push(&mut out, Row { at: own, name: "a" }); push(&mut out, Row { at: all, name: "b" }); }
    let last = all;
    let head = last[..1];
    push(&mut out, Row { at: last, name: "c" });
    push(&mut out, Row { at: head, name: "d" });
    out
}
check copies_left_out {
    must parts([4, 5, 6, 7]) == 9 + 30 + 2;
    must changed([1, 2, 3]) == [9, 2, 3, 1, 1, 2];
    must through([[1], [2]]) == 17;
    let g = given(2);
    must len(g) == 6 && g[0].at == [0, 1] && g[2].at == [1] && g[3].at == [0, 1] && g[4].at == [0, 1] && g[5].at == [0];
}
value Way { step: f32, turn: (int, bool), more: [f64], next: int?, }
value row_of(w: Way, x: int, by: [int]) -> [f32] kept 16 { [for i in 0..4 { f32(i * x + len(by)) * w.step + if w.next.is_some() { 1.0 } else { 0.0 } }] }
value stir(h: int) -> int { h }
value room(h: int) -> int { h }
value half(x: f32, p: v3, s: str) -> f32 kept 3 { x * 0.5 + p.y }
value never(x: int) -> int kept 2 { x + 1 }
value lengthen(v: &mut [int], n: int, r: int) { push(&mut v, n); push(&mut v, r); for i in 0..n { v[i] += len(v); } }
value first_of(v: &mut int, w: [int]) -> int { v += 1; w[0] * 10 + v }
value fifty(v: &mut [int], w: [int]) -> int { v[0] = 50; w[0] }
check lent_and_read_in_one_call {
    var v = [1, 2, 3];
    lengthen(&mut v, len(v), v[0]);
    must v == [6, 7, 8, 3, 1];
    var rows = [[5, 6], [7]];
    for mut row in rows { lengthen(&mut row, len(row), row[0]); }
    must rows == [[9, 10, 2, 5], [10, 1, 7]];
    must first_of(&mut v[0], v) == 67 && v[0] == 7;
    must fifty(&mut v, v) == 7 && v[0] == 50;
}
check answers_remembered {
    var sum = 0.0;
    for i in 0..4000 {
        let w = Way { step: if i % 7 == 0 { 0.5 } else { 0.25 }, turn: (i % 2, true), more: [f64(i % 3)], next: if i % 5 == 0 { Some(i % 2) } else { None } };
        let r = row_of(w, i / 9 % 5, [1, 2]);
        must len(r) == 4 && r[3] == f32(3 * (i / 9 % 5) + 2) * w.step + if i % 5 == 0 { 1.0 } else { 0.0 };
        must row_of(w, i / 9 % 5, [1, 2])[1] == r[1];
        sum += half(f32(i % 4), [0.0, f32(i % 2), 0.0], if i % 3 == 0 { "a" } else { "bc" }) - f32(i % 4) * 0.5 - f32(i % 2);
        must never(i) == i + 1;
    }
    var own = row_of(Way { step: 1.0, turn: (0, true), more: [], next: None }, 1, []);
    own[0] = 5.0;
    must own[0] == 5.0 && row_of(Way { step: 1.0, turn: (0, true), more: [], next: None }, 1, [])[0] == 0.0;
    // the sign of a zero is told apart
    must 1.0 / half(0.0, [0.0, 0.0, 0.0], "z") > 0.0 && 1.0 / half(-0.0, [0.0, -0.0, 0.0], "z") < 0.0;
    must sum == 0.0;
}
check moved { must len(rows(5)) == 5 && len(rows(2)) == 2; }
"#;

#[test]
fn exported_checks_pass_with_overflow_checks_on() {
    let mut files = run::sources(&["tests/ok/lang.kin".into(), "tests/ok/choice.kin".into(), "tests/ok/small.kin".into(), "tests/ok/text.kin".into(), "tests/ok/map.kin".into(), "tests/ok/error.kin".into(), "tests/ok/borrow.kin".into()]).unwrap();
    files.push(run::Source { name: "more.kin".into(), text: MORE.into() });
    let text = rust_out::export(&run::parse(&files).unwrap(), true, false);
    assert!(!text.contains("super::outside"), "nothing outside is used here");
    assert!(!text.split("fn parts").nth(1).unwrap().split("\n}").next().unwrap().contains(".to_vec()"), "parts of a list are read in place");
    let dir = std::env::temp_dir().join(format!("kin-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, exe) = (dir.join("out.rs"), dir.join(format!("out{}", std::env::consts::EXE_SUFFIX)));
    std::fs::write(&src, text).unwrap();
    let made = Command::new("rustc").args(["--test", "--edition", "2024", "-C", "overflow-checks=on", "-o"]).args([&exe, &src]).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let ran = Command::new(&exe).output().unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("40 passed"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every way of writing a value in a string, and every built-in value for strings on odd input: the machine code's answers are put into the exported file as a test
#[test]
fn strings_are_the_same_in_both() {
    let mut lines = Vec::new();
    let ways = ["", "5", "05", "<7", ">7", "^7", "*^9", "+", "+08", "é<4", ".0", ".2", "9.3", "+.1", "<9.1", "09.2"];
    for v in ["0", "-7", "9223372036854775807", "u8(200)", "i32(-5)", "u32(4000000000)", "u16(9)", "0.1", "-0.0", "2.5", "1e20", "3.5e-9", "1.0 / 0.0", "0.0 / z", "f64(0.1)", "f64(1e300) * 10.0", "\"\"", "\"héé\"", "\"a\\n\\t\\\\\\\"\\u{1}\"", "true"] {
        for w in ways {
            // whole numbers have no digits after the point, and a text is not signed
            let number = v.starts_with(|c: char| c.is_ascii_digit() || c == '-') || v.starts_with('f');
            if !w.contains('+') || number {
                lines.push(format!("format!(\"{{:{w}}}|{{:{w}?}}\", {v}, {v})"));
            }
        }
    }
    for v in ["0", "-7", "255", "u8(200)", "i32(-5)", "u16(9)"] {
        lines.extend(["x", "X", "b", "o", "#x", "#010b", "8x", "<6o|"].iter().filter(|w| !w.ends_with('|')).map(|w| format!("format!(\"{{:{w}}}\", {v})")));
    }
    for v in ["1500.0", "0.00012", "f64(1e-300)", "-0.0", "123456789"] {
        lines.extend(["e", "E", ".2e", "12e"].iter().map(|w| format!("format!(\"{{:{w}}}\", {v})")));
    }
    let odd = ["", " ", "a", "a b", " a\\t b\\r\\n c\\n", "é,ß,,Ǆ", "0", "-12", "+7", "1e3", "inf", "nan", ".5", "99999999999999999999", "true", "a=b=c", "ẞΣς", "\\u{3000}x\\u{3000}"];
    for x in odd {
        let x = format!("\"{x}\"");
        for f in ["trim", "trim_start", "trim_end", "to_lowercase", "to_uppercase", "to_ascii_lowercase", "to_ascii_uppercase"] {
            lines.push(format!("{f}({x})"));
        }
        for f in ["split_whitespace", "lines", "chars", "bytes", "code", "is_alphabetic", "is_numeric", "is_alphanumeric", "is_whitespace", "is_uppercase", "is_lowercase", "is_ascii_punctuation", "is_ascii_hexdigit"] {
            lines.push(format!("format!(\"{{:?}}\", {f}({x}))"));
        }
        for y in odd {
            let y = format!("\"{y}\"");
            for f in ["starts_with", "ends_with", "contains", "find", "rfind", "split", "split_once", "rsplit_once", "strip_prefix", "strip_suffix"] {
                lines.push(format!("format!(\"{{:?}}\", {f}({x}, {y}))"));
            }
            lines.push(format!("format!(\"{{}} {{}} {{}}\", {x} < {y}, {x} == {y}, replace({x}, {y}, \"-\"))"));
        }
        lines.push(format!("{{ let a: int! = parse({x}); let b: f32! = parse({x}); let c: f64! = parse({x}); let d: u8! = parse({x}); let e: bool! = parse({x}); let f: i32! = parse({x}); format!(\"{{a:?}} {{b:?}} {{c:?}} {{d:?}} {{e:?}} {{f:?}}\") }}"));
    }
    let text: String = lines.chunks(100).enumerate().map(|(i, v)| format!("value part{i}(z: f32) -> [str] {{ [{}] }}\n", v.join(",\n"))).collect();
    let l = run::load(vec![run::Source { name: "a.kin".into(), text }], &[]).unwrap();
    let mut out = rust_out::export(&l.program, false, false) + "#[test] fn same() {\n";
    for i in 0..lines.len().div_ceil(100) {
        let k = l.program.index[&format!("part{i}")];
        let t = l.program.funcs[k].ret.clone();
        let serde_json::Value::Array(got) = l.call(k, vec![0.0.into()], move |p| unsafe { kinyras::data::to_json(&t, kinyras::rt::world(), p) }).unwrap() else { panic!() };
        out += &format!("for (k, (a, b)) in part{i}(0.0).iter().zip({got:?}.map(|x: &str| x)).enumerate() {{ assert_eq!(a, b, \"line {{}}\", {i} * 100 + k); }}\n", got = got.iter().map(|x| x.as_str().unwrap()).collect::<Vec<_>>());
    }
    let dir = std::env::temp_dir().join(format!("kin-strings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, exe) = (dir.join("out.rs"), dir.join(format!("out{}", std::env::consts::EXE_SUFFIX)));
    std::fs::write(&src, out + "}\n").unwrap();
    let made = Command::new("rustc").args(["--test", "--edition", "2024", "-o"]).args([&exe, &src]).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let ran = Command::new(&exe).output().unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn strings_maps_and_failures_are_looked_at_before_they_run() {
    for (body, code, say) in [
        ("let m: map<f32, int> = map(); 0", "K053", "bits(x)"),
        ("let m = set([[1], [2]]); 0", "K053", "cannot be a key"),
        ("let m = map(); 0", "K032", "map()"),
        ("let m: map<str, int> = map(); m[1]", "K030", "expected str"),
        ("let m: map<str, int> = map(); m[\"a\"] = 1; 0", "K037", "var m"),
        ("var m = map([(1, 2)]); for mut x in m { } 0", "K037", "m[k] = "),
        ("len(format!(\"{}\"))", "K054", ""),
        ("len(format!(\"{}\", 1, 2))", "K054", "not shown"),
        ("len(format!(\"{x}\"))", "K006", "`x`"),
        ("len(format!(\"{\"))", "K054", "not closed"),
        ("len(format!(\"{:x}\", 1.5))", "K054", ""),
        ("len(format!(\"{}\", [1]))", "K054", "{:?}"),
        ("let x: int = parse(\"1\"); x", "K0", "parse"),
        ("let x: int! = parse(\"1\"); x ?? 0", "K030", "ok(x) ?? "),
        ("let x: int! = parse(\"1\"); x?", "K052", "T!"),
        ("let c: str = 'ab'; 0", "K", "\""),
        ("\"a\" + 1; 0", "K030", "format!"),
        ("let s = String::new(); 0", "K006", "\"\" for a string"),
        ("let s = \"abc\"; s[0]; 0", "K0", "s["),
    ] {
        let text = format!("value f(n: int) -> int {{ {body} }}");
        let e = run::parse(&[run::Source { name: "a.kin".into(), text }]).err().unwrap_or_else(|| panic!("{body} was accepted"));
        assert!(e.contains(code) && e.contains(say), "{body}: {e}");
    }
}

#[test]
fn items_made_at_once_do_not_change_what_is_outside() {
    for (body, say) in [
        ("var n = 0; let v = [for par x in xs { n += x; x }]; v", "changes `n`"),
        ("var out: [int] = []; let v = [for par x in xs { push(&mut out, x); x }]; v", "changes `out`"),
        ("[for par x in xs { if x > 1 { return []; } x }]", "returns from the middle"),
        ("let g = |n| { let v = [for par x in xs { if x > n { return 1; } x }]; len(v) }; [g(1)]", "returns from the middle"),
        ("[for par x in xs { if x > 1 { break; } x }]", "stops at one item"),
        ("var out: [int] = []; for par x in xs { push(&mut out, x); } out", "only makes lists"),
        ("[sum(for par x in xs { x })]", "only makes lists"),
    ] {
        let text = format!("value f(xs: [int]) -> [int] {{ {body} }}");
        let e = run::parse(&[run::Source { name: "a.kin".into(), text }]).err().expect(body);
        assert!(e.contains(say), "{body}: {e}");
    }
    let fine = "value f(xs: [int]) -> [int] { [for par x in xs { var own: [int] = []; push(&mut own, x); let add = |y| { own[0] += y; }; add(2); for y in xs { if y > x { break; } add(first(for z in xs { if z < y { continue; } z }) ?? 0); } own[0] }] }";
    assert!(run::parse(&[run::Source { name: "a.kin".into(), text: fine.into() }]).is_ok());
}

#[test]
fn written_arrays_need_no_lock_and_other_programs_no_small_integers() {
    let rust = |text: &str| rust_out::export(&run::parse(&[run::Source { name: "a.kin".into(), text: text.into() }]).unwrap(), false, false);
    let text = rust("value W -> [[f32; 4]; 2] { [[0.5, -1.0, 2.0, 3.0], [0.0; 4]] } value f(i: int, k: int) -> f32 { W[i][k] }");
    assert!(text.contains("pub fn W() -> &'static [[f32; 4]; 2] { &[[0.5f32, (-1.0f32), 2.0f32, 3.0f32], [0.0f32; 4]] }"), "{text}");
    assert!(!text.contains("KinNarrow"), "{text}");
    let text = rust("value f(a: u8, t: [i32; 2]) -> f32 kept 8 { f32(a) + f32(t[1]) }");
    assert!(text.contains("impl tables::Key for u8") && text.contains("KinNarrow"), "{text}");
}

#[test]
fn small_integers_and_arrays_are_never_converted_silently() {
    for (body, code, say) in [
        ("let a: u8 = 256; 0", "K046", "goes from 0 to 255"),
        ("let a: u16 = -1; 0", "K046", "-1 does not fit in u16"),
        ("let a: u8 = n; 0", "K030", "u8(x)"),
        ("u32(n)", "K030", "int(x)"),
        ("u8(n) + u16(n); 0", "K030", "expected u16, found u8"),
        ("if u32(n) > n { 1 } else { 0 }", "K030", "expected u32, found int"),
        ("f32(1) * u8(n); 0", "K030", "f32(x)"),
        ("-u8(n); 0", "K030", "no negative numbers"),
        ("let xs = [1, 2, 3]; xs[u8(n)]", "K030", "int(x)"),
        ("7u8", "K001", "u8(7)"),
        ("let a: [int; 4] = [1, 2, 3]; 0", "K030", "needs 4 items, found 3"),
        ("let a: [int; 4] = [0; 5]; 0", "K030", "[x; 4]"),
        ("let a: [int; 4] = [0; 4]; a[4]", "K033", "0..=3"),
        ("let a: [int; 4] = [for i in 0..5 { i }]; 0", "K047", "5 rounds"),
        ("let a: [int; 4] = [for i in 0..n { i }]; 0", "K047", "0..4"),
        ("let a: [int; 4] = [for i in 0..4 { if i == 2 { continue; } i }]; 0", "K047", "every round"),
        ("let a: [int; 4] = [0; 4]; let b: [int] = a; 0", "K030", "xs[..]"),
        ("let a = [1, 2]; let b: [int; 2] = a; 0", "K030", "an array is made"),
        ("let a: [int; 0] = []; 0", "K002", "65536"),
    ] {
        let text = format!("value f(n: int) -> int {{ {body} }}");
        let e = run::parse(&[run::Source { name: "a.kin".into(), text }]).err().expect(body);
        assert!(e.contains(code) && e.contains(say), "{body}: {e}");
    }
}

#[test]
fn a_table_needs_plain_arguments_and_an_answer() {
    for text in ["value f(n: &mut int) -> int kept 4 { n }", "value f(n: int) kept 4 { must n == n; }", "value f(n: int) -> int kept 0 { n }", "value f -> int kept 4 { 1 }"] {
        let e = run::parse(&[run::Source { name: "a.kin".into(), text: text.into() }]).err().expect(text);
        assert!(e.contains("K041"), "{text}: {e}");
    }
}

/// clippy (1.99) needs time that doubles with every step for `x as f32` when `x` was made from locals that were made from locals (`unnecessary_cast`)
#[test]
fn values_cast_with_calls() {
    let source = "value f(xs: [f32], n: int) -> f32 { let a = n + len(xs); let b = a * a; xs[b % len(xs)] + f32(b) + f32(int(xs[0]) + int(b > 2)) }";
    let rust = rust_out::export(&run::parse(&[run::Source { name: "cast.kin".into(), text: source.into() }]).unwrap(), false, false);
    let body = rust.split("fn f(").nth(1).unwrap();
    assert!(!body.contains(" as "), "{body}");
}

#[test]
fn a_match_says_what_to_do_with_every_value() {
    const S: &str = "value S { A, B(int), C { n: int, on: bool } }";
    for (body, code, say) in [
        ("match s { S::A => 1, S::B(3) => 2, S::C { .. } => 0 }", "K044", "`S::B(..)`"),
        ("match s { S::A => 1, S::B(x) if x > 0 => 2, S::C { .. } => 0 }", "K044", "`S::B(..)`"),
        ("match s { S::A => 1, S::B(_) => 2, S::C { on: true, .. } => 0 }", "K044", "S::C"),
        ("match s { S::A => 1, S::B(_) => 2, S::B(3) => 3, S::C { .. } => 0 }", "K045", "never used"),
        ("match s { a => 1, S::A => 2 }", "K045", "never used"),
        ("match s { S::A | S::B(x) => 1, _ => 0 }", "K043", "`x`"),
        ("match s { S::A => 1, S::D => 2, _ => 0 }", "K005", "no alternative `D`"),
        ("match s { S::C { n } => n, _ => 0 }", "K034", "`on`"),
        ("match s { S::A => 1, _ => 2.5 }", "K030", "found f32"),
        ("let S::B(x) = s; x", "K002", "no `else`"),
    ] {
        let text = format!("{S} value f(s: S) -> int {{ {body} }}");
        let e = run::parse(&[run::Source { name: "a.kin".into(), text }]).err().expect(body);
        assert!(e.contains(code) && e.contains(say), "{body}: {e}");
    }
    let e = run::parse(&[run::Source { name: "a.kin".into(), text: "value S { A, B(S) }".into() }]).err().unwrap();
    assert!(e.contains("K042"), "{e}");
    for body in ["match s { S::A => 1, S::B(x) => x, S::C { on: true, n } => n, S::C { on: false, .. } => 0 }", "match (s, true) { (S::A, true) => 1, (S::A, false) => 2, (_, _) => 3 }"] {
        assert!(run::parse(&[run::Source { name: "a.kin".into(), text: format!("{S} value f(s: S) -> int {{ {body} }}") }]).is_ok(), "{body}");
    }
}

/// `plain` leaves out helpers, brackets, `mut` and casts through functions, and turns small values back into calls. The checks must
/// still pass, and nobody should have to read a warning
#[test]
fn plain_rust_gives_the_same_answers_and_reads_well() {
    let terrain = plain("terrain", &["examples/terrain.kin"], "");
    // Packs a colour into a `u32`, which goes around at its ends on purpose, so its text may say `wrapping`
    let picture = plain("picture", &["examples/terrain.kin", "examples/picture.kin"], "");
    let tour = plain("tour", &["examples/tour.kin"], "");
    plain("lang", &["tests/ok/lang.kin", "tests/ok/choice.kin", "tests/ok/small.kin"], MORE);
    plain("words", &["tests/ok/text.kin", "tests/ok/map.kin", "tests/ok/error.kin"], "");
    let borrow = plain("borrow", &["tests/ok/borrow.kin"], "");
    let order = plain("order", &[], ORDER);
    plain("trait", &["tests/ok/trait.kin"], "");
    plain("sides", &["tests/ok/sides.kin"], "");
    plain("shared", &["tests/ok/shared.kin"], "");
    for (text, part) in [
        (&terrain, "/// Material slides down wherever the slope is steeper than `talus`\npub fn eroded("),
        (&terrain, "pub const SIZE: i64 = 256;"),
        (&terrain, "for &x in xs.iter()"),
        (&terrain, "for d in [1, -1, size, -size] {"),
        (&picture, "if rock.unwrap_or(f32::MAX) < water {"),
        (&picture, "= if let Some("),
        (&picture, "let rows: Vec<Vec<f32>> = together("),
        (&tour, "bounces: ball.bounces + 1,"),
        (&borrow, "pub struct Look<'a> {"),
        (&borrow, "pub fn longest(xs: &[Item]) -> &str {"),
        (&order, "// the smaller part first\n    let b: f32 = a * (x - (y - 1.0));"),
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    for part in ["KinCast", "__l", "kin_", "wrapping"] {
        assert!(!picture.contains("0..1 {"), "{picture}");
        assert!(!terrain.split("// What the code above uses").next().unwrap().contains(part), "{part}\n{terrain}");
    }
}
/// The program as plain Rust, after its checks have passed there without a warning
fn plain(name: &str, files: &[&str], more: &str) -> String {
    let files: Vec<String> = files.iter().map(|f| format!("{}/{f}", env!("CARGO_MANIFEST_DIR"))).collect();
    let mut files = run::sources(&files).unwrap();
    files.push(run::Source { name: "more.kin".into(), text: more.into() });
    let checks = run::parse(&files).unwrap().checks.len();
    let text = rust_out::export_plain(&files, true, false).unwrap();
    let dir = std::env::temp_dir().join(format!("kin-plain-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, exe) = (dir.join("out.rs"), dir.join(format!("out{}", std::env::consts::EXE_SUFFIX)));
    std::fs::write(&src, &text).unwrap();
    // `int` goes around at its ends only in a build without overflow checks: plain Rust uses `+`. The lint is about the copies that `kept` makes
    let made = Command::new("rustc").args(["--test", "--edition", "2024", "-O", "-A", "noop_method_call", "-o"]).args([&exe, &src]).output().unwrap();
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    let ran = Command::new(&exe).output().unwrap();
    let out = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && out.contains(&format!("{checks} passed")), "{out}");
    assert!(said.is_empty(), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
    text
}
/// Where a bracket too few would change the answer
const ORDER: &str = r#"
value order(x: f32, y: f32) -> f32 {
    let a = x / (y / 3.0);
    // the smaller part first
    let b = a * (x - (y - 1.0));
    -(a - b) * 0.1 + abs(-(x + y)) - (x + (y - a) * b)
}
value whole(i: int, n: int) -> int { (i - (n - 2)) % (n * (i + 1)) - bit_and(i + n, shl(bit_or(i, 1), n - i)) + int(f32(i % n) / f32(n + 1) * 10.0) }
value both(a: bool, b: bool, i: int) -> bool { (a || b) && !(a && (b || i < 3)) && (i < 2) == b }
check order_of_arithmetic {
    must bits(order(0.7, 5.3)) == 1094831364;
    must whole(3, 7) == 1;
    must whole(9, 4) == 9;
    must both(true, false, 1) == false && both(false, true, 1) && both(true, false, 5);
}
"#;

/// What borrows may not outlive what it borrows from, and what is borrowed may not change meanwhile
#[test]
fn borrowing_is_looked_at_before_it_runs() {
    for (body, code, say) in [
        ("value f(n: int) -> &str { let s = format!(\"{n}\"); &s }", "K056", "`s` ends before"),
        ("value f(n: int) -> &str { &format!(\"{n}\") }", "K056", "nothing holds"),
        ("value f(p: &mut P) -> &str { &p.n }", "K056", "borrows from `p`"),
        ("value f(ps: [P]) -> int { var v = ps; let r: &P = &v[0]; push(&mut v, r); len(r.n) }", "K056", "`v` changes while `r`"),
        ("value f(ps: [P]) -> int { var best: &P? = None; for p in ps { let c = P { n: \"x\", ..p }; best = Some(&c); } match best { Some(b) => len(b.n), None => 0 } }", "K056", "`c` ends before"),
        ("value f(p: P) -> Q { Q { p: &p, v: &p.v } } value g(n: int) -> Q { let p = P { n: \"\", v: [n] }; f(p) }", "K056", "`p` ends before"),
        ("value f(p: P) -> Q { Q { p: &p, v: &p.v } } value g(n: int) -> int { let q = f(P { n: \"\", v: [n] }); q.v[0] }", "K056", "nothing holds"),
        ("value f(out: &mut [&str], s: str) { push(out, s); } value g(ps: [P]) -> [&str] { var o: [&str] = []; for p in ps { let s = format!(\"{}\", p.n); f(&mut o, s); } o }", "K056", "`s` ends before"),
        ("value f(ps: [P]) -> int { var a = ps[0]; var r = &a.n; var n = 0; for i in 0..2 { n += len(r); a.n = \"zz\"; r = &a.n; } n }", "K056", "`a` changes while `r`"),
        ("value f(j: Json) -> int { var j = j; let s = as_str(j[\"a\"]) ?? \"none\"; j = Json::Null; len(s) }", "K056", "`j` changes while `s`"),
        ("value f(q: Q) -> int { q.p.v[0] = 3; 1 }", "K037", "leads to"),
        ("value f(j: Json) -> Json { var j = j; j[\"a\"] = json!(3); j }", "K037", "part of a `Json`"),
        ("value f(p: P) -> &str kept 4 { &p.n }", "K041", ""),
        ("value R { r: &R? }", "K042", ""),
    ] {
        let text = format!("value P {{ n: str, v: [int] }} value Q {{ p: &P, v: &[int] }} {body}");
        let mut files = run::sources(&[]).unwrap();
        files.push(run::Source { name: "a.kin".into(), text });
        let e = run::parse(&files).err().unwrap_or_else(|| panic!("{body} was accepted"));
        assert!(e.contains(code) && e.contains(say), "{body}: {e}");
    }
    // a choice before the braces of an `if` is no shape
    for body in ["value f(p: P) -> &[int] { if len(p.v) > MOST { &p.v } else { &p.v[1..] } } value MOST -> int { 3 }", "value f(q: Q) -> &str { &q.p.n } value g(p: P) -> &str { let q = Q { p: &p, v: &p.v }; f(q) }"] {
        let text = format!("value P {{ n: str, v: [int] }} value Q {{ p: &P, v: &[int] }} {body}");
        if let Err(e) = run::parse(&[run::Source { name: "a.kin".into(), text }]) {
            panic!("{body}: {e}");
        }
    }
}

/// `as rust` uses a type that some Rust already has: no second definition, and nothing to convert at the border
#[test]
fn shapes_of_other_rust_are_used_as_they_are() {
    const KIN: &str = "
value Kind as rust \"crate::host::Kind\" { Plain, Wide { by: int, name: str }, Tall(f32) }
value Row as rust \"crate::host::Row\" { count: int, small: u8, name: str, kinds: [Kind], }
value Seen as rust \"crate::host::Other\" { row: &Row, at: int }
value wider(r: Row, n: int) -> Row { Row { count: r.count + n, small: r.small + 1, name: r.name + \"!\", kinds: r.kinds } }
value total(r: Row) -> int { r.count + sum(for k in r.kinds { match k { Kind::Plain => 1, Kind::Wide { by, .. } => by, Kind::Tall(x) => int(x) } }) }
value looked(r: Row, k: Kind) -> bool { count(for x in r.kinds { x == k }) > 0 }
value see(r: Row) -> Seen { Seen { row: &r, at: len(r.kinds) } }
check here { must total(wider(Row { count: 2, small: 255, name: \"a\", kinds: [Kind::Tall(2.5)] }, 3)) == 7; }
";
    const HOST: &str = "
mod host {
    #[derive(Clone, Debug, PartialEq)] pub enum Kind { Tall(f32), Plain, Wide { by: i64, name: String } }
    #[derive(Clone, Debug, PartialEq)] pub struct Row { pub count: usize, pub small: u8, pub name: String, pub kinds: Vec<Kind> }
    #[derive(Clone, Debug, PartialEq)] pub struct Other<'a> { pub row: &'a Row, pub at: u32 }
}
#[test] fn there() {
    let r = host::Row { count: 4, small: 255, name: \"r\".into(), kinds: vec![host::Kind::Plain, host::Kind::Wide { by: 5, name: \"w\".into() }] };
    assert_eq!(total(&r), 10);
    let w = wider(&r, 2);
    assert_eq!((w.count, w.small, &w.name[..]), (6, 0, \"r!\"));
    assert!(looked(&r, &host::Kind::Plain) && !looked(&r, &host::Kind::Tall(1.0)));
    assert_eq!(see(&r), host::Other { row: &r, at: 2 });
}
";
    let files = [run::Source { name: "a.kin".into(), text: KIN.into() }];
    let p = run::parse(&files).unwrap();
    for plainly in [false, true] {
        let text = if plainly { rust_out::export_plain(&files, true, false).unwrap() } else { rust_out::export(&p, true, false) };
        assert!(!text.contains("pub struct Row") && !text.contains("pub enum Kind"), "{text}");
        let dir = std::env::temp_dir().join(format!("kin-host-{plainly}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, exe) = (dir.join("out.rs"), dir.join(format!("out{}", std::env::consts::EXE_SUFFIX)));
        std::fs::write(&src, text + HOST).unwrap();
        let made = Command::new("rustc").args(["--test", "--edition", "2024", "-o"]).args([&exe, &src]).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let ran = Command::new(&exe).output().unwrap();
        assert!(ran.status.success() && String::from_utf8_lossy(&ran.stdout).contains("2 passed"), "{}", String::from_utf8_lossy(&ran.stdout));
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(rust_out::export_plug(&p, &["total"]).is_err());
}
