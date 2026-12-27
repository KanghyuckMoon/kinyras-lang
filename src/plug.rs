//! Changed source as a library for a running Rust program: `kin rust .. -- plug=names` exports values with a door each, and [`build`]
//! compiles the source as it is now with `rustc`, that one file alone, into a library that the program loads and puts behind the doors.
//!
//! `live` does the same without `rustc`, in milliseconds instead of a second, but only for values without lists, and its code is not as
//! fast as that of `rustc`. This one is for heavy computations that take and give lists: they run as fast as in the finished program.
//!
//! Program and library are built apart, so both measure how the types at the border lie in memory (`shape`), and the program takes a
//! library only when the two agree. Answers are copied by the program and freed by the library, so each keeps its own allocator.
use crate::check::Program;
use crate::run::{Source, parse};
use crate::rust_out::{library, stem};
use std::path::Path;
use std::process::Command;

/// Goes into the library and into the program: a call by the places of the arguments
pub(crate) const CALL: &str = r#"
    use super::*;
    /// Takes the places of the arguments, hands the place of the answer to the second. `false`: the value panicked
    pub type Door = unsafe extern "C" fn(*const *const (), unsafe extern "C" fn(*mut (), *const ()), *mut ()) -> bool;
    /// How a list lies in memory: which word is the place, the length, the room
    fn list() -> [u8; 3] {
        let mut v = Vec::<u8>::with_capacity(1000);
        v.push(0);
        let at = v.as_ptr() as usize;
        assert!(size_of::<Vec<u8>>() == size_of::<[usize; 3]>());
        unsafe { std::mem::transmute_copy::<Vec<u8>, [usize; 3]>(&v) }.map(|w| if w == at { 0 } else if w == 1 { 1 } else { 2 })
    }
"#;

/// Goes into the program: the doors, and taking a library
pub(crate) const TAKE: &str = r#"
    use std::sync::{Mutex, atomic::{AtomicUsize, Ordering}};
    pub(super) fn door(k: usize) -> Option<Door> {
        let d = DOORS[k].load(Ordering::Acquire);
        // only `take` fills the doors, with functions of this type
        (d != 0).then(|| unsafe { std::mem::transmute::<usize, Door>(d) })
    }
    pub(super) fn ask<T: Clone>(d: Door, a: &[*const ()]) -> T {
        unsafe extern "C" fn keep<T: Clone>(to: *mut (), v: *const ()) { unsafe { *to.cast::<Option<T>>() = Some((*v.cast::<T>()).clone()) } }
        let mut r: Option<T> = None;
        let went = unsafe { d(a.as_ptr(), keep::<T>, (&raw mut r).cast()) };
        r.filter(|_| went).expect("the changed Kinyras value failed, see the message before this one")
    }
    /// From now on the values run the code of this library, made by `kin plug`. On an error the values that ran before stay.
    /// A library is never let go, and a file that is loaded must not be written again: give each its own name.
    pub fn take(library: &std::path::Path) -> Result<(), String> {
        let f = find(library)?;
        let (mut text, mut len, mut doors) = (std::ptr::null(), 0, [0usize; N]);
        let theirs = unsafe {
            f(&mut text, &mut len, std::ptr::null_mut(), 0);
            std::str::from_utf8(std::slice::from_raw_parts(text, len)).map_err(|e| e.to_string())?
        };
        let ours = shape();
        if ours != theirs {
            let (a, b) = ours.lines().zip(theirs.lines()).find(|(a, b)| a != b).unwrap_or(("fewer values", "more values"));
            return Err(format!("the types that Rust and Kinyras share changed, so the Rust program must be exported and built again\n  was: {a}\n  now: {b}"));
        }
        unsafe { f(&mut text, &mut len, doors.as_mut_ptr(), N) };
        *RUNS.lock().unwrap() = 0;
        DOORS.iter().zip(doors).for_each(|(d, to)| d.store(to, Ordering::Release));
        Ok(())
    }
    /// The sources whose code runs now, 0 = not from `change`
    static RUNS: Mutex<u64> = Mutex::new(0);
    /// Compiles these sources with the program `kin` into the folder `keep` and takes them. Sources that were compiled before are only taken.
    /// `false`: the values ran this code already.
    pub fn change(kin: &std::path::Path, files: &[std::path::PathBuf], keep: &std::path::Path) -> Result<bool, String> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut id = DefaultHasher::new();
        for f in files {
            std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?.hash(&mut id);
        }
        // another compiler or another border is another library
        let built = std::fs::metadata(kin).and_then(|m| m.modified()).map_err(|e| format!("{}: {e}", kin.display()))?;
        (shape(), built).hash(&mut id);
        let id = id.finish();
        if *RUNS.lock().unwrap() == id {
            return Ok(false);
        }
        let out = keep.join(format!("kin_{id:016x}{}", std::env::consts::DLL_SUFFIX));
        if !out.exists() {
            std::fs::create_dir_all(keep).map_err(|e| format!("{}: {e}", keep.display()))?;
            // whole or not at all: two programs may compile the same source
            let new = keep.join(format!("new_{}_{id:016x}{}", std::process::id(), std::env::consts::DLL_SUFFIX));
            let r = std::process::Command::new(kin).arg("plug").args(files).args(["--", NAMES]).arg(&new).output().map_err(|e| format!("{}: {e}", kin.display()))?;
            if !r.status.success() {
                return Err(String::from_utf8_lossy(&r.stdout).trim_end().to_string());
            }
            std::fs::rename(&new, &out).map_err(|e| format!("{}: {e}", out.display()))?;
        }
        take(&out)?;
        *RUNS.lock().unwrap() = id;
        Ok(true)
    }
    /// The values run the exported Rust again
    pub fn back() {
        *RUNS.lock().unwrap() = 0;
        DOORS.iter().for_each(|d| d.store(0, Ordering::Release));
    }

    type Give = unsafe extern "C" fn(*mut *const u8, *mut usize, *mut usize, usize);
    #[cfg(unix)]
    fn find(library: &std::path::Path) -> Result<Give, String> {
        use std::ffi::{CStr, CString, c_char, c_int, c_void};
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn dlopen(path: *const c_char, how: c_int) -> *mut c_void;
            fn dlsym(from: *mut c_void, name: *const c_char) -> *mut c_void;
            fn dlerror() -> *const c_char;
        }
        // a bare name would be looked up in the folders of the system
        let full = std::path::absolute(library).map_err(|e| e.to_string())?;
        let path = CString::new(full.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        unsafe {
            let lib = dlopen(path.as_ptr(), 2);
            let f = if lib.is_null() { lib } else { dlsym(lib, c"kin_plug".as_ptr()) };
            if f.is_null() {
                let why = dlerror();
                return Err(format!("{}: {}", full.display(), if why.is_null() { "no `kin_plug` in it".into() } else { CStr::from_ptr(why).to_string_lossy() }));
            }
            Ok(std::mem::transmute::<*mut c_void, Give>(f))
        }
    }
    #[cfg(windows)]
    fn find(library: &std::path::Path) -> Result<Give, String> {
        use std::ffi::{c_char, c_void};
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(path: *const u16) -> *mut c_void;
            fn GetProcAddress(from: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        // a bare name would be looked up in the folders of the system
        let full = std::path::absolute(library).map_err(|e| e.to_string())?;
        let path: Vec<u16> = full.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            let lib = LoadLibraryW(path.as_ptr());
            let f = if lib.is_null() { lib } else { GetProcAddress(lib, c"kin_plug".as_ptr()) };
            if f.is_null() {
                return Err(format!("{}: {}", full.display(), std::io::Error::last_os_error()));
            }
            Ok(std::mem::transmute::<*mut c_void, Give>(f))
        }
    }
