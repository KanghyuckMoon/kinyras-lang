//! A running Rust program takes changed source: the exported values, their doors, and what cannot be swapped.
use kinyras::live::{Doors, back, swap};
use kinyras::{run, rust_out};

mod outside {
    use super::shade::{Lamp, World};
    pub fn lamp(w: &World, k: i64) -> Option<Lamp> {
        (k != 1).then(|| Lamp { at: [k as f32, 2.0, w.outside as f32], strength: 3.0, on: k != 3 })
    }
    pub fn seen(_: &World, from: [f32; 3], to: [f32; 3]) -> (bool, f32) {
        (to[0] < 5.0, 1.0 / (1.0 + from[0] + to[0]))
    }
}
#[path = "live/shade.rs"]
mod shade;
use shade::live;

const DOORS: Doors = Doors { doors: &live::DOORS, entries: live::ENTRIES, hosts: live::HOSTS };
const SOURCE: &str = include_str!("live/shade.kin");

fn files(text: &str) -> Vec<run::Source> {
    let mut v = run::sources(&[]).unwrap();
    v.push(run::Source { name: "shade.kin".into(), text: text.into() });
    v
}
fn answer() -> shade::Light {
    shade::light(&shade::World { outside: 7 }, [0.25, 0.5, 1.0], 8, &None)
}

/// `KIN_WRITE=1 cargo test --test live` writes the file again.
#[test]
fn the_exported_file_is_up_to_date() {
    let now = rust_out::export_live(&run::parse(&files(SOURCE)).unwrap(), &["fall", "light", "tint"]).unwrap();
    // this test has no cargo feature of its own
    let now = now.replace("#[cfg(feature = \"live\")]", "#[cfg(all())]");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/live/shade.rs");
    if std::env::var_os("KIN_WRITE").is_some() {
        std::fs::write(path, &now).unwrap();
    }
    assert!(std::fs::read_to_string(path).unwrap().replace("\r\n", "\n") == now, "tests/live/shade.rs is old");
}

#[test]
fn changed_source_runs_inside_the_program() {
    let rust = answer();
    let tint = shade::tint(&[255, 0, 51, 128], -7);
    assert_eq!((tint.0[2], tint.1, tint.2), (0.2, 65280, 7));
    assert_eq!((rust.lamps, rust.last.unwrap().at[0]), (3, 4.0));
    // the same source: the same answer to the last bit
    swap(files(SOURCE), &[DOORS]).unwrap();
    assert_eq!(answer(), rust);
    assert_eq!(shade::tint(&[255, 0, 51, 128], -7), tint);
    // a changed one, in the entry itself and in a value it calls
    swap(files(&SOURCE.replace("1.0 / (d * d)", "2.0 / (d * d)")), &[DOORS]).unwrap();
    assert_eq!(answer().sum, rust.sum.map(|v| v * 2.0));
    assert_eq!(shade::fall(2.0), 0.5);
    swap(files(&SOURCE.replace("* 256", "* 2")), &[DOORS]).unwrap();
    assert_eq!(shade::tint(&[255, 3, 51, 128], -7).1, 513);
    swap(files(&SOURCE.replace("1.0 / (d * d)", "2.0 / (d * d)")), &[DOORS]).unwrap();
    // what does not fit leaves the last good one in place, and says why
    for (from, to, say) in [
        ("1.0 / (d * d)", "1.0 / (d * dd)", "unknown name `dd`"),
        ("strength: f32, on: bool", "on: bool, strength: f32", "the types of `light` changed"),
        ("value fall(d: f32) -> f32 { 1.0 / (d * d) }", "value drop(d: f32) -> f32 { 1.0 / (d * d) }\nvalue fall_(d: f32) -> f32 { drop(d) }", "`fall` is gone"),
        ("value fall(", "value sky(w: World) -> f32 { }\nway sky.host outside;\nvalue fall(", "`sky` comes from outside"),
    ] {
        let text = SOURCE.replace(from, to);
        let text = if say.contains("gone") { text.replace("fall(length", "drop(length") } else { text };
        let e = swap(files(&text), &[DOORS]).err().expect(say);
        assert!(e.contains(say), "{say}: {e}");
        assert_eq!(answer().sum, rust.sum.map(|v| v * 2.0), "{say}");
    }
    back(&[DOORS]);
    assert_eq!(answer(), rust);
}

#[test]
fn values_with_lists_cannot_be_swapped() {
    let p = run::parse(&files("value total(v: [f32]) -> f32 { v[0] }")).unwrap();
    assert!(rust_out::export_live(&p, &["total"]).unwrap_err().contains("no lists"));
}
