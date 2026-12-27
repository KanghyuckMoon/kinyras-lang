//! Traits: what is wrong with one is said, and exported Rust fills in a trait that the program around it already has.
use kinyras::{run, rust_out};
use std::process::Command;

fn refused(text: &str, code: &str, say: &str) {
    let e = run::parse(&[run::Source { name: "a.kin".into(), text: text.into() }]).err().unwrap_or_else(|| panic!("{text} was accepted"));
    assert!(e.contains(code) && e.contains(say), "{text}\n{e}");
}

#[test]
fn mistakes_are_told() {
    let base = "trait Ground { value height(&self, x: f32) -> f32; value sink(&mut self, by: f32) { } }\nvalue Flat { level: f32, }\n";
    let good = "impl Ground for Flat { value height(&self, x: f32) -> f32 { self.level } }\n";
    assert!(run::parse(&[run::Source { name: "a.kin".into(), text: format!("{base}{good}") }]).is_ok());
    for (rest, code, say) in [
        ("impl Ground for Flat { }", "K058", "value height(self, f32) -> f32 { .. }"),
        ("impl Ground for Flat { value height(&self, x: int) -> f32 { self.level } }", "K058", "height(self, f32) -> f32"),
        ("impl Ground for Flat { value height(&mut self, x: f32) -> f32 { self.level } }", "K058", "height(self, f32) -> f32"),
        ("impl Ground for Flat { value height(&self, x: f32) -> f32 { self.level } value depth(&self) -> f32 { 1.0 } }", "K058", "no method `depth`"),
        ("impl Ground for Flat { value height(&self, x: f32) -> f32 { self.level } }\nimpl Ground for Flat { value height(&self, x: f32) -> f32 { self.level } }", "K007", "twice"),
        ("impl Grund for Flat { }", "K005", "did you mean `Ground`"),
        ("impl Ground for Flet { }", "K005", "did you mean `Flat`"),
        ("impl Ground { value more(&self) -> f32 { 1.0 } }", "K005", "write the method in the trait"),
    ] {
        refused(&format!("{base}{rest}"), code, say);
    }
    refused("trait Same { value like(&self, other: &Same) -> bool; }", "K058", "different shapes");
    refused("trait Out as rust \"a::Out\" { value name() -> str; }", "K058", "no `self`");
    refused(&format!("{base}{good}value f(g: Ground) -> f32 {{ g.level }}"), "K0", "level");
    refused("trait Out as rust \"a::Out\" { value fill(&mut self, out: &mut [f32]); }\nvalue One { x: f32, }\nimpl Out for One { value fill(&mut self, out: &mut [f32]) { push(&mut out, self.x); } }", "K058", "how many items `out` has");
    refused("value more(v: &mut [f32]) { push(&mut v, 1.0); }\ntrait Out as rust \"a::Out\" { value fill(&mut self, out: &mut [f32]); }\nvalue One { x: f32, }\nimpl Out for One { value fill(&mut self, out: &mut [f32]) { more(&mut out); } }", "K058", "how many items `out` has");
}

#[test]
fn parts_at_the_same_time_do_not_change_what_is_outside() {
    for (body, code, say) in [
        ("var n = 0; let t = par({ n += 1; n }, 2); t.0", "K040", "changes `n`"),
        ("let t = par({ if len(xs) > 1 { return 1; } 1 }, 2); t.0", "K040", "returns from the middle"),
        ("let t = par(1); 0", "K036", "two or more"),
        ("var v = xs; let t = par(1, push(&mut v, 1)); t.0", "K031", "no value"),
    ] {
        refused(&format!("value f(xs: [int]) -> int {{ {body} }}"), code, say);
    }
    refused("act f() -> int { let t = par(clock(), 2); t.0 }", "K040", "files or the clock");
    // a value of the program with this name comes first
    assert!(run::parse(&[run::Source { name: "a.kin".into(), text: "value par(a: int, b: int) -> int { a + b }\nvalue f() -> int { par(1, 2) }".into() }]).is_ok());
}

#[test]
fn what_is_shared_does_not_change() {
    let base = "value Wave { at: [f32], }\nvalue Clip { wave: Arc<Wave>, }\n";
    refused(&format!("{base}value f(c: Clip) -> f32 {{ var d = c; d.wave.at[0] = 1.0; d.wave.at[0] }}"), "K037", "cannot be changed");
    refused(&format!("{base}value f(c: Clip) -> f32 {{ var d = c; push(&mut d.wave.at, 1.0); d.wave.at[0] }}"), "K037", "");
    refused("value Wave as data { at: Arc<[f32]>, }", "K0", "files cannot hold Arc<[f32]>");
    refused(&format!("{base}value f(c: &Clip) -> &Wave {{ let d = Clip {{ wave: c.wave }}; &d.wave }}"), "K056", "");
}

