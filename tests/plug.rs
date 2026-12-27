//! A running Rust program takes changed values with lists from a library, and says why when it cannot.
use kinyras::{plug, run, rust_out};
use std::path::PathBuf;

#[path = "plug/rows.rs"]
mod rows;
use rows::Row;

const NAMES: [&str; 4] = ["weigh", "pick", "STEP", "TABLE"];
const SOURCE: &str = include_str!("plug/rows.kin");

fn files(text: &str) -> Vec<run::Source> {
    let mut v = run::sources(&[]).unwrap();
    v.push(run::Source { name: "rows.kin".into(), text: text.into() });
    v
}
fn build(name: &str, text: &str, names: &[&str]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("plug-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(name).with_extension(std::env::consts::DLL_EXTENSION);
    plug::build(&files(text), names, &out).unwrap();
    out
}
fn answer() -> rows::Sum {
    let r = |n: usize, name: &str| Row { at: (0..n).map(|k| [k as f32, 1.0, 0.0]).collect(), name: name.into(), mark: (n > 2).then_some((n as i64, true)) };
    rows::weigh(&[r(2, "two"), r(5, "five"), r(3, "three")], [2.0, 0.25], None)
}

/// `KIN_WRITE=1 cargo test --test plug` writes the file again.
#[test]
fn the_exported_file_is_up_to_date() {
    let now = rust_out::export_plug(&run::parse(&files(SOURCE)).unwrap(), &NAMES).unwrap();
    // this test has no cargo feature of its own
    let now = now.replace("#[cfg(feature = \"live\")]", "#[cfg(all())]");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/plug/rows.rs");
    if std::env::var_os("KIN_WRITE").is_some() {
        std::fs::write(path, &now).unwrap();
    }
    assert!(std::fs::read_to_string(path).unwrap().replace("\r\n", "\n") == now, "tests/plug/rows.rs is old");
}

#[test]
fn a_library_changes_values_with_lists() {
    let rust = answer();
    assert_eq!((rust.rows[1][4], &rust.best.as_ref().unwrap().name[..], rust.seen), (8.75, "three", 10));
    rows::plug::take(&build("same", SOURCE, &NAMES)).unwrap();
    assert_eq!(answer(), rust);
    assert_eq!((*rows::STEP(), rows::TABLE().clone()), (0.5, vec![1.0, 0.5, 0.25]));
    // a changed number that is also a value of its own, and a changed body
    let text = SOURCE.replace("STEP -> f32 { 0.5 }", "STEP -> f32 { 4.0 }").replace("seen += len(r.at)", "seen += 1");
    rows::plug::take(&build("changed", &text, &NAMES)).unwrap();
    let now = answer();
    assert_eq!((now.rows[1][4], now.seen, now.best == rust.best), (12.25, 3, true));
    assert_eq!((*rows::STEP(), rows::TABLE().clone()), (4.0, vec![1.0, 4.0, 16.0]));
    // a value that panics in the library panics here
    assert!(std::panic::catch_unwind(|| rows::pick(&[1.0], 3)).is_err());
    assert_eq!(rows::pick(&[1.0, 7.0], 1), 7.0);
    // what does not fit leaves the last good one in place, and says why
    for (name, text, names, say) in [
        ("field", SOURCE.replace("at: [v3], name: str", "name: str, at: [v3]"), &NAMES[..], "now: weigh"),
        ("type", SOURCE.replace("k: int) -> f32 { v[k] }", "k: int) -> f64 { f64(v[k]) }"), &NAMES[..], "now: pick"),
        ("fewer", SOURCE.into(), &NAMES[..3], "types that Rust and Kinyras share"),
    ] {
        let e = rows::plug::take(&build(name, &text, names)).expect_err(say);
        assert!(e.contains(say), "{say}: {e}");
        assert_eq!(answer(), now);
    }
    assert!(rows::plug::take(std::path::Path::new("no-such-library")).is_err());
    rows::plug::back();
    assert_eq!(answer(), rust);
    // in one step, from files, with the program `kin`
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("change-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rows.kin");
    let change = |text: &str| {
        std::fs::write(&file, text).unwrap();
        rows::plug::change(std::path::Path::new(env!("CARGO_BIN_EXE_kin")), std::slice::from_ref(&file), &dir.join("keep"))
    };
    for _ in 0..2 {
        assert_eq!(change(&text), Ok(true));
        assert_eq!(change(&text), Ok(false));
        assert_eq!(answer(), now);
        change(SOURCE).unwrap();
        assert_eq!(answer(), rust);
    }
    assert_eq!(std::fs::read_dir(dir.join("keep")).unwrap().count(), 2);
    let e = change(&SOURCE.replace("seen += len(r.at)", "seen += lem(r.at)")).unwrap_err();
    assert!(e.contains("lem"), "{e}");
    assert_eq!(answer(), rust);
}

#[test]
fn what_cannot_be_plugged_is_refused() {
    let no = |text: &str, name: &str| rust_out::export_plug(&run::parse(&files(text)).unwrap(), &[name]).unwrap_err();
    assert!(no("value add(v: &mut [f32]) -> f32 { push(v, 1.0); 0.0 }", "add").contains("no `&mut`"));
    assert!(no("value sky(k: int) -> f32 { }\nway sky.host outside;\nvalue two() -> f32 { sky(2) }", "sky").contains("comes from outside"));
}

/// A program that keeps answers made by plugged values asks which of them have changed code, their own or that of a value below them.
#[test]
fn a_whole_key_changes_with_all_code_below_and_nothing_else() {
    let keys = |text: &str| {
        let p = run::parse(&files(text)).unwrap();
        let k = kinyras::key::whole(&p);
        ["a", "b", "c", "K"].map(|n| k[p.index[n]])
    };
    let text = "value K -> f32 { 2.0 }\nvalue c(x: [f32]) -> [f32] { [for v in x { v * K }] }\nvalue b(x: [f32]) -> [f32] { let y = c(x); y }\nvalue a(x: f32) -> f32 { x + 1.0 }";
    let was = keys(text);
    let same = |now: [u128; 4]| [0, 1, 2, 3].map(|i| now[i] == was[i]);
    assert_eq!(same(keys(&format!("// moved\n{}", text.replace("let y = c(x); y", "let z = c(x); z")))), [true; 4]);
    assert_eq!(same(keys(&text.replace("2.0", "3.0"))), [true, false, false, false]);
    assert_eq!(same(keys(&text.replace("let y = c(x); y", "x"))), [true, false, true, true]);
    assert_eq!(same(keys(&text.replace("x + 1.0", "x + 1.5"))), [false, true, true, true]);
}
