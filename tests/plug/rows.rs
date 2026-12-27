// Written by Kinyras. Edit the .kin source, not this file.
#![allow(unused_mut, unused_variables, unused_parens, unused_braces, unused_labels, unused_imports, unused_assignments, unreachable_code, dead_code, non_snake_case, clippy::all)]
use std::sync::OnceLock;

/// Named so that serde does not take it for a borrowed string
pub type Word = &'static str;
fn vadd<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] + b[k]) }
fn vsub<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] - b[k]) }
fn vmul<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] * b[k]) }
fn vdiv<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] / b[k]) }
fn vscale<const N: usize>(a: [f32; N], b: f32) -> [f32; N] { a.map(|x| x * b) }
fn vover<const N: usize>(a: [f32; N], b: f32) -> [f32; N] { a.map(|x| x / b) }
fn vneg<const N: usize>(a: [f32; N]) -> [f32; N] { a.map(|x| -x) }
/// Casts are calls: for a cast of a local, clippy (1.99) walks every local that it was made from, once for each way there, which has no end in a long value
trait KinCast: Copy { fn real(self) -> f32; fn wide(self) -> f64; fn int(self) -> i64; }
macro_rules! cast { ($($t:ty)*) => { $(impl KinCast for $t {
    #[inline(always)] fn real(self) -> f32 { self as f32 }
    #[inline(always)] fn wide(self) -> f64 { self as f64 }
    #[inline(always)] fn int(self) -> i64 { self as i64 }
})* } }
cast!(i64 usize f32 f64);
#[inline(always)] fn kin_truth(x: bool) -> i64 { x as i64 }
#[inline(always)] fn kin_index(i: i64) -> usize { i as usize }
fn sort_keys<T: Clone, N>(v: &mut Vec<T>, keys: Vec<N>, cmp: impl Fn(&N, &N) -> std::cmp::Ordering) {
    let mut ix: Vec<usize> = (0..v.len()).collect();
    ix.sort_by(|a, b| cmp(&keys[*a], &keys[*b]));
    *v = ix.into_iter().map(|i| v[i].clone()).collect();
}
fn rng_next(s: &mut (i64, i64)) -> u32 {
    let old = s.0 as u64;
    s.0 = old.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(s.1 as u64) as i64;
    ((((old >> 18) ^ old) >> 27) as u32).rotate_right((old >> 59) as u32)
}
fn rng_new(seed: i64, stream: i64) -> (i64, i64) {
    let mut s = (0, (stream << 1) | 1);
    rng_next(&mut s);
    s.0 = s.0.wrapping_add(seed);
    rng_next(&mut s);
    s
}
fn rng_rand(s: &mut (i64, i64)) -> f32 { (rng_next(s) >> 8) as f32 / (1u32 << 24) as f32 }
/// `for par`: every core takes the next item. The answers are put together in order, so they do not depend on the cores
fn together<T: Send>(from: i64, to: i64, f: impl Fn(i64) -> Vec<T> + Sync) -> Vec<T> {
    let n = (to - from).max(0) as usize;
    let cores = std::thread::available_parallelism().map_or(1, usize::from).min(n);
    if cores < 2 { return (from..to).flat_map(f).collect(); }
    let next = std::sync::atomic::AtomicI64::new(from);
    let work = || {
        let mut v = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if i >= to { return v; }
            v.push((i, f(i)));
        }
    };
    let mut all: Vec<(i64, Vec<T>)> = std::thread::scope(|s| {
        let others: Vec<_> = (1..cores).map(|_| s.spawn(work)).collect();
        let mut v = work();
        others.into_iter().for_each(|t| v.extend(t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))));
        v
    });
    all.sort_by_key(|x| x.0);
    all.into_iter().flat_map(|x| x.1).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub at: Vec<[f32; 3]>,
    pub name: Word,
    pub mark: Option<(i64, bool,)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sum {
    pub rows: Vec<Vec<f32>>,
    pub best: Option<Row>,
    pub seen: i64,
}

fn dot(a_0: [f32; 3], b_1: [f32; 3]) -> f32 {
    (((a_0[0] * b_1[0]) + (a_0[1] * b_1[1])) + (a_0[2] * b_1[2]))
}

