// Written by Kinyras. Edit the .kin source, not this file.
#![allow(unused_mut, unused_variables, unused_parens, unused_braces, unused_labels, unused_imports, unused_assignments, unreachable_code, dead_code, non_snake_case, clippy::all)]
use std::sync::OnceLock;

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

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub title: String,
    pub words: i64,
    #[serde(default = "Note__tags__new")]
    pub tags: Vec<String>,
}
fn Note__tags__new() -> Vec<String> { Note__tags().clone() }

pub fn dot(a_0: [f32; 3], b_1: [f32; 3]) -> f32 {
    (((a_0[0] * b_1[0]) + (a_0[1] * b_1[1])) + (a_0[2] * b_1[2]))
}

pub fn length(a_0: [f32; 3]) -> f32 {
    (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt()
}

pub fn cross(a_0: [f32; 3], b_1: [f32; 3]) -> [f32; 3] {
    [((a_0[1] * b_1[2]) - (a_0[2] * b_1[1])), ((a_0[2] * b_1[0]) - (a_0[0] * b_1[2])), ((a_0[0] * b_1[1]) - (a_0[1] * b_1[0]))]
}

pub fn norm_or(a_0: [f32; 3], other_1: [f32; 3]) -> [f32; 3] {
    let mut l_2: f32 = (((a_0[0] * a_0[0]) + (a_0[1] * a_0[1])) + (a_0[2] * a_0[2])).sqrt();
    (if ((l_2 > 1e-9f32) && l_2.is_finite()) {
        vscale(a_0, (1.0f32 / l_2))
    } else {
        other_1
    })
}

pub fn smoothstep(e0_0: f32, e1_1: f32, x_2: f32) -> f32 {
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

pub fn tangent_part(v_0: [f32; 3], n_1: [f32; 3]) -> [f32; 3] {
    vsub(v_0, vscale(n_1, (((v_0[0] * n_1[0]) + (v_0[1] * n_1[1])) + (v_0[2] * n_1[2]))))
}

pub fn to_radians(x_0: f32) -> f32 {
    (x_0 * (3.1415927f32 / 180.0f32))
}

pub fn to_degrees(x_0: f32) -> f32 {
    (x_0 * 57.29578f32)
}

pub fn parsed(text_0: &str) -> Result<Note, String> {
    serde_json::from_str::<Note>(&(*text_0)).map_err(|e| e.to_string())
}

pub fn counted(text_0: &str) -> Note {
    let mut t_6: i64 = KinCast::int((kin_split_whitespace(&(*text_0))).len());
    Note { title: ({
        let mut t_5: Option<String> = ({
            let mut acc_1: Option<String> = None;
            let mut t_3: Vec<String> = kin_lines(&(*text_0));
            'w1: for i_2 in 0i64..KinCast::int(t_3.len()) {
                let l_4 = &t_3[kin_index(i_2)];
                acc_1 = Some((*l_4).to_string());
                break 'w1;
            }
            acc_1
        });
        (if t_5.is_some() {
            (*t_5.as_ref().unwrap()).to_string()
        } else {
            String::new()
        })
    }), words: t_6, tags: vec![] }
}

/// An act: uses files, the clock or something else outside the program
pub fn load(path_0: &str) -> Result<Note, String> {
    let mut t_5: Result<Note, String> = ({
        let mut text_4: String = ({
            let mut t_1: Result<String, String> = kin_read_text(&(*path_0));
            (if (t_1.kin_tag() == 0i64) {
                let got_2 = &(*t_1.Ok__0());
                (*got_2).to_string()
            } else {
                let why_3 = &(*t_1.Err__0());
                return Result::Err((*why_3).to_string());
            })
        });
        serde_json::from_str::<Note>(&text_4).map_err(|e| e.to_string())
    });
    (if (t_5.kin_tag() == 0i64) {
        let got_6 = &(*t_5.Ok__0());
        Result::Ok((*got_6).clone())
    } else {
        let e_7 = &(*t_5.Err__0());
        Result::Err(format!("{}: {}", &(*path_0), &(*e_7)))
    })
}

/// An act: uses files, the clock or something else outside the program
pub fn keep(path_0: &str, n_1: &Note) -> Result<(), String> {
    kin_save_text(&(*path_0), &(serde_json::to_string_pretty(&(*n_1)).unwrap()))
}

/// An act: uses files, the clock or something else outside the program
pub fn room(name_0: &str) -> Result<String, String> {
    let mut dir_1: String = kin_path_join(&(kin_temp_folder()), &(format!("kin-files-{}-{}-{}", &(*name_0), kin_process_id(), kin_unix_nanos())));
    let mut t_2: Result<(), String> = kin_make_folder(&dir_1);
    (if (t_2.kin_tag() == 0i64) {
        let mut got_3: () = (*t_2.Ok__0());
    } else {
        let why_4 = &(*t_2.Err__0());
        return Result::Err((*why_4).to_string());
    });
    Result::Ok(dir_1)
}

/// An act: uses files, the clock or something else outside the program
pub fn round_trip(dir_0: &str) -> Result<Note, String> {
    let mut t_1: (String, String,) = (kin_path_join(&(*dir_0), "raw.txt"), kin_path_join(&(*dir_0), "note.json"),);
    let raw_2 = &t_1.0;
    let made_3 = &t_1.1;
    let mut t_4: Result<(), String> = kin_write_text(&(*raw_2), "a title\nand four words more\n");
    (if (t_4.kin_tag() == 0i64) {
        let mut got_5: () = (*t_4.Ok__0());
    } else {
        let why_6 = &(*t_4.Err__0());
        return Result::Err((*why_6).to_string());
    });
    let mut t_7: Result<(), String> = kin_append_text(&(*raw_2), "é\n");
    (if (t_7.kin_tag() == 0i64) {
        let mut got_8: () = (*t_7.Ok__0());
    } else {
        let why_9 = &(*t_7.Err__0());
        return Result::Err((*why_9).to_string());
    });
    let mut t_13: Result<(), String> = keep(&(*made_3), &(counted(&(({
        let mut t_10: Result<String, String> = kin_read_text(&(*raw_2));
        (if (t_10.kin_tag() == 0i64) {
            let got_11 = &(*t_10.Ok__0());
            (*got_11).to_string()
        } else {
            let why_12 = &(*t_10.Err__0());
            return Result::Err((*why_12).to_string());
        })
    })))));
    (if (t_13.kin_tag() == 0i64) {
        let mut got_14: () = (*t_13.Ok__0());
    } else {
        let why_15 = &(*t_13.Err__0());
        return Result::Err((*why_15).to_string());
    });
    load(&(*made_3))
}

#[test]
fn a_file_is_written_and_read() {
    let mut dir_1: String = ({
        let mut t_0: Result<String, String> = room("trip");
        assert!((t_0.kin_tag() == 0i64), " Err={:?}", (*t_0.Err__0()).to_string());
        (*t_0.Ok__0()).to_string()
    });
    assert!(((round_trip(&dir_1)) == (Result::Ok(Note { title: "a title".to_string(), words: 7i64, tags: vec![] }))), " dir={:?}", dir_1.to_string());
    assert!(((kin_list_folder(&dir_1)) == (Result::Ok(vec!["note.json".to_string(), "raw.txt".to_string()]))), "nothing is left beside a saved file dir={:?}", dir_1.to_string());
    assert!(({
        let mut t_5: Result<Vec<u8>, String> = ({
            let mut t_2: Result<Vec<u8>, String> = kin_read_bytes(&(kin_path_join(&dir_1, "raw.txt")));
            (if (t_2.kin_tag() == 0i64) {
                let got_3 = &(*t_2.Ok__0());
                Result::Ok((*got_3).to_vec())
            } else {
                let e_4 = &(*t_2.Err__0());
                Result::Err(String::new())
            })
        });
        (t_5.kin_tag() == 0i64)
    }), " dir={:?}", dir_1.to_string());
    assert!(((kin_file_size(&(kin_path_join(&dir_1, "raw.txt")))) == (Result::Ok(31i64))), " dir={:?}", dir_1.to_string());
    assert!(((({
        let mut path_6: String = kin_path_join(&dir_1, "raw.txt");
        let mut acc_7: Vec<i64> = vec![];
        let mut t_11: Vec<String> = kin_lines(&(({
            let mut t_9: Result<Option<String>, String> = kin_find_text(&path_6);
            (if ((t_9.kin_tag() == 0i64) && (*t_9.Ok__0()).is_some()) {
                let t_10 = &(*(*t_9.Ok__0()).as_ref().unwrap());
                (*t_10).to_string()
            } else {
                String::new()
            })
        })));
        'w2: for i_8 in 0i64..KinCast::int(t_11.len()) {
            let l_12 = &t_11[kin_index(i_8)];
            { let v = KinCast::int((*l_12).len()); acc_7.push(v); };
        }
        acc_7
    })) == (vec![7i64, 19i64, 2i64])), " dir={:?}", dir_1.to_string());
    assert!((((kin_remove_folder(&dir_1)) == (({
        let mut t_13: bool = true;
        Result::Ok(t_13)
    }))) && ((kin_remove_folder(&dir_1)) == (({
        let mut t_14: bool = false;
        Result::Ok(t_14)
    })))), " dir={:?}", dir_1.to_string());
}

