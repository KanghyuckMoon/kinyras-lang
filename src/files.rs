// Files, paths and time. Exported Rust gets this text as a module of its own, so it uses nothing but std.
// The reasons are the same on every system: the path, and what is wrong with it.
use std::fs;
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn why(path: &str, e: &Error) -> String {
    // opening a folder as a file is "not allowed" on Windows
    let folder = matches!(e.kind(), ErrorKind::IsADirectory | ErrorKind::PermissionDenied) && Path::new(path).is_dir();
    let what = match e.kind() {
        _ if folder => "is a folder",
        ErrorKind::NotFound => "no such file or folder",
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "not allowed",
        ErrorKind::AlreadyExists => "already exists",
        ErrorKind::NotADirectory => "is not a folder",
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => "no space left",
        ErrorKind::InvalidFilename | ErrorKind::InvalidInput => "is not a name for a file",
        // another program holds it (Windows)
        _ if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) => "in use by another program",
        // Windows words: "the directory name is invalid", "the file name is not correct"
        _ if cfg!(windows) && e.raw_os_error() == Some(267) => "is not a folder",
        _ if cfg!(windows) && e.raw_os_error() == Some(123) => "is not a name for a file",
        _ => return format!("{path}: {e}"),
    };
    format!("{path}: {what}")
}
fn text(path: &str, b: Vec<u8>) -> Result<String, String> {
    String::from_utf8(b).map_err(|e| format!("{path}: not UTF-8 text at byte {}", e.utf8_error().valid_up_to()))
}

pub fn read_text(path: &str) -> Result<String, String> {
    text(path, read_bytes(path)?)
}
pub fn find_text(path: &str) -> Result<Option<String>, String> {
    match fs::read(path) {
        Ok(b) => text(path, b).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(why(path, &e)),
    }
}
pub fn read_bytes(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| why(path, &e))
}
pub fn write_bytes(path: &str, b: &[u8]) -> Result<(), String> {
    fs::write(path, b).map_err(|e| why(path, &e))
}
pub fn append_text(path: &str, s: &str) -> Result<(), String> {
    // in one piece, so that lines of two programs do not mix
    fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| f.write_all(s.as_bytes())).map_err(|e| why(path, &e))
}
pub fn create_text(path: &str, s: &str) -> Result<bool, String> {
    match fs::OpenOptions::new().create_new(true).write(true).open(path) {
        Ok(mut f) => f.write_all(s.as_bytes()).map(|()| true).map_err(|e| why(path, &e)),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        // Windows says "not allowed" where a folder has the name
        Err(_) if Path::new(path).exists() => Ok(false),
        Err(e) => Err(why(path, &e)),
    }
}
/// Writes beside it, waits for the disk, then puts the new file in the place of the old one. Whenever the program stops, the file is
/// the old one or the new one, whole
pub fn save_bytes(path: &str, b: &[u8]) -> Result<(), String> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let p = Path::new(path);
    let Some(name) = p.file_name() else { return Err(format!("{path}: is not a name for a file")) };
    if p.is_dir() {
        return Err(format!("{path}: is a folder"));
    }
    let old = fs::metadata(p).ok().map(|m| m.permissions());
    // taking its place would go round the lock on the old file
    if old.as_ref().is_some_and(|o| o.readonly()) {
        return Err(format!("{path}: not allowed"));
    }
    let beside: PathBuf = p.with_file_name(format!(".{}.{}-{}.part", name.to_string_lossy(), std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let write = || {
        let mut f = fs::File::create(&beside)?;
        f.write_all(b)?;
        f.sync_all()?;
        drop(f);
        if let Some(o) = old {
            fs::set_permissions(&beside, o)?;
        }
        let mut left = if cfg!(windows) { 20 } else { 0 };
        // on Windows nothing can take the place of a file while another program, such as a virus scanner, looks at it
        while let Err(e) = fs::rename(&beside, p) {
            if left == 0 {
                return Err(e);
            }
            left -= 1;
            std::thread::sleep(Duration::from_millis(10));
        }
        // the name is on the disk only when the folder is
        #[cfg(unix)]
        if let Ok(d) = fs::File::open(p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."))) {
            let _ = d.sync_all();
        }
        Ok(())
    };
    write().map_err(|e: Error| {
        let _ = fs::remove_file(&beside);
        why(path, &e)
    })
}

/// The names in it, in order
pub fn list_folder(path: &str) -> Result<Vec<String>, String> {
    let mut v = Vec::new();
    for f in fs::read_dir(path).map_err(|e| why(path, &e))? {
        let n = f.map_err(|e| why(path, &e))?.file_name();
        v.push(n.into_string().map_err(|n| format!("{path}: the name {n:?} is not UTF-8 text"))?);
    }
    v.sort();
    Ok(v)
}
pub fn make_folder(path: &str) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| why(path, &e))
}
fn gone(path: &str, r: Result<(), Error>) -> Result<bool, String> {
    match r {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(why(path, &e)),
    }
}
pub fn remove_file(path: &str) -> Result<bool, String> {
    gone(path, fs::remove_file(path))
}
pub fn remove_folder(path: &str) -> Result<bool, String> {
    gone(path, fs::remove_dir_all(path))
}
fn both(from: &str, to: &str, e: &Error) -> String {
    // the system does not say which of the two is meant
    if fs::symlink_metadata(from).is_err() { why(from, e) } else { why(to, e) }
}
pub fn move_file(from: &str, to: &str) -> Result<(), String> {
    fs::rename(from, to).map_err(|e| both(from, to, &e))
}
pub fn copy_file(from: &str, to: &str) -> Result<(), String> {
    fs::copy(from, to).map(|_| ()).map_err(|e| if fs::File::open(from).is_err() || Path::new(from).is_dir() { why(from, &e) } else { why(to, &e) })
}
pub fn file_size(path: &str) -> Result<i64, String> {
    fs::metadata(path).map(|m| m.len() as i64).map_err(|e| why(path, &e))
}
fn nanos(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i64,
        Err(e) => -(e.duration().as_nanos() as i64),
    }
}
pub fn file_time(path: &str) -> Result<i64, String> {
    fs::metadata(path).and_then(|m| m.modified()).map(nanos).map_err(|e| why(path, &e))
}
pub fn temp_folder() -> String {
    std::env::temp_dir().to_string_lossy().into_owned()
}