fn length(a_0: [f32; 3]) -> f32 {
    (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt()
}

fn cross(a_0: [f32; 3], b_1: [f32; 3]) -> [f32; 3] {
    [((a_0[1] * b_1[2]) - (a_0[2] * b_1[1])), ((a_0[2] * b_1[0]) - (a_0[0] * b_1[2])), ((a_0[0] * b_1[1]) - (a_0[1] * b_1[0]))]
}

fn norm_or(a_0: [f32; 3], other_1: [f32; 3]) -> [f32; 3] {
    let mut l_2: f32 = (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt();
    (if ((l_2 > 1e-9f32) && l_2.is_finite()) {
        vscale(a_0, (1.0f32 / l_2))
    } else {
        other_1
    })
}

fn smoothstep(e0_0: f32, e1_1: f32, x_2: f32) -> f32 {
    let mut t_6: f32 = ({
        let mut x_3: f32 = ((x_2 - e0_0) / (e1_1 - e0_0));
        let mut lo_4: f32 = 0.0f32;
        let mut hi_5: f32 = 1.0f32;
        (if (x_3 < lo_4) {
            lo_4
        } else {
            (if (x_3 > hi_5) {
                hi_5
            } else {
                x_3
            })
        })
    });
    ((t_6 * t_6) * (3.0f32 - (2.0f32 * t_6)))
}

fn tangent_part(v_0: [f32; 3], n_1: [f32; 3]) -> [f32; 3] {
    vsub(v_0, vscale(n_1, (((v_0[0] * n_1[0]) + (v_0[1] * n_1[1])) + (v_0[2] * n_1[2]))))
}

fn to_radians(x_0: f32) -> f32 {
    (x_0 * (3.1415927f32 / 180.0f32))
}

fn to_degrees(x_0: f32) -> f32 {
    (x_0 * 57.29578f32)
}

pub fn STEP() -> &'static f32 {
    #[cfg(all())]
    if let Some(d) = plug::door(2) { return plug::ask(d, &[]); }
    &0.5f32
}

pub fn TABLE() -> &'static Vec<f32> {
    #[cfg(all())]
    if let Some(d) = plug::door(3) { return plug::ask(d, &[]); }
    static V: OnceLock<Vec<f32>> = OnceLock::new();
    V.get_or_init(|| {
        vec![1.0f32, 0.5f32, (0.5f32 * 0.5f32)]
    })
}

pub fn weigh(rows_0: &[Row], by_1: [f32; 2], only_2: Option<i64>) -> Sum {
    #[cfg(all())]
    if let Some(d) = plug::door(0) { return plug::ask(d, &[(&raw const rows_0).cast(), (&raw const by_1).cast(), (&raw const only_2).cast()]); }
    let mut sums_9: Vec<Vec<f32>> = ({
        let mut acc_3: Vec<Vec<f32>> = vec![];
        acc_3 = together(0i64, KinCast::int((*rows_0).len()), |i_4| {
            let mut acc_3: Vec<Vec<f32>> = Vec::new();
            'w1: for _ in 0..1 {
                let r_5 = &(*rows_0)[kin_index(i_4)];
                { let v = ({
                    let mut acc_6: Vec<f32> = Vec::with_capacity(kin_index((KinCast::int((*r_5).at.len())).saturating_sub(0i64).max(0)));
                    'w2: for i_7 in 0i64..KinCast::int((*r_5).at.len()) {
                        let mut p_8: [f32; 3] = (*r_5).at[kin_index(i_7)];
                        { let v = (((p_8[0] * by_1[0]) + (p_8[1] * by_1[1])) + 0.5f32); acc_6.push(v); };
                    }
                    acc_6
                }); acc_3.push(v); };
            }
            acc_3
        });
        acc_3
    });
    let mut best_10: Option<Row> = None;
    let mut seen_11: i64 = 0i64;
    'w3: for i_12 in 0i64..KinCast::int((*rows_0).len()) {
        let r_13 = &(*rows_0)[kin_index(i_12)];
        if only_2.is_some() {
            let mut n_14: i64 = (*only_2.as_ref().unwrap());
            if (KinCast::int((*r_13).at.len()) != n_14) {
                continue 'w3;
            };
        };
        seen_11 = (seen_11).wrapping_add(KinCast::int((*r_13).at.len()));
        best_10 = Some((*r_13).clone());
    }
    Sum { rows: sums_9, best: best_10, seen: seen_11 }
}

