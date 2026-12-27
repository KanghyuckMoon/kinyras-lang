//! `for par` without a build: the same answers, records and failures on any number of cores.
use std::path::{Path, PathBuf};
use std::process::Command;

const TEXT: &str = "
value heavy(i: int, n: int) -> int { var s = i; for k in 0..n { s = (s * 1103515245 + 12345) % 2147483648; } s }
value OFF -> [int] { [for par i in 0..40 { heavy(i, 20000) }] }
value third(i: int) -> [int] kept { let k = i % 3; [for j in 0..5 { heavy(k, 10000) + j }] }
value Row { name: str, at: v3, more: [(f64, bool)], }
value rows(n: int) -> [Row] {
    let (off, turn) = (3, [1.0, 2.0, 0.5]);
    var most = [0; 4];
    most[2] = 7;
    [for par i in 0..n {
        if i % 7 == 2 { continue; }
        let v = third(i);
        let inner = [for par j in 0..5 { v[j] + OFF[(i + j) % 40] + off + most[2] }];
        if i % 5 == 0 { return_nothing(i); }
        Row { name: if i % 2 == 0 { \"even\" } else { \"odd\" }, at: turn * f32(i), more: [for x in inner { (f64(x), x % 2 == 0) }] }
    }]
}
value return_nothing(i: int) -> bool { if i == 0 { return true; } false }
value stops(n: int, sound: int) -> [int] { [for par i in 0..n { let h = heavy(i, 2000 * (n - i)); must i < sound; h }] }
value stops_inside(n: int) -> [[int]] { [for par i in 0..n { stops(20 + i, 25) }] }
value many(n: int) -> int { let v = [for par i in 0..n { i * 3 }]; must len(v) == n; must all(for (i, x) in enumerate(v) { x == 3 * i }); last(v) }
value often(n: int) -> int { var s = 0; for k in 0..n { s += many(k % 9 + 1); } s }
check light_items { must many(3000000) == 8999997; must often(20000) == 239979; }
value blame(k: int) -> int kept { let h = heavy(k, 30000); must k != 1; h }
value stops_in_a_step(n: int) -> [int] { [for par i in 0..n { blame(i % 2) }] }
check it_is_in_order { let v = rows(60); must len(v) == 60 - 9; must v[2].at.x == 3.0; must v[3].name == \"even\"; }
";

struct Kin {
    file: PathBuf,
    dir: PathBuf,
}
impl Kin {
    fn new(name: &str) -> Kin {
        let dir = std::env::temp_dir().join(format!("kin-par-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.kin");
        std::fs::write(&file, TEXT).unwrap();
        Kin { file, dir }
    }
    fn go(&self, cores: usize, store: &Path, args: &[&str]) -> (bool, String) {
        let cut = args.iter().position(|a| *a == "--").unwrap_or(args.len());
        let o = Command::new(env!("CARGO_BIN_EXE_kin")).args(&args[..cut]).arg(&self.file).args(&args[cut..]).env("KIN_CORES", cores.to_string()).env("KIN_STORE", store).output().unwrap();
        (o.status.success(), String::from_utf8(o.stdout).unwrap())
    }
}
impl Drop for Kin {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn answers_do_not_depend_on_the_cores() {
    let k = Kin::new("same");
    let ask = ["run", "rows", "--", "200"];
    let (ok, one) = k.go(1, Path::new("off"), &ask);
    assert!(ok && one.len() > 1000, "{one}");
    for n in 0..6 {
        assert_eq!(k.go(4, Path::new("off"), &ask), (true, one.clone()));
        assert_eq!(k.go(2 + n, &k.dir.join(format!("s{n}")), &ask), (true, one.clone()));
    }
}

#[test]
fn the_first_failure_in_order_is_told() {
    let k = Kin::new("fail");
    for (name, args) in [("stops", vec!["60", "17"]), ("stops_inside", vec!["9"]), ("stops_in_a_step", vec!["50"])] {
        let ask = [vec!["run", name, "--"], args].concat();
        let (ok, one) = k.go(1, Path::new("off"), &ask);
        assert!(!ok && one.contains(if name == "stops" { "i = 17" } else if name == "stops_inside" { "n = 26" } else { "k = 1" }), "{one}");
        for n in 0..6 {
            assert_eq!(k.go(4, Path::new("off"), &ask), (false, one.clone()));
            assert_eq!(k.go(4, &k.dir.join(format!("f{n}")), &ask), (false, one.clone()));
        }
    }
}

/// What one number of cores recorded, another finds unchanged: the steps called by the items are recorded in order
#[test]
fn records_do_not_depend_on_the_cores() {
    let k = Kin::new("records");
    for (a, b) in [(4, 1), (1, 4)] {
        let s = k.dir.join(format!("r{a}"));
        assert!(k.go(a, &s, &["check"]).0);
        let (ok, said) = k.go(b, &s, &["check"]);
        assert!(ok && said.contains("steps run: 0"), "{said}");
        // `third` changes but its answers do not, so only its 51 items run and the check and `rows` do not
        let edited = TEXT.replace("heavy(k, 10000) + j", "j + heavy(k, 10000)");
        std::fs::write(&k.file, edited).unwrap();
        let (ok, said) = k.go(b, &s, &["check"]);
        assert!(ok && said.contains("steps run: 51,"), "{said}");
        std::fs::write(&k.file, TEXT).unwrap();
    }
}
