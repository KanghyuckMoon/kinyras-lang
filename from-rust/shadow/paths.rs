use std::path::{Path, PathBuf};
use std::time::Duration;
pub fn beside(p: &Path, name: &str) -> PathBuf { p.with_file_name(name) }
pub fn inside(p: &Path, name: &str) -> PathBuf { p.join("a").join(name) }
pub fn other(p: &Path, e: &str) -> PathBuf { p.with_extension(e) }
pub fn up(p: &Path) -> Option<String> { p.parent().map(|q| q.display().to_string()) }
pub fn name(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }
pub fn stem(p: &Path) -> Option<&str> { p.file_stem()?.to_str() }
pub fn ending(p: &Path) -> String { p.extension().and_then(|e| e.to_str()).unwrap_or("none").to_string() }
pub fn wait(n: u64) -> Duration { Duration::from_millis(n) }
pub fn seconds(d: Duration) -> f64 { d.as_secs_f64() * 2.0 }
#[test]
fn runs() {
    for p in ["a/b.tar.gz", "b", "/x/y", "x/.git", "a.b/c", "é/ü.txt"] {
        let p = Path::new(p);
        beside(p, "n.txt"); inside(p, "z"); other(p, "json"); other(p, ""); up(p); name(p); stem(p); ending(p);
    }
    seconds(wait(1500));
}
