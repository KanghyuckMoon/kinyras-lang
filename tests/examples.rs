//! The examples, the language test and the code in the manual pass their checks.
use std::process::Command;

fn passes(files: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_kin")).arg("check").args(files).env("KIN_STORE", "off").output().unwrap();
    assert!(out.status.success(), "{files:?}\n{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn language() {
    passes(&["tests/ok/lang.kin"]);
}

#[test]
fn examples() {
    passes(&["examples/tour.kin"]);
    passes(&["examples/terrain.kin"]);
}

#[test]
fn manual() {
    let text = std::fs::read_to_string("docs/LANGUAGE.md").unwrap().replace("\r\n", "\n");
    let code: String = text.split("```kin\n").skip(1).map(|x| x.split("```").next().unwrap()).collect();
    assert_eq!(code.matches("check ").count(), 2);
    let file = std::env::temp_dir().join(format!("kinyras-manual-{}.kin", std::process::id()));
    std::fs::write(&file, code).unwrap();
    passes(&[file.to_str().unwrap()]);
    let _ = std::fs::remove_file(&file);
}
