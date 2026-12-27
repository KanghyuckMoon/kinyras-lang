use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct Place { pub dir: PathBuf, pub wait: Duration }

pub fn words(s: &str) -> usize { s.split_whitespace().count() }
pub fn load(p: &Path) -> Result<usize, String> {
    let s = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(words(&s))
}
/// Writes it
pub fn keep(at: &Place, name: &str, s: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(&at.dir)?;
    let to = at.dir.join(name);
    let tmp = to.with_extension("tmp");
    std::fs::write(&tmp, s)?;
    std::fs::rename(&tmp, &to)?;
    Ok(to)
}
pub fn timed(n: usize) -> f64 {
    let t = Instant::now();
    std::thread::sleep(Duration::from_millis(n as u64));
    t.elapsed().as_secs_f64()
}
pub fn through(n: usize) -> bool { timed(n) > 0.5 }
pub fn clean(at: &Place) -> Result<(), std::io::Error> {
    let p = at.dir.join("a.txt");
    if p.exists() { std::fs::remove_file(&p)?; }
    let _ = std::fs::remove_dir_all(&at.dir);
    Ok(())
}
pub fn stamp() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }
pub fn fresh(name: &str) -> PathBuf {
    if let Ok(p) = std::env::var("KIN_ROOM") { return PathBuf::from(p); }
    std::env::temp_dir().join(format!("{name}-{}", std::process::id()))
}