#[test]
fn exported_checks_pass() {
    for name in ["trait", "sides", "shared"] {
        let files = run::sources(&[format!("tests/ok/{name}.kin")]).unwrap();
        let dir = std::env::temp_dir().join(format!("kin-ok-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, exe) = (dir.join("out.rs"), dir.join(format!("out{}", std::env::consts::EXE_SUFFIX)));
        std::fs::write(&src, rust_out::export(&run::parse(&files).unwrap(), true, false)).unwrap();
        let made = Command::new("rustc").args(["--test", "--edition", "2024", "-C", "overflow-checks=on", "-o"]).args([&exe, &src]).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let ran = Command::new(&exe).output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

const HOST: &str = r#"
trait Source as rust "crate::host::Source" {
    value render(&mut self, out: &mut [f32]) -> bool;
    value skip(&mut self, frames: usize) -> bool {
        var n = frames;
        var on = true;
        while on && n > 0 { let k = min(n, 4); var bits = [0.0; k]; on = self.render(&mut bits); n -= k; }
        on
    }
    value set(&mut self, v: f32) { }
    value left(&self) -> usize { 0 }
}
value Ramp { at: f32, }
value Gone { left: int, seen: [int], }
value fill(out: &mut [f32], x: &mut f32) { for i in 0..len(out) { x += 1.0; out[i] += x; if out[i] > 1000.0 { out[i] = 0.0; } if out[i] > 2000.0 { out[i] = 0.0; } if out[i] > 3000.0 { out[i] = 0.0; } } }
impl Source for Ramp { value render(&mut self, out: &mut [f32]) -> bool { fill(&mut out, &mut self.at); true } value set(&mut self, v: f32) { self.at = v; } }
impl Source for Gone { value render(&mut self, out: &mut [f32]) -> bool { push(&mut self.seen, len(out)); reverse(&mut out); for mut x in out { x *= 0.5; } self.left -= len(out); self.left > 0 } value left(&self) -> usize { max(0, self.left) } }
check without_the_host {
    var r = Ramp { at: 0.0 };
    must r.skip(6) && r.at == 6.0;
    var xs = [0.0; 5];
    r.render(&mut xs);
    must xs == [7.0, 8.0, 9.0, 10.0, 11.0];
    var g = Gone { left: 5, seen: [] };
    must !g.skip(9) && g.seen == [4, 4] && g.left() == 0;
}
"#;
const AROUND: &str = r#"
#[path = "made.rs"] pub mod made;
pub mod host { pub trait Source: Send { fn render(&mut self, out: &mut [f32]) -> bool; fn skip(&mut self, n: usize) -> bool; fn set(&mut self, _v: f32) {} fn left(&self) -> usize; } }
#[test] fn the_host_uses_them() {
    let mut all: Vec<Box<dyn host::Source>> = vec![Box::new(made::Ramp { at: 1.0 }), Box::new(made::Gone { left: 100, seen: vec![] })];
    let mut out = [0f32; 3];
    for s in &mut all { assert!(s.render(&mut out)); s.skip(5usize); s.set(2.0); }
    assert_eq!((out, all[0].left(), all[1].left()), ([2.0, 1.5, 1.0], 0usize, 92usize));
}
"#;

#[test]
fn exported_rust_fills_in_a_trait_of_the_host() {
    let files = [run::Source { name: "a.kin".into(), text: HOST.into() }];
    let plain = rust_out::export_plain(&files, true, false).unwrap();
    assert!(plain.contains("impl crate::host::Source for Ramp {") && !plain.contains("enum Source"), "{plain}");
    for (name, text) in [("fast", rust_out::export(&run::parse(&files).unwrap(), true, false)), ("plain", plain)] {
        let dir = std::env::temp_dir().join(format!("kin-host-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, exe) = (dir.join("main.rs"), dir.join(format!("out{}", std::env::consts::EXE_SUFFIX)));
        std::fs::write(dir.join("made.rs"), &text).unwrap();
        std::fs::write(&src, AROUND).unwrap();
        let made = Command::new("rustc").args(["--test", "--edition", "2024", "-o"]).args([&exe, &src]).output().unwrap();
        assert!(made.status.success(), "{}\n{text}", String::from_utf8_lossy(&made.stderr));
        let ran = Command::new(&exe).output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