pub fn process_id() -> i64 {
    i64::from(std::process::id())
}
pub fn unix_nanos() -> i64 {
    nanos(SystemTime::now())
}
pub fn clock() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}
pub fn sleep(seconds: f64) {
    std::thread::sleep(Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::MAX));
}

// Paths are only text. `/` and `\` both part names, on every system, so that the answers are the same everywhere.
const ENDS: [char; 2] = ['/', '\\'];
/// Where the last name starts, and where it ends
fn last(p: &str) -> (usize, usize) {
    let end = p.trim_end_matches(ENDS).len();
    (p[..end].rfind(ENDS).map_or(0, |i| i + 1), end)
}
pub fn path_name(p: &str) -> String {
    let (a, b) = last(p);
    if matches!(&p[a..b], "." | "..") { String::new() } else { p[a..b].to_string() }
}
pub fn path_folder(p: &str) -> String {
    let a = last(p).0;
    let cut = p[..a].trim_end_matches(ENDS);
    // the root stays
    if cut.is_empty() || cut.ends_with(':') { p[..a.min(cut.len() + 1)].to_string() } else { cut.to_string() }
}
/// Where the ending of a name starts: `.gitignore` has none
fn dot(n: &str) -> Option<usize> {
    n.rfind('.').filter(|i| *i > 0)
}
pub fn path_stem(p: &str) -> String {
    let n = path_name(p);
    dot(&n).map_or(n.clone(), |i| n[..i].to_string())
}
pub fn path_ending(p: &str) -> String {
    let n = path_name(p);
    dot(&n).map_or(String::new(), |i| n[i + 1..].to_string())
}
pub fn path_join(a: &str, b: &str) -> String {
    let whole = b.starts_with(ENDS) || b.as_bytes().get(1) == Some(&b':') && b.as_bytes()[0].is_ascii_alphabetic();
    if whole || a.is_empty() { b.to_string() } else if a.ends_with(ENDS) { format!("{a}{b}") } else { format!("{a}/{b}") }
}
