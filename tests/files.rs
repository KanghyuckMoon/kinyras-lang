//! Files and the clock: only an `act` uses them, what an act does is never skipped, and a saved file is always whole.
use kinyras::{run, rust_out, slang_out};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The checks of `tests/ok/files.kin` as tests of exported Rust
#[path = "files/files.rs"]
mod out;

struct Room(PathBuf);
impl Room {
    fn new(name: &str) -> Room {
        let p = std::env::temp_dir().join(format!("kinyras-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Room(p)
    }
    fn file(&self, name: &str, text: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_str().unwrap().into()
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn kin(args: &[&str], store: &str) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_kin")).args(args).env("KIN_STORE", store).output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
}
fn parsed(text: &str) -> Result<kinyras::check::Program, String> {
    let mut files = run::sources(&[]).unwrap();
    files.push(run::Source { name: "a.kin".into(), text: text.into() });
    run::parse(&files)
}

/// `KIN_WRITE=1 cargo test --test files` writes the file again.
#[test]
fn the_exported_file_is_up_to_date() {
    let files = run::sources(&["tests/ok/files.kin".into()]).unwrap();
    let now = rust_out::export(&run::parse(&files).unwrap(), true, false);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/files.rs");
    if std::env::var_os("KIN_WRITE").is_some() {
        std::fs::write(path, &now).unwrap();
    }
    assert!(std::fs::read_to_string(path).unwrap().replace("\r\n", "\n") == now, "{path} is old");
}

#[test]
fn a_value_cannot_use_files_or_the_clock() {
    for (text, code) in [
        ("value f(p: str) -> str! { read_text(p) }", "K057"),
        ("value f -> f64 { clock() }", "K057"),
        ("act g() -> f64 { clock() } value f(x: f64) -> f64 { x + g() }", "K057"),
        ("act g(x: f64) -> f64 { clock() + x } value f(x: f64) -> f64 { g(x) }", "K057"),
        // through a value that is written out where it is called, and one that takes `any`
        ("value h(g: any) -> any { g(1.0) } value f(x: f64) -> f64 { h(|y| clock()) }", "K057"),
        ("value h(x: any) -> any { x + clock() } act f(x: f64) -> f64 { h(x) }", "K057"),
        ("value A { at: f64 = clock() } value f(x: f64) -> f64 { A {}.at + x }", "K057"),
        ("act f(p: str) -> str! kept { read_text(p) }", "K041"),
        ("act f(p: str) -> str! kept 8 { read_text(p) }", "K041"),
        ("act f(ps: [str]) -> [bool] { [for par p in ps { is_file(p) }] }", "K040"),
        ("act g(p: str) -> bool { is_file(p) } act f(ps: [str]) -> [bool] { [for par p in ps { g(p) }] }", "K040"),
        ("act f -> f64 { clock() }", "K002"),
        ("act f() -> f64 { clock() } check c { must f(1) > 0.0; }", "K036"),
    ] {
        let e = parsed(text).err().expect(text);
        assert!(e.contains(code), "{text}: {e}");
    }
    // an act may hand its files to a value that takes an expression
    parsed("value h(g: any, at: any) -> any { g(at) } act f(x: f64) -> f64 { h(|y| clock() + y, x) }").unwrap();
    let p = parsed("act f(x: f64) -> f64 { clock() + x }").unwrap();
    assert!(rust_out::export_live(&p, &["f"]).is_err() && rust_out::export_plug(&p, &["f"]).is_err() && slang_out::export(&p, &["f"], "").is_err());
}

#[test]
fn what_an_act_does_is_never_skipped() {
    let r = Room::new("again");
    let data = r.file("data.txt", "1 2 3");
    let source = r.file("a.kin", "value total(t: str) -> int! { var s = 0; for w in split_whitespace(t) { let n: int = parse(w)?; s += n; } Ok(s) }
act total_of(path: str) -> int! { total(read_text(path)?) }
check c { must total_of(unwrap(env_var(\"KIN_TEST_DATA\"))) == Ok(6); }");
    let store = r.0.join("store");
    let go = || {
        let o = Command::new(env!("CARGO_BIN_EXE_kin")).args(["check", &source]).env("KIN_STORE", &store).env("KIN_TEST_DATA", &data).output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let (ok, said) = go();
    assert!(ok && said.contains("steps run: 1"), "{said}");
    // the file is read again, and what is computed from it is not computed again
    let (ok, said) = go();
    assert!(ok && said.contains("steps run: 0, skipped as unchanged: 1"), "{said}");
    std::fs::write(&data, "1 2 4").unwrap();
    let (ok, said) = go();
    assert!(!ok && said.contains("steps run: 1, skipped as unchanged: 0"), "{said}");
}

/// A program is killed while it saves the same file again and again. What it leaves is always one of the texts, whole
#[test]
fn a_saved_file_is_whole_when_the_program_is_killed() {
    let r = Room::new("killed");
    let source = r.file("a.kin", "act go(path: str, how: str) -> int! {
    var n = 0;
    while true {
        let s = repeat(char(97 + n % 26), 3000000);
        if how == \"save\" { save_text(path, s)?; } else { write_text(path, s)?; }
        n += 1;
    }
    Ok(n)
}");
    // Starts the program, kills it a little after its first write, and says whether the file is whole and whether it was still at work
    let round = |how: &str, path: &str, late: u64| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_kin")).args(["run", "go", &source, "--", &format!("{path:?}"), &format!("{how:?}")]).env("KIN_STORE", "off").stdout(Stdio::null()).spawn().unwrap();
        let (before, t) = (std::fs::metadata(path).unwrap().modified().unwrap(), Instant::now());
        while std::fs::metadata(path).map_or(before, |m| m.modified().unwrap()) == before && t.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_micros(1700 * late));
        let at_work = c.try_wait().unwrap().is_none();
        c.kill().unwrap();
        c.wait().unwrap();
        let s = std::fs::read(path).unwrap();
        (s.len() == 3_000_000 && s.iter().all(|b| *b == s[0]), at_work)
    };
    let path = r.file("save.txt", "z");
    let all: Vec<_> = (0..25).map(|i| round("save", &path, i)).collect();
    assert!(all.iter().all(|a| a.0), "save_text left a broken file: {all:?}");
    // it may stop by itself when a virus scanner holds the file for long, but then it was not killed while it saved
    assert!(all.iter().filter(|a| a.1).count() >= 20, "the program ended by itself: {all:?}");
    // The same with `write_text` does break a file, or this test could not see one. When depends on luck, so until it happens.
    // Each time another file: on Windows opening one that was cut off again and again can hang for minutes
    let broken = (0..300).any(|i| !round("write", &r.file(&format!("write{i}.txt"), "z"), i % 25).0);
    assert!(broken, "write_text was never caught in the middle");
}

#[test]
fn a_file_that_may_not_be_written_says_so() {
    let r = Room::new("locked");
    let at = r.file("x.txt", "old");
    let source = r.file("a.kin", "act save(p: str) -> ()! { save_text(p, \"new\") } act write(p: str) -> ()! { write_text(p, \"new\") } act read(p: str) -> str! { read_text(p) }");
    let lock = |on: bool| {
        let mut p = std::fs::metadata(&at).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(on);
        std::fs::set_permissions(&at, p).unwrap();
    };
    let go = |name: &str, p: &str| kin(&["run", name, &source, "--", &format!("{p:?}")], "off").1;
    lock(true);
    let said = go("save", &at);
    assert!(said.contains("not allowed"), "{said}");
    // the owner of the machine may write everywhere on Linux
    if std::fs::OpenOptions::new().write(true).open(&at).is_err() {
        let said = go("write", &at);
        assert!(said.contains("not allowed"), "{said}");
    }
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "old");
    assert!(std::fs::read_dir(&r.0).unwrap().count() == 2, "something is left beside it");
    lock(false);
    if Path::new("/dev/full").exists() {
        let said = go("write", "/dev/full");
        assert!(said.contains("/dev/full: no space left"), "{said}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(go("save", &at).contains("Ok"), "saved");
        assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o640, "who may read it stays");
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&at).is_err() {
            let said = go("read", &at);
            assert!(said.contains("x.txt: not allowed"), "{said}");
        }
    }
}