"#;

/// Goes into the library: what `take` looks for
pub(crate) const GIVE: &str = r#"
    /// The shape of the border, and the doors if there is room for all of them
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn kin_plug(text: *mut *const u8, len: *mut usize, doors: *mut usize, room: usize) {
        static SHAPE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let s = SHAPE.get_or_init(shape);
        unsafe {
            *text = s.as_ptr();
            *len = s.len();
            if room == N { SERVE.iter().enumerate().for_each(|(k, f)| *doors.add(k) = *f as usize); }
        }
    }
"#;

/// Checks the source and compiles it into the library `out`, with the `rustc` that the current folder uses (or `$RUSTC`).
/// The names are those of `plug=`.
pub fn build(files: &[Source], names: &[&str], out: &Path) -> Result<(), String> {
    let p: Program = parse(files)?;
    let text = library(&p, names)?;
    let src = out.with_extension("rs");
    std::fs::write(&src, text).map_err(|e| format!("{}: {e}", src.display()))?;
    let rustc = std::env::var_os("RUSTC").unwrap_or("rustc".into());
    let r = Command::new(rustc)
        .args(["--edition", "2024", "--crate-type", "cdylib", "-C", "opt-level=3", "-C", "codegen-units=16", "-C", "debuginfo=0", "--cap-lints", "allow"])
        .args(["--crate-name", &stem(out)])
        .arg(&src).arg("-o").arg(out)
        .output().map_err(|e| format!("rustc: {e}"))?;
    if !r.status.success() {
        return Err(format!("rustc did not take the exported file {}\n{}", src.display(), String::from_utf8_lossy(&r.stderr)));
    }
    // what else the linker of Windows leaves, and the source
    let named = out.file_name().unwrap_or_default().to_string_lossy();
    for left in [src, out.with_extension("pdb"), out.with_file_name(format!("{named}.lib")), out.with_file_name(format!("{named}.exp"))] {
        let _ = std::fs::remove_file(left);
    }
    Ok(())
}
