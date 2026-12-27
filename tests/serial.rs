//! Reading and writing data: the program run at once and the exported Rust (serde itself) give the same text and the same errors.
use kinyras::{data, rt, run, rust_out};
use serde_json::Value as J;

#[path = "serial/data.rs"]
mod out;

fn files() -> Vec<run::Source> {
    run::sources(&["tests/ok/data.kin".into()]).unwrap()
}

/// `KIN_WRITE=1 cargo test --test serial` writes the file again.
#[test]
fn the_exported_file_is_up_to_date() {
    let now = rust_out::export(&run::parse(&files()).unwrap(), true, false);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/serial/data.rs");
    if std::env::var_os("KIN_WRITE").is_some() {
        std::fs::write(path, &now).unwrap();
    }
    assert!(std::fs::read_to_string(path).unwrap().replace("\r\n", "\n") == now, "tests/serial/data.rs is old");
}

const SCENE: &str = "type = \"room\"\nseed = 9\ngain = 1e-3\nsize = [1, \"m\"]\ngrid = [[1, 2], [3, 255]]\n\n[best]\nname = \"c\"\nnote = \"é\\n\"\n\n[[lamp]]\nname = \"b\"\npower = 0.1\nat = [0, 1.5, -2.0]\n\n[[lamp]]\nname = \"a\"\ntags = [\"x\", \"y\"]\n";
const RUN: &str = "[[steps]]\nkind = \"wait\"\n\n[[steps]]\nkind = \"move\"\nby = [1, 0.5]\nmode = { level = 0.1 }\n\n[[steps]]\nby = [1, 0.5]\nname = \"n\"\nkind = \"move\"\nmode = \"soft_light\"\n";
const KINDS: &str = "small = [0, 255]\nwide = [-1, 4294967295, 65535]\nfar = -9223372036854775808\nreal = 1.7976931348623157e308\nnear = 16777217\nyes = false\nmore = [[\"a\", 1.0]]\nnest = [[1], []]\nm = [1.0, 2.0, 3.0]\nunit = { crate = { s = 1.0 } }\n";
const TEXTS: [&str; 8] = [
    SCENE,
    RUN,
    KINDS,
    r#"{"type": "room", "lamp": [{"name": "a", "power": 0.1, "at": [0, 1, 2e3], "tags": ["x"], "note": null}, ["b", 1.0, [0, 0, 0], [], "n"]], "best": {"name": "z"}, "seed": 1, "gain": 0.30000000000000004, "size": [1, "a"], "grid": [[0, 1], [2, 3]]}"#,
    r#"{"steps": [{"kind": "wait", "more": 1}, {"by": [1, 2], "kind": "move", "name": "n", "mode": "off"}, ["move", [1, 2], null, {"pair": [1, "x"]}], {"kind": "move", "by": [0.1, 1e-7], "mode": {"level": 3}}]}"#,
    r#"{"small": [1, 2], "wide": [-5, 6, 7], "far": 9223372036854775807, "real": 1e-320, "near": 3.4e38, "yes": true, "more": [["\u00e9\ud83d\ude00", null], ["b", 2]], "nest": [null, [1, 2]], "m": [1, 2, 3], "unit": {"off": null}}"#,
    r#"["off", {"off": null}, "soft_light", {"level": 0.5}, {"pair": [1, "\t\\"]}, {"crate": {"s": 1, "why": "x"}}, {"crate": [2, null]}]"#,
    r#"{"max-depth": 3, "on-floor": true, "else": {"a": [1, 2, {"b": null}]}, "more": "x"}"#,
];
const PIECES: [&str; 40] = [
    "", "0", "-1", "256", "1.5", "-0.0", "1e400", "9223372036854775808", "18446744073709551616", "4294967296", "null", "true", "\"x\"", "\"off\"", "\"kind\"", "\"name\"", "[]", "{}", "[1, 2]", "{\"level\": 1}", "\"lam", "\\u12", "\u{1}", "é", ",", ":", "=", "[", "]", "{", "}",
    "\"", "\n", "nan", "inf", "name = 1\n", "seed = 1\n", "[lamp]\n", "[[steps]]\n", "1979-05-27",
];

