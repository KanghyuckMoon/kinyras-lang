//! `kin slow` finds what was put there to be found, and changes no answer.
use kinyras::slow;

#[test]
fn finds() {
    let t = slow::find(&["tests/slow.kin".into()], &[], "", Vec::new()).unwrap();
    let hint = |word: &str, at: &str| t.lines().any(|l| l.contains(word) && l.contains(at));
    assert!(hint("same again", "slow.kin:1 "), "{t}");
    assert!(t.contains("400 different inputs") || t.contains("404 different inputs"), "{t}");
    assert!(hint("one by one", "slow.kin:12 "), "{t}");
    assert!(hint("mostly no", "slow.kin:14 "), "{t}");
    assert!(t.contains("lines by their own time"), "{t}");
}

#[test]
fn answers_stay() {
    // every check of the language passes while it is watched
    slow::find(&["tests/ok/lang.kin".into()], &[], "", Vec::new()).unwrap();
    let t = slow::find(&["examples/terrain.kin".into()], &[], "", Vec::new()).unwrap();
    // the list that a loop goes over is made on the line of the loop
    assert!(t.lines().any(|l| l.contains("memory") && l.contains("for d in [1, -1, size, -size]")), "{t}");
}
