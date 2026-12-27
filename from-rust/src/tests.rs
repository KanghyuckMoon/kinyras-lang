use crate::{marks, program::Program, types::Types, world::World};
use std::path::PathBuf;

/// A crate of one file in a folder of its own
fn world(name: &str, text: &str) -> World {
    let d: PathBuf = std::env::temp_dir().join(format!("kin-from-rust-{}-{name}", std::process::id())).join("one");
    std::fs::create_dir_all(d.join("src")).unwrap();
    std::fs::write(d.join("Cargo.toml"), "[package]\nname = \"one\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(d.join("src/lib.rs"), text).unwrap();
    let w = World::read(&[d.parent().unwrap().to_path_buf()]);
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
    w
}
fn text(w: &World, name: &str) -> Option<String> {
    let p = Program::make(&Types::new(w), false);
    p.kept.iter().find(|i| w.items[**i].name == name).map(|i| p.text(*i))
}
fn kinds(w: &World) -> Vec<(&'static str, usize)> {
    marks::find(w).iter().map(|m| (m.kind, m.line)).collect()
}

#[test]
fn a_sum_is_written_and_passes_the_checker() {
    let w = world("sum", "pub fn total(v: &[f32], k: f32) -> f32 {\n    let mut s = 0.0;\n    for x in v { s += x * k; }\n    s\n}\n");
    assert!(text(&w, "total").is_some());
}
#[test]
fn a_shape_goes_with_what_uses_it() {
    let w = world("shape", "pub struct Ball { pub at: [f32; 3], pub r: f32 }\npub fn wide(b: &Ball) -> f32 { b.r * 2.0 + b.at[0] }\n");
    assert!(text(&w, "Ball").is_some() && text(&w, "wide").is_some());
}
#[test]
fn what_cannot_be_moved_takes_its_users_with_it() {
    let w = world("left", "use std::sync::Mutex;\npub fn low(m: &Mutex<f32>) -> f32 { *m.lock().unwrap() }\npub fn high(m: &Mutex<f32>) -> f32 { low(m) + 1.0 }\npub fn free(x: f32) -> f32 { x + 1.0 }\n");
    assert!(text(&w, "low").is_none() && text(&w, "high").is_none() && text(&w, "free").is_some());
}
#[test]
fn a_new_list_in_every_round_is_marked() {
    let w = world("alloc", "pub fn f(rows: &[Vec<f32>], n: usize) -> f32 {\n    let mut t = 0.0;\n    for r in rows {\n        let mut a = vec![0.0f32; n];\n        a[0] = r[0];\n        t += a[0];\n    }\n    t\n}\n");
    assert!(kinds(&w).contains(&("alloc", 4)));
}
#[test]
fn the_same_heavy_call_in_every_round_is_marked_and_a_changing_one_is_not() {
    let body = "fn heavy(v: &[f32]) -> f32 { let mut s = 0.0; for x in v { s += x.sin().exp(); } s }\n";
    let w = world("again", &format!("{body}pub fn f(v: &[f32], k: &[f32]) -> f32 {{\n    let mut t = 0.0;\n    for x in k {{\n        t += x * heavy(v);\n    }}\n    t\n}}\n"));
    assert!(kinds(&w).contains(&("again", 5)));
    let w = world("differs", &format!("{body}pub fn f(v: &[Vec<f32>]) -> f32 {{\n    let mut t = 0.0;\n    for x in v {{\n        t += heavy(x);\n    }}\n    t\n}}\n"));
    assert!(!kinds(&w).iter().any(|k| k.0 == "again"));
}
#[test]
fn a_name_within_a_format_string_counts() {
    let w = world("format", "fn find(all: &[String], n: &str) -> usize { let mut k = 0; for a in all { if a == n { k += 1; } } k }\npub fn f(all: &[String], side: &[String]) -> usize {\n    let mut t = 0;\n    for s in side {\n        t += find(all, &format!(\"eye_{s}\"));\n    }\n    t\n}\n");
    assert!(!kinds(&w).iter().any(|k| k.0 == "again"));
}
#[test]
fn a_vector_is_divided_the_way_its_crate_does_it() {
    let w = world("div", "pub struct V { pub x: f32, pub y: f32, pub z: f32 }\nimpl std::ops::Mul<f32> for V { type Output = V; fn mul(self, s: f32) -> V { V { x: self.x * s, y: self.y * s, z: self.z * s } } }\nimpl std::ops::Div<f32> for V { type Output = V; fn div(self, s: f32) -> V { self * (1.0 / s) } }\npub fn half(v: V) -> V { v / 2.0 }\n");
    assert!(!text(&w, "half").unwrap().contains('/'));
}
#[test]
fn a_backslash_stays_one() {
    let w = world("escape", "pub const AT: &str = r\"C:\\a \"\";\n".replace("\\a \"\"", "\\a\"").as_str());
    assert!(text(&w, "AT").unwrap().contains("\"C:\\\\a\""));
}
const ONE: &str = "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n";
#[test]
fn serde_becomes_as_data() {
    let w = world("data", "#[derive(Serialize, Deserialize, Default)]\n#[serde(rename_all = \"kebab-case\", deny_unknown_fields)]\npub struct Lamp { pub name: String, #[serde(default)] pub on_wall: bool, #[serde(default = \"one\")] pub power: f32, #[serde(rename = \"at\")] pub place: Option<[f32; 3]> }\nfn one() -> f32 { 1.0 }\npub fn read(s: &str) -> Result<Vec<Lamp>, String> { serde_json::from_str(s).map_err(|e| e.to_string()) }\n#[derive(Deserialize)]\npub struct Odd { #[serde(flatten)] pub lamp: Lamp }\n");
    let p = Program::make(&Types::new(&w), false);
    let left: Vec<String> = (0..w.items.len()).filter(|i| !p.kept.contains(i)).map(|i| format!("{}: {:?} {:?}", w.items[i].name, p.done[i].gaps, p.out.get(&i))).collect();
    assert!(left.is_empty(), "{}", left.join("\n"));
    let t = text(&w, "Lamp").unwrap();
    for part in ["as data names \"kebab-case\"", "on_wall: bool = false", "power: f32 = one()", "place as \"at\": v3?"] {
        assert!(t.contains(part), "{part}: {t}");
    }
    assert!(!t.contains("open") && text(&w, "read").unwrap().contains("read_json"));
    assert!(!text(&w, "Odd").unwrap().contains("as data"));
}
/// Every rule for strings, maps and reasons, compared with the Rust that it stands for
#[test]
fn strings_maps_and_reasons_give_the_same() {
    all_the_same("words", ONE, include_str!("../shadow/words.rs"));
}
#[test]
fn json_and_what_borrows_give_the_same() {
    let deps = format!("{ONE}serde = {{ version = \"1\", features = [\"derive\"] }}\nserde_json = {{ version = \"1\", features = [\"float_roundtrip\"] }}\n");
    all_the_same("loose", &deps, include_str!("../shadow/loose.rs"));
}
#[test]
fn paths_and_durations_give_the_same() {
    all_the_same("paths", ONE, include_str!("../shadow/paths.rs"));
}
/// Rust cuts and compares paths by their names, a string by its letters
#[test]
fn a_path_is_not_cut_like_a_string() {
    let w = world("cut", "use std::path::Path;\npub fn rel(p: &Path, root: &Path) -> String { p.strip_prefix(root).unwrap_or(p).display().to_string() }\npub fn below(p: &Path, root: &Path) -> bool { p.starts_with(root) }\npub fn same(p: &Path, q: &Path) -> bool { p == q }\npub fn order(m: &std::collections::BTreeMap<std::path::PathBuf, f32>) -> usize { m.len() }\n");
    for name in ["rel", "below", "same", "order"] {
        assert!(text(&w, name).is_none(), "{name}");
    }
}
#[test]
fn files_and_time_become_acts() {
    let w = world("files", include_str!("../shadow/files.rs"));
    let p = Program::make(&Types::new(&w), false);
    let left: Vec<String> = (0..w.items.len()).filter(|i| !p.kept.contains(i)).map(|i| format!("{}: {:?} {:?} {}", w.items[i].name, p.done[i].gaps, p.out.get(&i), p.done[i].text)).collect();
    assert!(left.is_empty(), "{}", left.join("\n"));
    for name in ["load", "keep", "timed", "through", "clean", "stamp", "fresh"] {
        assert!(text(&w, name).unwrap().contains(&format!("act {name}(")), "{name}");
    }
    assert!(text(&w, "words").unwrap().starts_with("value "));
}
fn all_the_same(what: &str, toml: &str, code: &str) {
    let dir = std::env::temp_dir().join(format!("kin-from-rust-{}-{what}", std::process::id()));
    let (root, copy) = (dir.join("root"), dir.join("copy"));
    for (name, text) in [("one/Cargo.toml", toml), ("one/src/lib.rs", code)] {
        for to in [&root, &copy] {
            std::fs::create_dir_all(to.join(name).parent().unwrap()).unwrap();
            std::fs::write(to.join(name), text).unwrap();
        }
    }
    let w = World::read(&[root.clone()]);
    let ts = Types::new(&w);
    let p = Program::make(&ts, false);
    let left: Vec<String> = (0..w.items.len()).filter(|i| !p.kept.contains(i) && !(matches!(w.items[*i].what, crate::world::What::Impl { .. }) && p.done[*i].gaps.is_empty() && p.done[*i].text.is_empty())).map(|i| format!("{}: {:?} {:?}", w.items[i].name, p.done[i].gaps, p.out.get(&i))).collect();
    assert!(left.is_empty(), "{}", left.join("\n"));
    let on = crate::shadow::write(&ts, &p, &root, &copy, &Default::default());
    let log = dir.join("log");
    let ok = std::process::Command::new(env!("CARGO")).args(["test", "--offline", "-q"]).current_dir(copy.join("one")).env("KIN_COMPARE_LOG", &log).env("CARGO_TARGET_DIR", dir.join("target")).output().unwrap();
    assert!(ok.status.success(), "{}{}", String::from_utf8_lossy(&ok.stdout), String::from_utf8_lossy(&ok.stderr));
    let log = std::fs::read_to_string(log).unwrap();
    let bad: Vec<String> = log.lines().filter(|l| l.starts_with("bad")).map(|l| format!("{} {l}", w.items[l.split('\t').nth(1).unwrap().parse::<usize>().unwrap()].name)).collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    for i in on {
        assert!(log.lines().any(|l| l.starts_with(&format!("good\t{i}\t"))), "{} was not compared", w.items[i].name);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
/// The whole way: a copy whose tests compare, and one that was made wrong on purpose
#[test]
fn a_wrong_answer_is_found() {
    let dir = std::env::temp_dir().join(format!("kin-from-rust-{}-compare", std::process::id()));
    let (root, copy) = (dir.join("root"), dir.join("copy"));
    let files = [
        ("one/Cargo.toml", ONE),
        ("one/src/lib.rs", "pub fn total(v: &[f32], k: f32) -> f32 {\n    let mut s = 0.0;\n    for x in v { s += x * k; }\n    s\n}\n#[test]\nfn runs() { total(&[1.0, 2.5], 3.0); }\n"),
    ];
    for (name, text) in files {
        for to in [&root, &copy] {
            std::fs::create_dir_all(to.join(name).parent().unwrap()).unwrap();
            std::fs::write(to.join(name), text).unwrap();
        }
    }
    let w = World::read(&[root.clone()]);
    let ts = Types::new(&w);
    let on = crate::shadow::write(&ts, &Program::make(&ts, false), &root, &copy, &Default::default());
    assert_eq!(on.len(), 1);
    let run = |name: &str| {
        let log = dir.join(name);
        let ok = std::process::Command::new(env!("CARGO")).args(["test", "--offline", "-q"]).current_dir(copy.join("one")).env("KIN_COMPARE_LOG", &log).env("CARGO_TARGET_DIR", dir.join("target")).output().unwrap();
        assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
        std::fs::read_to_string(log).unwrap()
    };
    let right = run("right.log");
    assert!(right.contains("good\t") && !right.contains("bad\t"), "{right}");
    let lib = copy.join("one/src/lib.rs");
    let text = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, text.replace("s += x * k;", "s += x * k + 0.001;")).unwrap();
    assert!(run("wrong.log").contains("bad\t"));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn a_trait_goes_with_the_shapes_that_have_it() {
    let w = world("trait", "use std::sync::Arc;\npub trait Ground { fn height(&self, x: f32) -> f32; fn slope(&self, x: f32) -> f32 { self.height(x + 1.0) - self.height(x) } fn sink(&mut self, by: f32); }\npub struct Flat { pub level: f32 }\npub struct Hill { pub top: f32, pub marks: Arc<Vec<f32>> }\nimpl Ground for Flat { fn height(&self, _x: f32) -> f32 { self.level } fn sink(&mut self, by: f32) { self.level -= by; } }\nimpl Ground for Hill { fn height(&self, x: f32) -> f32 { self.top - x * self.marks[0] } fn sink(&mut self, by: f32) { self.top -= by; } }\npub fn known(h: &Hill) -> f32 { h.height(1.0) + h.slope(2.0) }\npub fn mean(g: &dyn Ground, n: usize) -> f32 { let mut s = 0.0; for i in 0..n { s += g.height(i as f32); } s / n as f32 }\npub fn any<G: Ground>(g: &mut G) -> f32 { g.sink(0.5); g.slope(0.0) }\npub fn all(v: &[Box<dyn Ground>]) -> f32 { v.iter().map(|g| g.height(0.0)).sum() }\npub fn both(f: &Flat, top: f32) -> f32 { let h = Hill { top, marks: Arc::new(vec![1.0]) }; mean(f, 3) + mean(&h, 3) }\n");
    for n in ["Ground", "Flat", "Hill", "known", "mean", "any", "all", "both"] {
        assert!(text(&w, n).is_some(), "{n}");
    }
    assert!(text(&w, "Hill").unwrap().contains("Arc<[f32]>") && text(&w, "known").unwrap().contains("h.slope(2.0)"));
}
#[test]
fn what_becomes_text_is_text() {
    let w = world("into", "pub fn say(what: impl Into<String>, k: usize) -> String { let w: String = what.into(); format!(\"{w}{k}\") }\npub fn two(a: &str) -> String { say(a, 1) + &say(format!(\"{a}!\"), 2) }\n");
    assert!(text(&w, "say").is_some() && text(&w, "two").is_some());
}
#[test]
fn traits_and_what_many_hold_give_the_same() {
    all_the_same("traits", "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[dependencies]\n", r#"use std::sync::Arc;
pub trait Ground {
    fn height(&self, x: f32) -> f32;
    fn slope(&self, x: f32) -> f32 { self.height(x + 1.0) - self.height(x) }
    fn sink(&mut self, by: f32);
}
#[derive(Clone)]
pub struct Flat { pub level: f32 }
#[derive(Clone)]
pub struct Hill { pub top: f32, pub marks: Arc<Vec<f32>>, pub name: Arc<str> }
impl Ground for Flat {
    fn height(&self, _x: f32) -> f32 { self.level }
    fn sink(&mut self, by: f32) { self.level -= by; }
}
impl Ground for Hill {
    fn height(&self, x: f32) -> f32 { self.top - x * self.marks[0] }
    fn sink(&mut self, by: f32) { self.top -= by; }
    fn slope(&self, x: f32) -> f32 { x * 0.5 + self.marks[1] }
}
fn mean(g: &dyn Ground, n: usize) -> f32 { let mut s = 0.0; for i in 0..n { s += g.height(i as f32) + g.slope(0.5); } s / n as f32 }
pub fn both(f: &Flat, h: &Hill, n: usize) -> f32 { mean(f, n) * 3.0 + mean(h, n) + f.slope(1.0) + h.slope(3.0) }
pub fn lower(h: &mut Hill, by: f32) -> usize { h.sink(by); h.name.len() }
pub fn made(top: f32, marks: &Arc<Vec<f32>>) -> Hill { Hill { top, marks: Arc::clone(marks), name: "hill".into() } }
fn put(what: impl Into<String>, k: usize) -> String { let w: String = what.into(); format!("{w}{k}") }
pub fn said(what: &str, k: usize) -> String { put(what, k) + &put(format!("{what}!"), k) }
#[test]
fn all() {
    let m = Arc::new(vec![0.3, 0.7]);
    let mut h = made(2.0, &m);
    assert_eq!(lower(&mut h, 0.25), 4);
    Flat { level: 1.0 }.sink(0.5);
    assert!(both(&Flat { level: 1.5 }, &h, 5) > 0.0);
    assert_eq!(said("a", 2), "a2a!2");
}
"#);
}