/// `count` texts made of `text` by a few changes each
fn changed(text: &str, count: usize) -> Vec<String> {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % n.max(1)
    };
    // places between words
    let kind = |c: char| if c.is_alphanumeric() || "_-.".contains(c) { 0 } else { c as u32 };
    let mut all = vec![text.to_string()];
    while all.len() < count {
        let mut v = text.to_string();
        for _ in 0..1 + next(2) {
            let mut cut: Vec<usize> = v.char_indices().zip(v.chars().skip(1)).filter(|((_, a), b)| kind(*a) != kind(*b)).map(|((i, a), _)| i + a.len_utf8()).collect();
            cut.insert(0, 0);
            cut.push(v.len());
            let a = next(cut.len() - 1);
            let b = (a + 1 + if next(3) == 0 { next(6) } else { 0 }).min(cut.len() - 1);
            let (a, b) = (cut[a], cut[b]);
            match next(4) {
                0 => v.replace_range(a..b, ""),
                1 => v.insert_str(b, &v[a..b].to_string()),
                _ => v.replace_range(a..b, PIECES[next(PIECES.len())]),
            }
        }
        all.push(v);
    }
    all
}

#[test]
fn both_say_the_same_about_changed_files() {
    let l = run::load(files(), &[]).unwrap();
    let k = l.program.index["told_all"];
    let (mut good, mut bad) = (0, Vec::new());
    for (kind, text) in TEXTS.iter().enumerate() {
        let texts = changed(text, 6000);
        let t = l.program.funcs[k].ret.clone();
        let J::Array(here) = l.call(k, vec![kind.into(), texts.clone().into()], move |p| unsafe { data::to_json(&t, rt::world(), p) }).unwrap() else { panic!() };
        let words: Vec<_> = texts.iter().map(|x| out::kin_word(x)).collect();
        for ((text, here), there) in texts.iter().zip(&here).zip(out::told_all(kind as i64, &words)) {
            good += out::told(kind as i64, out::kin_word(text)).is_ok() as usize;
            if here.as_str() != Some(&there[..]) {
                bad.push(format!("{kind}\n{text}\nhere:  {here}\nthere: {:?}", &there[..]));
            }
        }
    }
    assert!(bad.is_empty(), "{} differ, such as\n{}", bad.len(), bad[..bad.len().min(12)].join("\n\n"));
    assert!((3000..40000).contains(&good), "{good} of 48000 could be read");
}

#[test]
fn what_cannot_be_read_or_written_is_refused() {
    for (text, code) in [
        ("value A { n: int } value f(t: str) -> A! { read_json(t) }", "K051"),
        ("value A { n: int } value f(a: A) -> str { write_json(a) }", "K051"),
        ("value A as data { n: int = 1, n2 as \"n\": int }", "K051"),
        ("value A as data names \"loud\" { n: int }", "K002"),
        ("value A as data { n: int omit }", "K002"),
        ("value f(t: str) -> int { let n: int = read_json(t)?; n }", "K052"),
        ("value f(t: str) -> str { let n = read_json(t); \"\" }", "K032"),
        ("value f(t: str) -> int! { let n = 3?; Ok(n) }", "K030"),
    ] {
        let e = run::parse(&[run::Source { name: "a.kin".into(), text: text.into() }]).err().expect(text);
        assert!(e.contains(code), "{text}: {e}");
    }
    // a library loaded while the program runs brings no serde
    let p = run::parse(&[run::Source { name: "a.kin".into(), text: "value f(t: str) -> int { let n: int! = read_json(t); n ?? 0 }".into() }]);
    assert!(p.is_err() || rust_out::export_plug(&p.unwrap(), &["f"]).is_err());
}
