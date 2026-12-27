//! Recomputing only what changed: what is rerun, what is skipped, and that the store never gives a wrong answer.
use kinyras::memo::Mode;
use kinyras::rt::{List, Outside, World};
use kinyras::run::{self, Source};
use kinyras::store::Store;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Only one program can be loaded per process, so the tests run one at a time
static ONE: Mutex<()> = Mutex::new(());
fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
/// Names of the steps that were run, and the failed checks
fn go(text: &str, store: &Arc<Store>, version: u128, outside: &[(&str, Outside)]) -> (Vec<String>, Vec<String>) {
    let files = vec![Source { name: "std.kin".into(), text: run::STD.into() }, Source { name: "t.kin".into(), text: text.into() }];
    let l = run::load_with(files, outside, Mode::On, version, store.clone()).unwrap_or_else(|e| panic!("{e}"));
    let bad = l.checks("").into_iter().filter_map(|o| o.bad.map(|b| format!("{}: {b}", o.name))).collect();
    let mut ran: Vec<String> = l.memo.timed.lock().unwrap().iter().map(|x| l.program.funcs[x.0].name.clone()).collect();
    ran.sort();
    (ran, bad)
}
fn ran(text: &str, store: &Arc<Store>) -> Vec<String> {
    let (r, bad) = go(text, store, 1, &[]);
    assert!(bad.is_empty(), "{bad:?}");
    r
}
const BASE: &str = "
value Plan { size: f32, count: int = 3, }
value plan() -> Plan { Plan { size: 2.0 } }
value rows(p: Plan) -> [f32] { [for i in 0..p.count { p.size * f32(i) }] }
value total(v: [f32]) -> f32 { sum(for x in v { x }) }
check it_adds_up { must total(rows(plan)) == 6.0; }
check it_counts { must len(rows(plan)) == 3; }
";
fn none() -> Vec<String> {
    Vec::new()
}

#[test]
fn only_what_changed_runs_again() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    assert_eq!(ran(BASE, &s), ["it_adds_up", "it_counts", "plan", "rows", "total"]);
    assert_eq!(ran(BASE, &s), none());
    // only lines moved and comments changed
    assert_eq!(ran(&format!("// a comment\n\n{BASE}"), &s), none());
    // an edit that gives the same answer stops there
    assert_eq!(ran(&BASE.replace("p.size * f32(i)", "f32(i) * p.size"), &s), ["rows"]);
    // a different answer goes on to whoever reads it
    let (r, bad) = go(&BASE.replace("p.size * f32(i)", "p.size * f32(i + 1)"), &s, 1, &[]);
    // a failed check did not finish, so it is not recorded as run
    assert_eq!(r, ["it_counts", "rows", "total"]);
    assert!(bad.len() == 1 && bad[0].starts_with("it_adds_up"), "{bad:?}");
    // undoing the edit makes the earlier record match again
    assert_eq!(ran(BASE, &s), none());
}

#[test]
fn a_new_field_at_its_default_changes_nothing() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    ran(BASE, &s);
    let more = BASE.replace("count: int = 3,", "count: int = 3, lift: f32 = 0.0,");
    assert_eq!(ran(&more, &s), none());
    // the value that reads the field is rerun, gives the same answer, and it stops
    let read = more.replace("p.size * f32(i)", "p.size * f32(i) + p.lift");
    assert_eq!(ran(&read, &s), ["rows"]);
    // when the default changes, the value that reads the field is rerun
    let (r, bad) = go(&read.replace("lift: f32 = 0.0", "lift: f32 = 1.0"), &s, 1, &[]);
    assert!(r.contains(&"rows".into()) && bad.len() == 1, "{r:?} {bad:?}");
    let (r, bad) = go(&BASE.replace("count: int = 3", "count: int = 4"), &s, 1, &[]);
    assert!(r.contains(&"rows".into()) && bad.len() == 2, "{r:?} {bad:?}");
}

#[test]
fn how_a_shape_lies_in_a_file_counts() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let t = "value A as data { n: int = 1, m as \"k\": int? omit, }
value text -> str { \"{\\\"k\\\": 5}\" }
value a(t: str) -> A! kept { read_json(t) }
check n_is_one { let Ok(x) = a(text) else { must false; return; }; must x.n == 1; }
check m_is_five { let Ok(x) = a(text) else { must false; return; }; must x.m == Some(5); }";
    assert_eq!(ran(t, &s), ["a", "m_is_five", "n_is_one"]);
    assert_eq!(ran(t, &s), none());
    for (from, to, fails) in [("as \"k\"", "as \"j\"", 2), ("n: int = 1", "n: int = 2", 1), ("m as \"k\": int? omit", "m: int? omit", 2)] {
        let (r, bad) = go(&t.replace(from, to), &s, 1, &[]);
        assert!(r.contains(&"a".into()) && bad.len() == fails, "{to}: {r:?} {bad:?}");
    }
    let (_, bad) = go(&t.replace("as data {", "as data open {").replace("as \"k\"", "as \"j\""), &s, 1, &[]);
    assert!(bad.len() == 1 && bad[0].starts_with("m_is_five"), "{bad:?}");
}