#[test]
fn why_a_file_cannot_be_used() {
    let mut dir_1: String = ({
        let mut t_0: Result<String, String> = room("why");
        assert!((t_0.kin_tag() == 0i64), " Err={:?}", (*t_0.Err__0()).to_string());
        (*t_0.Ok__0()).to_string()
    });
    let mut at_2: String = kin_path_join(&dir_1, "x");
    assert!(((kin_read_text(&at_2)) == (Result::Err(format!("{}: no such file or folder", &at_2)))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!((((kin_find_text(&at_2)) == (Result::Ok(None))) && ((kin_remove_file(&at_2)) == (({
        let mut t_3: bool = false;
        Result::Ok(t_3)
    })))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!((((kin_read_text(&dir_1)) == (Result::Err(format!("{}: is a folder", &dir_1)))) && ((kin_save_text(&dir_1, "")) == (Result::Err(format!("{}: is a folder", &dir_1))))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!((({
        let mut t_4: Result<(), String> = kin_write_text(&(kin_path_join(&at_2, "y")), "");
        (t_4.kin_tag() == 1i64)
    }) && ({
        let mut t_5: Result<(), String> = kin_save_text(&(kin_path_join(&at_2, "y")), "");
        (t_5.kin_tag() == 1i64)
    })), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!(((kin_write_bytes(&at_2, &(vec![97u8, 98u8, 255u8, 99u8]))) == (({
        let mut t_6: () = ({
        });
        Result::Ok(t_6)
    }))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!(((kin_read_text(&at_2)) == (Result::Err(format!("{}: not UTF-8 text at byte 2", &at_2)))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!(((kin_read_bytes(&at_2)) == (Result::Ok(vec![97u8, 98u8, 255u8, 99u8]))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!((({
        let mut t_7: Result<Note, String> = load(&at_2);
        (t_7.kin_tag() == 1i64)
    }) && ({
        let mut t_8: Result<Vec<String>, String> = kin_list_folder(&(kin_path_join(&dir_1, "z")));
        (t_8.kin_tag() == 1i64)
    })), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!((((kin_create_text(&at_2, "")) == (({
        let mut t_9: bool = false;
        Result::Ok(t_9)
    }))) && ((kin_create_text(&(kin_path_join(&dir_1, "new")), "1")) == (({
        let mut t_10: bool = true;
        Result::Ok(t_10)
    })))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!((((kin_copy_file(&at_2, &(kin_path_join(&dir_1, "b")))) == (({
        let mut t_11: () = ({
        });
        Result::Ok(t_11)
    }))) && ((kin_move_file(&(kin_path_join(&dir_1, "b")), &(kin_path_join(&dir_1, "c")))) == (({
        let mut t_12: () = ({
        });
        Result::Ok(t_12)
    })))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!(((kin_move_file(&(kin_path_join(&dir_1, "b")), &at_2)) == (Result::Err(format!("{}: no such file or folder", &(kin_path_join(&dir_1, "b")))))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    assert!((((kin_is_file(&at_2) && (!kin_is_folder(&at_2))) && kin_is_folder(&dir_1)) && (!kin_is_file(&(kin_path_join(&dir_1, "b"))))), " at={:?} dir={:?}", at_2.to_string(), dir_1.to_string());
    let mut u_13: Result<bool, String> = kin_remove_folder(&dir_1);
}

#[test]
fn the_clock() {
    let mut t_0: (f64, i64,) = (kin_clock(), kin_unix_nanos(),);
    let mut a_1: f64 = t_0.0;
    let mut w_2: i64 = t_0.1;
    kin_sleep((0.01f64));
    assert!((((kin_clock() - a_1) >= (0.01f64)) && (kin_unix_nanos() > w_2)), " w={:?} a={:?}", w_2, a_1);
    assert!((w_2 > 1700000000000000000i64), " w={:?} a={:?}", w_2, a_1);
    assert!(((!(kin_env_var("KIN_NO_SUCH_NAME")).is_some()) && (kin_process_id() > 0i64)), " w={:?} a={:?}", w_2, a_1);
}

#[test]
fn paths_are_text() {
    assert!(((((kin_path_join("a/b", "c.txt"))[..] == (*"a/b/c.txt")[..]) && ((kin_path_join("a/", "c"))[..] == (*"a/c")[..])) && ((kin_path_join("", "c"))[..] == (*"c")[..])), "");
    assert!((((kin_path_join("a", "/c"))[..] == (*"/c")[..]) && ((kin_path_join("a", "C:\\c"))[..] == (*"C:\\c")[..])), "");
    assert!((((((kin_path_folder("a/b/c.txt"))[..] == (*"a/b")[..]) && ((kin_path_folder("c"))[..] == (*"")[..])) && ((kin_path_folder("/c"))[..] == (*"/")[..])) && ((kin_path_folder("C:\\c"))[..] == (*"C:\\")[..])), "");
    assert!((((((kin_path_name("a\\b/c.tar.gz"))[..] == (*"c.tar.gz")[..]) && ((kin_path_name("a/b/"))[..] == (*"b")[..])) && ((kin_path_name(".."))[..] == (*"")[..])) && ((kin_path_name("/"))[..] == (*"")[..])), "");
    assert!((((kin_path_stem("a/c.tar.gz"))[..] == (*"c.tar")[..]) && ((kin_path_stem(".gitignore"))[..] == (*".gitignore")[..])), "");
    assert!(((((kin_path_ending("a/c.tar.gz"))[..] == (*"gz")[..]) && ((kin_path_ending(".gitignore"))[..] == (*"")[..])) && ((kin_path_ending("a.b/c"))[..] == (*"")[..])), "");
}

pub fn Note__tags() -> &'static Vec<String> {
    static V: OnceLock<Vec<String>> = OnceLock::new();
    V.get_or_init(|| {
        vec![]
    })
}

fn kin_split_whitespace(s: &str) -> Vec<String> { s.split_whitespace().map(str::to_string).collect() }
fn kin_lines(s: &str) -> Vec<String> { s.lines().map(str::to_string).collect() }
fn kin_path_join(folder: &str, name: &str) -> String { kin_files::path_join(folder, name) }
fn kin_path_folder(path: &str) -> String { kin_files::path_folder(path) }
fn kin_path_name(path: &str) -> String { kin_files::path_name(path) }
fn kin_path_stem(path: &str) -> String { kin_files::path_stem(path) }
fn kin_path_ending(path: &str) -> String { kin_files::path_ending(path) }
fn kin_read_text(path: &str) -> Result<String, String> { kin_files::read_text(path) }
fn kin_find_text(path: &str) -> Result<Option<String>, String> { kin_files::find_text(path) }
fn kin_read_bytes(path: &str) -> Result<Vec<u8>, String> { kin_files::read_bytes(path) }
fn kin_write_text(path: &str, s: &str) -> Result<(), String> { kin_files::write_bytes(path, s.as_bytes()) }
fn kin_write_bytes(path: &str, b: &[u8]) -> Result<(), String> { kin_files::write_bytes(path, b) }
fn kin_append_text(path: &str, s: &str) -> Result<(), String> { kin_files::append_text(path, s) }
fn kin_create_text(path: &str, s: &str) -> Result<bool, String> { kin_files::create_text(path, s) }
fn kin_save_text(path: &str, s: &str) -> Result<(), String> { kin_files::save_bytes(path, s.as_bytes()) }
fn kin_is_file(path: &str) -> bool { std::path::Path::new(path).is_file() }
fn kin_is_folder(path: &str) -> bool { std::path::Path::new(path).is_dir() }
fn kin_list_folder(path: &str) -> Result<Vec<String>, String> { kin_files::list_folder(path) }
fn kin_make_folder(path: &str) -> Result<(), String> { kin_files::make_folder(path) }
fn kin_remove_file(path: &str) -> Result<bool, String> { kin_files::remove_file(path) }
fn kin_remove_folder(path: &str) -> Result<bool, String> { kin_files::remove_folder(path) }
fn kin_move_file(from: &str, to: &str) -> Result<(), String> { kin_files::move_file(from, to) }
fn kin_copy_file(from: &str, to: &str) -> Result<(), String> { kin_files::copy_file(from, to) }
fn kin_file_size(path: &str) -> Result<i64, String> { kin_files::file_size(path) }
fn kin_temp_folder() -> String { kin_files::temp_folder() }
fn kin_clock() -> f64 { kin_files::clock() }
fn kin_unix_nanos() -> i64 { kin_files::unix_nanos() }
fn kin_sleep(seconds: f64) -> () { kin_files::sleep(seconds) }
fn kin_process_id() -> i64 { kin_files::process_id() }
fn kin_env_var(name: &str) -> Option<String> { std::env::var(name).ok() }
/// Files, paths and time
#[allow(dead_code)]
mod kin_files {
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
}

trait KinTried<T, E> { fn kin_tag(&self) -> i64; fn Ok__0(&self) -> &T; fn Err__0(&self) -> &E; }
impl<T, E> KinTried<T, E> for Result<T, E> {
    #[inline(always)] fn kin_tag(&self) -> i64 { self.is_err() as i64 }
    #[inline(always)] fn Ok__0(&self) -> &T { match self { Ok(x) => x, _ => unreachable!() } }
    #[inline(always)] fn Err__0(&self) -> &E { match self { Err(x) => x, _ => unreachable!() } }
}

cast!(u8 u16 u32 i32);
trait KinNarrow: Copy { fn u8(self) -> u8; fn u16(self) -> u16; fn u32(self) -> u32; fn i32(self) -> i32; }
macro_rules! narrow { ($($t:ty)*) => { $(impl KinNarrow for $t {
    #[inline(always)] fn u8(self) -> u8 { self as u8 }
    #[inline(always)] fn u16(self) -> u16 { self as u16 }
    #[inline(always)] fn u32(self) -> u32 { self as u32 }
    #[inline(always)] fn i32(self) -> i32 { self as i32 }
})* } }
narrow!(i64 f32 f64 bool u8 u16 u32 i32);
