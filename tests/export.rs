//! The exported Rust gives the answers the machine code gives, also in a build that stops on integer overflow.
use kinyras::{run, rust_out};
use std::process::Command;

const MORE: &str = "
value low_bits(n: int) -> int { shl(1, n) - 1 }
value wide(a: int, b: int) -> int { (a * b + a) - b }
value rows(n: int) -> [int] { var v: [int] = []; for i in 0..n { push(&mut v, i); } if n > 3 { return v; } v }
check wraps { must low_bits(63) == 9223372036854775807; must wide(shl(1, 62), 5) == shl(1, 62) * 6 - 5; must -shl(1, 63) == shl(1, 63); must abs(shl(1, 63)) == shl(1, 63); }
check moved { must len(rows(5)) == 5 && len(rows(2)) == 2; }
";

#[test]
fn exported_checks_pass_with_overflow_checks_on() {
    let mut files = run::sources(&["tests/ok/lang.kin".into()]).unwrap();
    files.push(run::Source { name: "more.kin".into(), text: MORE.into() });
    let text = rust_out::export(&run::parse(&files).unwrap(), true, false);
    assert!(!text.contains("super::outside"), "nothing outside is used here");
    let dir = std::env::temp_dir().join(format!("kin-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, exe) = (dir.join("out.rs"), dir.join(format!("out{}", std::env::consts::EXE_SUFFIX)));
    std::fs::write(&src, text).unwrap();
    let made = Command::new("rustc").args(["--test", "--edition", "2024", "-C", "overflow-checks=on", "-o"]).args([&exe, &src]).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let ran = Command::new(&exe).output().unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("8 passed"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