#[test]
fn only_the_fields_that_are_read_count() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let t = "value P { a: int, b: int, c: int = 0, }
value first(p: P) -> int { sum(for i in 0..p.a { i }) }
value second(p: P) -> int { sum(for i in 0..p.b { i }) }
value both(p: P) -> int { let q = p; first(q) + second(q) + sum(for i in 0..1 { i }) }
check ok { must both(P { a: 3, b: 4 }) == 9; }";
    ran(t, &s);
    assert_eq!(ran(&t.replace("b: 4 }) == 9", "b: 5 }) == 13"), &s), ["both", "ok", "second"]);
    assert_eq!(ran(&t.replace("b: 4 }", "b: 4, c: 8 }"), &s), ["ok"]);
    // when a called step starts to read a new field, the caller sees that field too
    let more = t.replace("0..p.b { i })", "0..p.b { i }) + p.c");
    assert_eq!(go(&more.replace("b: 4 }", "b: 4, c: 8 }"), &s, 1, &[]).1.len(), 1);
}

#[test]
fn a_changed_reader_does_not_revive_the_wrong_call() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    // first only x is read, then only y. The bytes read are 7 both times
    let t = |f: &str, call: &str, want: &str| format!("value left(x: int) -> int {{ {} + sum(for i in 0..2 {{ 0 }}) }}
value right(y: int) -> int {{ {} + sum(for i in 0..2 {{ 0 }}) }}
value both(x: int, y: int) -> int {{ left(x) * 100 + right(y) + sum(for i in 0..2 {{ 0 }}) }}
check ok {{ must both({call}) == {want}; }}", if f == "x" { "min(x, 1)" } else { "1" }, if f == "x" { "3" } else { "min(y, 3)" });
    ran(&t("x", "7, 3", "103"), &s);
    ran(&t("y", "9, 7", "103"), &s);
    ran(&t("x", "2, 2", "103"), &s);
    ran(&t("y", "3, 2", "102"), &s);
}

#[test]
fn lent_values_come_back_changed() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let t = "value grow(n: int, id: &mut int, out: &mut [int]) -> int { for i in 0..n { id += 1; push(&mut out, id * 10); } len(out) }
value all(n: int) -> [int] { var id = 5; var v: [int] = [1]; let k = grow(n, &mut id, &mut v); push(&mut v, id); push(&mut v, k); v }
check ok { let v = all(2); must len(v) == 5; must v[1] == 60 && v[2] == 70 && v[3] == 7 && v[4] == 3; must sum(for x in v { x }) == 141; }";
    ran(t, &s);
    assert_eq!(ran(&t.replace("push(&mut v, k); v }", "push(&mut v, k + 0); v }"), &s), ["ok"]); // `all` is small, so it is inlined where it is called
}

#[test]
fn equality_sees_fields_nobody_wrote() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let t = "value P { a: int, b: int = 0, }
value same(n: int) -> bool { var x = 0; for i in 0..n { x += i; } P { a: x, b: 5 } == P { a: x } }
check differ { must !same(3); }";
    ran(t, &s);
    let (_, bad) = go(&t.replace("b: int = 0", "b: int = 5"), &s, 1, &[]);
    assert_eq!(bad.len(), 1);
}

#[test]
fn a_failing_check_fails_every_time_and_says_the_same() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let t = BASE.replace("== 6.0", "== 7.0");
    let a = go(&t, &s, 1, &[]).1;
    assert_eq!((a.len(), &a), (1, &go(&t, &s, 1, &[]).1));
}