pub fn pick(v_0: &[f32], k_1: i64) -> f32 {
    #[cfg(all())]
    if let Some(d) = plug::door(1) { return plug::ask(d, &[(&raw const v_0).cast(), (&raw const k_1).cast()]); }
    (*v_0)[kin_index(k_1)]
}

/// Values of this file from a library made by `kin plug`
#[cfg(all())]
pub mod plug {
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
    static DOORS: [AtomicUsize; N] = [const { AtomicUsize::new(0) }; N];
    const N: usize = 4;
    const NAMES: &str = "weigh,pick,STEP,TABLE";
    fn shape() -> String {
        let mut s = format!("lists {:?}\n", list());
        s += "weigh([{ at: [V3], name: Str, mark: (Int, Bool)? }], V2, Int?) -> { rows: [[F32]], best: { at: [V3], name: Str, mark: (Int, Bool)? }?, seen: Int }\n";
        s += "pick([F32], Int) -> F32\n";
        s += "STEP() -> F32\n";
        s += "TABLE() -> [F32]\n";
        s += &format!("Vec<Row> {} {} {:?}\n", size_of::<Vec<Row>>(), align_of::<Vec<Row>>(), [] as [usize; 0]);
        s += &format!("Row {} {} {:?}\n", size_of::<Row>(), align_of::<Row>(), [std::mem::offset_of!(Row, at), std::mem::offset_of!(Row, name), std::mem::offset_of!(Row, mark)] as [usize; 3]);
        s += &format!("Vec<[f32; 3]> {} {} {:?}\n", size_of::<Vec<[f32; 3]>>(), align_of::<Vec<[f32; 3]>>(), [] as [usize; 0]);
        s += &format!("[f32; 3] {} {} {:?}\n", size_of::<[f32; 3]>(), align_of::<[f32; 3]>(), [] as [usize; 0]);
        s += &format!("Word {} {} {:?}\n", size_of::<Word>(), align_of::<Word>(), [] as [usize; 0]);
        s += &format!("Option<(i64, bool,)> {} {} {:?}\n", size_of::<Option<(i64, bool,)>>(), align_of::<Option<(i64, bool,)>>(), [] as [usize; 0]);
        s += &format!("(i64, bool,) {} {} {:?}\n", size_of::<(i64, bool,)>(), align_of::<(i64, bool,)>(), [std::mem::offset_of!((i64, bool,), 0), std::mem::offset_of!((i64, bool,), 1)] as [usize; 2]);
        s += &format!("i64 {} {} {:?}\n", size_of::<i64>(), align_of::<i64>(), [] as [usize; 0]);
        s += &format!("bool {} {} {:?}\n", size_of::<bool>(), align_of::<bool>(), [] as [usize; 0]);
        s += &format!("[f32; 2] {} {} {:?}\n", size_of::<[f32; 2]>(), align_of::<[f32; 2]>(), [] as [usize; 0]);
        s += &format!("Option<i64> {} {} {:?}\n", size_of::<Option<i64>>(), align_of::<Option<i64>>(), [] as [usize; 0]);
        s += &format!("Sum {} {} {:?}\n", size_of::<Sum>(), align_of::<Sum>(), [std::mem::offset_of!(Sum, rows), std::mem::offset_of!(Sum, best), std::mem::offset_of!(Sum, seen)] as [usize; 3]);
        s += &format!("Vec<Vec<f32>> {} {} {:?}\n", size_of::<Vec<Vec<f32>>>(), align_of::<Vec<Vec<f32>>>(), [] as [usize; 0]);
        s += &format!("Vec<f32> {} {} {:?}\n", size_of::<Vec<f32>>(), align_of::<Vec<f32>>(), [] as [usize; 0]);
        s += &format!("f32 {} {} {:?}\n", size_of::<f32>(), align_of::<f32>(), [] as [usize; 0]);
        s += &format!("Option<Row> {} {} {:?}\n", size_of::<Option<Row>>(), align_of::<Option<Row>>(), [] as [usize; 0]);
        s
    }
}
