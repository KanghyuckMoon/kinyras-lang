//! The examples, the language test and the code in the manual pass their checks.
use std::process::Command;

fn passes(files: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_kin")).arg("check").args(files).env("KIN_STORE", "off").output().unwrap();
    assert!(out.status.success(), "{files:?}\n{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn language() {
    passes(&["tests/ok/lang.kin"]);
    passes(&["tests/ok/choice.kin"]);
    passes(&["tests/ok/small.kin"]);
    passes(&["tests/ok/data.kin"]);
    passes(&["tests/ok/text.kin"]);
    passes(&["tests/ok/map.kin"]);
    passes(&["tests/ok/error.kin"]);
    passes(&["tests/ok/borrow.kin"]);
    passes(&["tests/ok/json.kin"]);
    passes(&["tests/ok/files.kin"]);
    passes(&["tests/ok/trait.kin"]);
    passes(&["tests/ok/sides.kin"]);
    passes(&["tests/ok/shared.kin"]);
}

#[test]
fn examples() {
    passes(&["examples/tour.kin"]);
    passes(&["examples/terrain.kin"]);
    passes(&["examples/terrain.kin", "examples/picture.kin"]);
}

#[test]
fn manual() {
    let text = std::fs::read_to_string("docs/LANGUAGE.md").unwrap().replace("\r\n", "\n");
    let code: String = text.split("```kin\n").skip(1).map(|x| x.split("```").next().unwrap()).collect();
    assert_eq!(code.matches("check ").count(), 13);
    let file = std::env::temp_dir().join(format!("kinyras-manual-{}.kin", std::process::id()));
    std::fs::write(&file, code).unwrap();
    passes(&[file.to_str().unwrap()]);
    let _ = std::fs::remove_file(&file);
}

/// A check that fails tells the values it compared, also when they come out of a call. A name that fits no check is a mistake
#[test]
fn a_failing_check_tells_what_it_saw() {
    let file = std::env::temp_dir().join(format!("kinyras-told-{}.kin", std::process::id()));
    std::fs::write(&file, "value g(x: f32) -> f32 { x * 2.0 }\ncheck c { must g(2.0) == g(1.0); }").unwrap();
    let say = |more: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kin")).arg("check").arg(&file).args(more).env("KIN_STORE", "off").output().unwrap();
        assert!(!out.status.success());
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let t = say(&[]);
    assert!(t.contains("left = 4.0") && t.contains("right = 2.0"), "{t}");
    let t = say(&["--", "zzz"]);
    assert!(t.contains("no check has `zzz` in its name"), "{t}");
    let _ = std::fs::remove_file(&file);
}