static MADE: AtomicUsize = AtomicUsize::new(0);
static SHELF: Mutex<Vec<f32>> = Mutex::new(Vec::new());
/// An outside thing: its number is the order it was made in, so it differs on every run
fn outside(add: f32) -> Vec<(&'static str, Outside)> {
    vec![
        ("grid", Arc::new(|_: &World, a: &[*const u8], out: *mut u8| unsafe {
            let l = a[0].cast::<List>().read_unaligned();
            let mut v = SHELF.lock().unwrap();
            v.push((0..l.len as usize).map(|i| l.ptr.cast::<f32>().add(i).read_unaligned()).sum());
            MADE.fetch_add(1, Ordering::Relaxed);
            out.cast::<i64>().write_unaligned(v.len() as i64 - 1);
            Ok(())
        })),
        ("at", Arc::new(move |_: &World, a: &[*const u8], out: *mut u8| unsafe {
            let k = a[0].cast::<i64>().read_unaligned();
            out.cast::<f32>().write_unaligned(SHELF.lock().unwrap()[k as usize] + a[1].cast::<f32>().read_unaligned() + add);
            Ok(())
        })),
    ]
}
#[test]
fn outside_things_are_known_by_how_they_were_made() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let t = "value Grid { outside: int, }
value grid(v: [f32]) -> Grid { }
way grid.rust outside;
value at(g: Grid, x: f32) -> f32 { }
way at.rust outside;
value given() -> [f32] { [for i in 0..4 { f32(i) }] }
value read(g: Grid, n: int) -> f32 { sum(for i in 0..n { at(g, f32(i)) }) }
check it_reads { must read(grid(given), 2) == 13.0; }";
    let run = |t: &str, v, add| {
        let old = MADE.load(Ordering::Relaxed);
        SHELF.lock().unwrap().push(1e9);
        let (r, bad) = go(t, &s, v, &outside(add));
        (r, bad.len(), MADE.load(Ordering::Relaxed) - old)
    };
    assert_eq!(run(t, 1, 0.0).1, 0);
    assert_eq!(run(t, 1, 0.0), (none(), 0, 0));
    // when only the reader changes, the outside thing is made again and passed on
    assert_eq!(run(&t.replace("at(g, f32(i))", "at(g, f32(i)) * 1.0"), 1, 0.0), (vec!["read".into()], 0, 1));
    // when the version of the outside values changes, everything is rerun
    let (r, bad, _) = run(t, 2, 1.0);
    assert!(r.contains(&"read".into()) && bad == 1);
}

#[test]
fn numbers_of_outside_things_stay_hidden() {
    let _g = alone();
    for body in ["g.outside == 0", "g == g", "Grid { outside: 1 } == g"] {
        let text = format!("value Grid {{ outside: int, }}\nvalue f(g: Grid) -> bool {{ for i in 0..1 {{ }} {body} }}");
        let files = vec![Source { name: "std.kin".into(), text: run::STD.into() }, Source { name: "t.kin".into(), text }];
        assert!(run::parse(&files).is_err_and(|e| e.contains("K039")), "{body}");
    }
}

/// A value called inside a loop is a step too if it is `kept`. A big list is stored once, and survives a trip through the file
#[test]
fn kept_values_in_loops_and_big_lists() {
    let _g = alone();
    let text = "
value many() -> [int] { [for i in 0..5000 { i * 7 }] }
value part(v: [int], k: int) -> [int] kept { [for x in v { x + k }] }
value all_parts(v: [int]) -> int { var s = 0; for k in 0..4 { let p = part(v, k); s += p[4999] + len(p); } s }
check big { must all_parts(many) == 4 * (4999 * 7 + 5000) + 6; }
";
    let dir = std::env::temp_dir().join(format!("kin-big-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let s: Arc<Store> = Store::open(&dir).unwrap().into();
    assert_eq!(ran(text, &s).iter().filter(|n| *n == "part").count(), 4);
    s.save().unwrap();
    let bytes: u64 = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum();
    assert!((160_000..170_000).contains(&bytes), "only four different lists should be stored: {bytes}");
    let again = || -> Arc<Store> { Store::open(&dir).unwrap().into() };
    assert_eq!(ran(text, &again()), none());
    // editing only the caller leaves the steps alone
    assert_eq!(ran(&text.replace("var s = 0", "var s = 1").replace("+ 6;", "+ 7;"), &again()), ["all_parts", "big"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_store_is_no_store() {
    let _g = alone();
    let dir = std::env::temp_dir().join(format!("kin-skip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let open = || -> Arc<Store> { Store::open(&dir).unwrap().into() };
    let s = open();
    let all = ran(BASE, &s);
    s.save().unwrap();
    assert_eq!(ran(BASE, &open()), none());
    let pack = std::fs::read_dir(&dir).unwrap().flatten().next().unwrap().path();
    let good = std::fs::read(&pack).unwrap();
    // a half-written file, and one with a changed byte
    for cut in (0..good.len()).step_by(97) {
        std::fs::write(&pack, &good[..cut]).unwrap();
        ran(BASE, &open());
        let mut b = good.clone();
        b[cut] ^= 1;
        std::fs::write(&pack, &b).unwrap();
        ran(BASE, &open());
    }
    std::fs::write(&pack, &good[..10]).unwrap();
    assert_eq!(ran(BASE, &open()), all);
    // when there are many files they are gathered into one, and it still matches
    std::fs::write(&pack, &good).unwrap();
    for i in 0..30 {
        let s = open();
        ran(&BASE.replace("== 3; }", &format!("== 3; must total(rows(plan)) > -{i}.0; }}")), &s);
        s.save().unwrap();
    }
    assert!(std::fs::read_dir(&dir).unwrap().count() < 26);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn choices_are_told_apart_when_their_alternatives_change() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let base = "
value Side { Left, Right(int), }
value sides() -> [Side] { [for i in 0..4 { if i % 2 == 0 { Side::Left } else { Side::Right(i) } }] }
value score(v: [Side]) -> int { sum(for x in v { match x { Side::Left => 10, Side::Right(n) => n } }) }
check scored { must score(sides()) == 24; }
";
    assert_eq!(ran(base, &s), ["scored", "score", "sides"].map(String::from).into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
    assert_eq!(ran(base, &s), none());
    // the same tags with other meanings may not reuse an answer
    let swapped = base.replace("Left, Right(int),", "Right(int), Left,");
    assert!(ran(&swapped, &s).contains(&"score".to_string()));
    assert_eq!(ran(&swapped, &s), none());
    assert_eq!(ran(base, &s), none());
    // only one alternative's number changed
    let (r, bad) = go(&base.replace("Side::Right(i)", "Side::Right(i + 1)"), &s, 1, &[]);
    assert!(r.contains(&"score".to_string()) && bad.len() == 1, "{r:?} {bad:?}");
}

#[test]
fn strings_and_maps_are_remembered() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let base = "
value Book { name: str, by: map<str, [int]>, }
value names(n: int) -> [str] { [for i in 0..n { format!(\"n{}\", i % 3) }] }
value counted(v: [str]) -> map<str, int> { var m: map<str, int> = map(); for x in v { or_insert(&mut m, x, 0); m[x] += 1; } m }
value book(v: [str]) -> Book { var b = Book { name: \"a\" + v[0], by: map() }; for (i, x) in enumerate(v) { or_insert(&mut b.by, x, []); push(&mut b.by[x], i); } b }
value one(b: Book, k: str) -> int { len(b.by[k]) + len(b.name) }
value read(s: str) -> int! { let n: int = parse(s)?; Ok(n) }
value add(m: &mut map<str, int>, s: &mut str) { for i in 0..3 { m[format!(\"{s}{i}\")] = len(m); } s += \"!\"; }
check counts { must counted(names(7))[\"n0\"] == 3; }
check books { must one(book(names(7)), \"n1\") == 5; }
check reads { must read(\"12\") == Ok(12) && read(\"x\").is_err(); }
check lends { var m = counted([]); var s = \"k\"; add(&mut m, &mut s); add(&mut m, &mut s); must len(m) == 6 && m[\"k!2\"] == 5 && s == \"k!!\"; }
";
    let r = ran(base, &s);
    assert!(["add", "book", "counted", "names", "lends"].iter().all(|n| r.contains(&n.to_string())), "{r:?}");
    assert_eq!(ran(base, &s), none());
    assert_eq!(ran(&base.replace("\"n{}\", i % 3", "\"{}{}\", \"n\", i % 3"), &s), ["names"]);
    // a value that changes what it was lent comes back from the store with the same changes
    assert_eq!(ran(&base.replace("s == \"k!!\"; }", "s == \"k!!\" && len(m) == 6; }"), &s), ["lends"]);
    // what is not read of the book may change
    let r = ran(&base.replace("push(&mut b.by[x], i)", "push(&mut b.by[x], i * 2)"), &s);
    assert!(r.contains(&"book".to_string()) && !r.contains(&"counted".to_string()), "{r:?}");
    let (r, bad) = go(&base.replace("i % 3", "i % 2"), &s, 1, &[]);
    assert!(r.contains(&"book".to_string()) && bad.len() == 2, "{r:?} {bad:?}");
}

#[test]
fn a_missing_key_and_a_cut_letter_are_told() {
    let _g = alone();
    let s: Arc<Store> = Store::memory().into();
    let (_, bad) = go("value f(k: str) -> int { let m = map([(\"a\", 1)]); m[k] }\nvalue g(n: int) -> str { \"é\"[..n] }\ncheck a { must f(\"a\") == 1; must f(\"b\") == 1; }\ncheck b { must g(2) == \"é\"; must g(1) == \"\"; }\ncheck c { must g(3) == \"\"; }", &s, 1, &[]);
    assert!(bad.len() == 3 && bad[0].contains("no such key") && bad[1].contains("0..1 cuts") && bad[2].contains("do not fit"), "{bad:?}");
}
