//! Writes the typed tree back out as Rust source, so that a product can use a program without Kinyras.
//!
//! An outside value is called as a function of the same name in `super::outside`.
//!
//! With `live`, a running Rust program can swap the exported values for ones compiled from changed source (`crate::live`).
use crate::syntax::UNSEEN;
use crate::check::{Program, each};
use crate::lean::{Lean, lean, rounds};
use crate::rt;
use crate::run::Source;
use crate::syntax::{Op, Pos};
use crate::tir::*;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;

const HEAD: &str = r#"// Written by Kinyras. Edit the .kin source, not this file.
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
"#;

/// Added when the program has integers of fewer bits
const SMALL: &str = r#"
cast!(u8 u16 u32 i32);
trait KinNarrow: Copy { fn u8(self) -> u8; fn u16(self) -> u16; fn u32(self) -> u32; fn i32(self) -> i32; }
macro_rules! narrow { ($($t:ty)*) => { $(impl KinNarrow for $t {
    #[inline(always)] fn u8(self) -> u8 { self as u8 }
    #[inline(always)] fn u16(self) -> u16 { self as u16 }
    #[inline(always)] fn u32(self) -> u32 { self as u32 }
    #[inline(always)] fn i32(self) -> i32 { self as i32 }
})* } }
narrow!(i64 f32 f64 bool u8 u16 u32 i32);
"#;

/// Added when the program has a `for par`
const TOGETHER: &str = r#"/// `for par`: every core takes the next item. The answers are put together in order, so they do not depend on the cores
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
"#;

/// Added when a value says `kept` and a number: one place per answer, chosen by the arguments. The arguments are compared to the bit,
/// so an answer from the table is the one that would be computed
const KEPT: &str = r#"/// Tables of answers, looked up by the arguments
mod tables {
    pub trait Key {
        fn mix(&self, h: u64) -> u64;
        fn same(&self, o: &Self) -> bool;
    }
    fn stir(h: u64, v: u64) -> u64 { h.rotate_left(23).wrapping_add(v.wrapping_mul(0x9E37_79B9_7F4A_7C15)) }
    impl Key for i64 { fn mix(&self, h: u64) -> u64 { stir(h, *self as u64) } fn same(&self, o: &Self) -> bool { self == o } }
    impl Key for bool { fn mix(&self, h: u64) -> u64 { stir(h, *self as u64) } fn same(&self, o: &Self) -> bool { self == o } }
    impl Key for f32 { fn mix(&self, h: u64) -> u64 { stir(h, self.to_bits() as u64) } fn same(&self, o: &Self) -> bool { self.to_bits() == o.to_bits() } }
    impl Key for f64 { fn mix(&self, h: u64) -> u64 { stir(h, self.to_bits()) } fn same(&self, o: &Self) -> bool { self.to_bits() == o.to_bits() } }
    impl Key for str { fn mix(&self, h: u64) -> u64 { self.bytes().fold(stir(h, self.len() as u64), |h, b| stir(h, b as u64)) } fn same(&self, o: &Self) -> bool { self == o } }
    impl Key for String { fn mix(&self, h: u64) -> u64 { self[..].mix(h) } fn same(&self, o: &Self) -> bool { self == o } }
    impl<T: Key> Key for [T] { fn mix(&self, h: u64) -> u64 { self.iter().fold(stir(h, self.len() as u64), |h, x| x.mix(h)) } fn same(&self, o: &Self) -> bool { self.len() == o.len() && self.iter().zip(o).all(|(a, b)| a.same(b)) } }
    impl<T: Key> Key for Vec<T> { fn mix(&self, h: u64) -> u64 { self[..].mix(h) } fn same(&self, o: &Self) -> bool { self[..].same(o) } }
    impl<T: Key, const N: usize> Key for [T; N] { fn mix(&self, h: u64) -> u64 { self.iter().fold(h, |h, x| x.mix(h)) } fn same(&self, o: &Self) -> bool { self.iter().zip(o).all(|(a, b)| a.same(b)) } }
    impl<T: Key> Key for Option<T> {
        fn mix(&self, h: u64) -> u64 { self.as_ref().map_or(stir(h, 0), |x| x.mix(stir(h, 1))) }
        fn same(&self, o: &Self) -> bool { match (self, o) { (Some(a), Some(b)) => a.same(b), (None, None) => true, _ => false } }
    }
    impl<K: Key, V: Key> Key for std::collections::BTreeMap<K, V> {
        fn mix(&self, h: u64) -> u64 { self.iter().fold(stir(h, self.len() as u64), |h, (k, v)| v.mix(k.mix(h))) }
        fn same(&self, o: &Self) -> bool { self.len() == o.len() && self.iter().zip(o).all(|(a, b)| a.0.same(b.0) && a.1.same(b.1)) }
    }
    impl<K: Key> Key for std::collections::BTreeSet<K> {
        fn mix(&self, h: u64) -> u64 { self.iter().fold(stir(h, self.len() as u64), |h, k| k.mix(h)) }
        fn same(&self, o: &Self) -> bool { self.len() == o.len() && self.iter().zip(o).all(|(a, b)| a.same(b)) }
    }
    /// Every thread has its own table. It is emptied and left alone when the arguments hardly ever come back
    pub struct Kept<K, V> { at: Vec<Option<(K, V)>>, hits: std::cell::Cell<u64>, misses: u64, off: bool }
    impl<K, V: Clone> Kept<K, V> {
        pub const fn new() -> Self { Kept { at: Vec::new(), hits: std::cell::Cell::new(0), misses: 0, off: false } }
        pub fn get(&self, room: usize, same: impl Fn(&K) -> bool) -> Option<V> {
            let (k, v) = self.at.get(room)?.as_ref()?;
            if !same(k) { return None; }
            self.hits.set(self.hits.get() + 1);
            Some(v.clone())
        }
        pub fn leave(&mut self, room: usize) -> Option<V> { Some(self.at.get_mut(room)?.take()?.1) }
        pub fn put(&mut self, n: usize, room: usize, k: impl Fn() -> K, v: V) {
            self.misses += 1;
            if self.misses >= 256 + 4 * n as u64 && self.hits.get() < self.misses / 4 { (self.at, self.off) = (Vec::new(), true); }
            if self.off { return; }
            if self.at.is_empty() { self.at.resize_with(n, || None); }
            self.at[room] = Some((k(), v));
        }
    }
    pub fn again<T: Copy>(old: Option<std::rc::Rc<[T]>>, v: Vec<T>) -> std::rc::Rc<[T]> {
        if let Some(mut o) = old {
            if let Some(x) = std::rc::Rc::get_mut(&mut o).filter(|x| x.len() == v.len()) { x.copy_from_slice(&v); return o; }
        }
        std::rc::Rc::from(v)
    }
    pub fn room(h: u64, n: usize) -> usize { ((h.wrapping_mul(0xD6E8_FEB8_6659_FD93) >> 32) * n as u64 >> 32) as usize }
}
"#;

/// Added with `live`: values in the layout of the machine code (no gaps), and the doors
const LIVE: &str = r#"
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// Machine code of a value: the place for the answer, the places of the arguments
    pub type Door = unsafe extern "C" fn(*mut u8, *const *const u8);
    /// Runs an outside value on arguments in the layout of the machine code
    pub type Host = unsafe fn(&[*const u8], *mut u8);
    pub(super) fn door(k: usize) -> Option<Door> {
        let d = DOORS[k].load(Ordering::Acquire);
        // only `kinyras::live` fills the doors, with machine code of this very shape
        (d != 0).then(|| unsafe { std::mem::transmute::<usize, Door>(d) })
    }
    pub(super) trait Pack: Sized {
        const SIZE: usize;
        unsafe fn put(&self, p: *mut u8);
        unsafe fn get(p: *const u8) -> Self;
    }
    macro_rules! plain { ($($t:ty)*) => { $(impl Pack for $t {
        const SIZE: usize = size_of::<$t>();
        unsafe fn put(&self, p: *mut u8) { unsafe { p.cast::<$t>().write_unaligned(*self) } }
        unsafe fn get(p: *const u8) -> $t { unsafe { p.cast::<$t>().read_unaligned() } }
    })* } }
    plain!(i64 f32 f64);
    impl<T: Pack, const N: usize> Pack for [T; N] {
        const SIZE: usize = N * T::SIZE;
        unsafe fn put(&self, p: *mut u8) { for (i, x) in self.iter().enumerate() { unsafe { x.put(p.add(i * T::SIZE)) } } }
        unsafe fn get(p: *const u8) -> [T; N] { std::array::from_fn(|i| unsafe { T::get(p.add(i * T::SIZE)) }) }
    }
    macro_rules! small { ($($t:ty)*) => { $(impl Pack for $t {
        const SIZE: usize = 4;
        unsafe fn put(&self, p: *mut u8) { unsafe { p.cast::<u32>().write_unaligned(*self as u32) } }
        unsafe fn get(p: *const u8) -> $t { unsafe { p.cast::<u32>().read_unaligned() as $t } }
    })* } }
    small!(u8 u16 u32 i32);
    impl Pack for bool {
        const SIZE: usize = 4;
        unsafe fn put(&self, p: *mut u8) { unsafe { p.cast::<i32>().write_unaligned(i32::from(*self)) } }
        unsafe fn get(p: *const u8) -> bool { unsafe { p.cast::<i32>().read_unaligned() != 0 } }
    }
    impl<T: Pack> Pack for Option<T> {
        const SIZE: usize = 4 + T::SIZE;
        unsafe fn put(&self, p: *mut u8) {
            unsafe {
                self.is_some().put(p);
                if let Some(x) = self { x.put(p.add(4)); }
            }
        }
        unsafe fn get(p: *const u8) -> Option<T> { unsafe { bool::get(p).then(|| T::get(p.add(4))) } }
    }
"#;

/// A type in words, shapes written out: equal words mean the same layout and the same meaning of every part
fn words(p: &Program, t: &Type) -> String {
    match t {
        Type::Shape(i) => format!("{{ {} }}", p.shapes[*i].fields.iter().map(|(n, t)| format!("{n}: {}", words(p, t))).collect::<Vec<_>>().join(", ")),
        Type::Tuple(v) => format!("({})", v.iter().map(|t| words(p, t)).collect::<Vec<_>>().join(", ")),
        Type::Opt(t) => format!("{}?", words(p, t)),
        Type::List(t) => format!("[{}]", words(p, t)),
        Type::Ref(t) => format!("&{}", words(p, t)),
        Type::Arc(t) => format!("Arc<{}>", words(p, t)),
        Type::Array(t, n) => format!("[{}; {n}]", words(p, t)),
        Type::Map(k, v) => format!("map<{}, {}>", words(p, k), words(p, v)),
        t => format!("{t:?}"),
    }
}
/// The outside values, used or not: changed source may start to use one
pub fn hosts(p: &Program) -> Vec<usize> {
    let mut v: Vec<usize> = p.index.iter().filter(|(n, k)| !n.contains('.') && p.outside.contains_key(k)).map(|x| *x.1).collect();
    v.sort_unstable();
    v
}
/// Whether Rust copies it without being told. A type of another crate may not
fn copies(p: &Program, t: &Type) -> bool {
    t.plain(&p.shapes) && !of_rust(p, t)
}
fn of_rust(p: &Program, t: &Type) -> bool {
    t.any(&p.shapes, &|t| matches!(t, Type::Shape(i) if p.shapes[*i].rust.is_some()))
}
/// Whether the bytes are the whole value, in every program
fn packs(p: &Program, t: &Type) -> bool {
    match t {
        Type::Str | Type::List(_) | Type::Map(..) | Type::Ref(_) | Type::Arc(_) => false,
        Type::Shape(i) => p.shapes[*i].choice.is_empty() && p.shapes[*i].fields.iter().all(|f| packs(p, &f.1)),
        Type::Opt(t) | Type::Array(t, _) => packs(p, t),
        Type::Tuple(v) => v.iter().all(|t| packs(p, t)),
        _ => true,
    }
}
/// The parameters and the answer of a value in words
pub fn signature(p: &Program, k: usize) -> String {
    let f = &p.funcs[k];
    format!("({}) -> {}", f.params.iter().map(|i| words(p, &f.locals[i.0].ty)).collect::<Vec<_>>().join(", "), words(p, &f.ret))
}

struct Out<'a> {
    p: &'a Program,
    /// the doors of `live` belong to `plug`
    plug: bool,
    /// values that can be swapped while the program runs; empty = no `live`
    live: Vec<usize>,
    names: Vec<String>,
    s: String,
    deep: usize,
    loops: Vec<usize>,
    count: usize,
    f: usize,
    /// the copies this value can do without
    lean: Lean,
    /// the short lists (`Lean::few`) being gathered, and the counters of their loops
    few: HashMap<Id, Id>,
    /// integers of fewer bits were written
    small: Cell<bool>,
    /// `T!` was written
    tried: Cell<bool>,
    /// `Json` was written
    loose: Cell<bool>,
    /// The lifetime written in types: none inside bodies
    life: Cell<&'static str>,
    /// lines of `text::OPS` that were written
    texts: BTreeSet<usize>,
    /// names of the items of a map: they are references to them
    items: HashSet<Id>,
    /// Places in lists that are computed from the list that changes, for the lines before the statement. None where there is no such line
    held: Option<Vec<String>>,
    /// the sources, for Rust that people go on to edit (`crate::plain`)
    plain: Option<&'a [Source]>,
    /// the comments of these lines are written
    said: BTreeSet<(u16, usize)>,
}

pub(crate) fn word(n: &str) -> String {
    let n = n.replace("::", "__").replace('.', "__");
    if ["type", "move", "box", "ref", "where", "dyn", "use", "mod", "pub", "match", "impl", "trait", "enum", "loop", "static", "const", "crate", "super", "final", "macro", "yield", "try"].contains(&n.as_str()) { format!("{n}_") } else { n }
}

/// Added when the program can fail (`T!`): `Result` read the way every other choice is read
const FILES: &str = include_str!("files.rs");
const TRIED: &str = r#"
trait KinTried<T, E> { fn kin_tag(&self) -> i64; fn Ok__0(&self) -> &T; fn Err__0(&self) -> &E; }
impl<T, E> KinTried<T, E> for Result<T, E> {
    #[inline(always)] fn kin_tag(&self) -> i64 { self.is_err() as i64 }
    #[inline(always)] fn Ok__0(&self) -> &T { match self { Ok(x) => x, _ => unreachable!() } }
    #[inline(always)] fn Err__0(&self) -> &E { match self { Err(x) => x, _ => unreachable!() } }
}
"#;
/// Added when the program holds text of files whose shape is not known: `serde_json::Value` read the way every other choice is read.
/// The number of an alternative is its place in `value Json` of `std.kin`
const LOOSE: &str = r#"
trait KinJson { fn kin_tag(&self) -> i64; fn Bool__0(&self) -> bool; fn Int__0(&self) -> i64; fn U64__0(&self) -> i64; fn Num__0(&self) -> f64; fn Str__0(&self) -> &String; fn List__0(&self) -> &Vec<serde_json::Value>; fn Map__0(&self) -> &serde_json::Map<String, serde_json::Value>; }
impl KinJson for serde_json::Value {
    fn kin_tag(&self) -> i64 {
        use serde_json::Value as V;
        match self { V::Null => 0, V::Bool(_) => 1, V::Number(n) => if n.is_i64() { 2 } else if n.is_u64() { 3 } else { 4 }, V::String(_) => 5, V::Array(_) => 6, V::Object(_) => 7 }
    }
    fn Bool__0(&self) -> bool { self.as_bool().unwrap() }
    fn Int__0(&self) -> i64 { self.as_i64().unwrap() }
    fn U64__0(&self) -> i64 { self.as_u64().unwrap() as i64 }
    fn Num__0(&self) -> f64 { self.as_f64().unwrap() }
    fn Str__0(&self) -> &String { match self { serde_json::Value::String(x) => x, _ => unreachable!() } }
    fn List__0(&self) -> &Vec<serde_json::Value> { match self { serde_json::Value::Array(x) => x, _ => unreachable!() } }
    fn Map__0(&self) -> &serde_json::Map<String, serde_json::Value> { match self { serde_json::Value::Object(x) => x, _ => unreachable!() } }
}
"#;
/// Every value that can be called (and the checks, if `tests`) as one file.
/// `json`: lets serde read and write all shapes, not only those written `as data`.
pub fn export(p: &Program, tests: bool, json: bool) -> String {
    write(p, tests, if json { Serde::All } else { Serde::Said }, Vec::new(), false, None)
}
/// The program as Rust to be kept and edited: calls stay calls, comments stay, and nothing is written that is not used
pub fn export_plain(files: &[Source], tests: bool, json: bool) -> Result<String, String> {
    let p = crate::run::parse_plain(files)?;
    let homes = names(&p).iter().filter_map(|n| n.split_once("::")).map(|(s, m)| (format!("{s}__{m}"), (s.to_string(), m.to_string()))).collect();
    Ok(crate::plain::tidy(&write(&p, tests, if json { Serde::All } else { Serde::Said }, Vec::new(), false, Some(files)), &homes))
}
/// The program as Rust whose values named in `entries` can be swapped while it runs (cargo feature `live`). Only they are `pub`,
/// so that no caller misses a swap.
pub fn export_live(p: &Program, entries: &[&str]) -> Result<String, String> {
    let mut live = Vec::new();
    for n in entries {
        let k = *p.index.get(*n).ok_or(format!("there is no value named `{n}`"))?;
        live.push(k);
    }
    let hosts = hosts(p);
    for k in live.iter().copied().chain(hosts) {
        let f = &p.funcs[k];
        if f.act {
            return Err(format!("`{}` cannot be swapped live: it is an act. Name the values it calls", f.name));
        }
        if f.params.is_empty() || f.params.iter().any(|i| i.1 || !packs(p, &f.locals[i.0].ty)) || !packs(p, &f.ret) || f.ret == Type::Unit {
            return Err(format!("`{}` cannot be swapped live: it needs parameters, and no lists, strings or `&mut`", f.name));
        }
    }
    Ok(write(p, false, Serde::Said, live, false, None))
}
/// The program as Rust whose values named in `entries` can be taken from a library while it runs (cargo feature `live`, `crate::plug`).
/// Only they are `pub`, so that no caller misses a change.
pub fn export_plug(p: &Program, entries: &[&str]) -> Result<String, String> {
    Ok(write(p, false, Serde::Said, plugs(p, entries)?, true, None))
}
/// The program as the source of such a library
pub fn library(p: &Program, entries: &[&str]) -> Result<String, String> {
    let live = plugs(p, entries)?;
    let mut o = Out { p, plug: true, live, names: names(p), s: write(p, false, Serde::None, Vec::new(), false, None), deep: 0, loops: Vec::new(), count: 0, f: 0, lean: Lean::default(), few: HashMap::new(), small: Cell::new(false), tried: Cell::new(false), loose: Cell::new(false), life: Cell::new(""), texts: BTreeSet::new(), items: HashSet::new(), held: Some(Vec::new()), plain: None, said: BTreeSet::new() };
    o.library();
    Ok(o.s)
}
fn plugs(p: &Program, entries: &[&str]) -> Result<Vec<usize>, String> {
    if let Some(k) = hosts(p).first() {
        return Err(format!("`{}` comes from outside: a program with outside values cannot be plugged", p.funcs[*k].name));
    }
    if let Some(s) = p.shapes.iter().find(|s| s.rust.is_some()) {
        return Err(format!("`{}` is a type of another crate: a program with one cannot be plugged, since a library is made without crates", s.name));
    }
    entries.iter().map(|n| {
        let k = *p.index.get(*n).ok_or(format!("there is no value named `{n}`"))?;
        let f = &p.funcs[k];
        if f.act {
            return Err(format!("`{n}` cannot be plugged: it is an act. Name the values it calls"));
        }
        if f.ret == Type::Unit || f.params.iter().any(|i| i.1) {
            return Err(format!("`{n}` cannot be plugged: it needs an answer and no `&mut`"));
        }
        if f.ret.any(&p.shapes, &|t| matches!(t, Type::Ref(_))) || f.params.iter().any(|i| f.locals[i.0].ty.borrows(&p.shapes)) {
            return Err(format!("`{n}` cannot be plugged: it takes or gives something borrowed inside another value"));
        }
        if f.ret.loose(&p.shapes) || f.params.iter().any(|i| f.locals[i.0].ty.loose(&p.shapes)) {
            return Err(format!("`{n}` cannot be plugged: it takes or gives a `Json`, and a library is made without serde"));
        }
        if reached(p, vec![k]).iter().filter_map(|k| p.funcs[*k].body.as_ref()).any(|b| { let mut x = false; each(b, &mut |e| x |= matches!(e.k, K::Data(..))); x }) {
            return Err(format!("`{n}` cannot be plugged: it reads or writes the text of files, and a library is made without serde"));
        }
        Ok(k)
    }).collect()
}
/// The name of a file as a Rust name
pub fn stem(p: &std::path::Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}
/// The shape and the name of a value `Shape::method` that Rust can hold as a method of that shape
fn home<'a>(p: &Program, n: &'a str) -> Option<(&'a str, String)> {
    let (s, m) = n.split_once("::").filter(|x| !x.1.contains('.'))?;
    // the names that Rust already has for every shape
    let taken = ["clone", "eq", "ne", "cmp", "partial_cmp", "fmt", "to_string", "kin_tag"].contains(&m);
    p.shapes.iter().any(|x| x.name == s && x.rust.is_none() && !x.fields.iter().any(|f| f.1.borrows(&p.shapes))).then(|| (s, word(m))).filter(|_| !taken)
}
fn names(p: &Program) -> Vec<String> {
    let mut names = vec![String::new(); p.funcs.len()];
    for (n, k) in &p.index {
        names[*k] = home(p, n).map_or_else(|| word(n), |(s, m)| format!("{s}::{m}"));
    }
    for (n, k) in &p.checks {
        names[*k] = word(n);
    }
    names
}
/// `clamp.f32` is `clamp` when it is the only one
fn names_plain(p: &Program) -> Vec<String> {
    let mut v = names(p);
    for (n, k) in &p.index {
        if let Some((of, t)) = n.split_once(".:") {
            let one = p.index.keys().filter(|m| m.split_once(".:").is_some_and(|x| x.0 == of)).count() == 1;
            v[*k] = if one { word(of) } else { format!("{of}_{}", t.replace("int", "i64")) };
        }
    }
    v
}
/// Which shapes serde can read and write
#[derive(Clone, Copy, PartialEq)]
enum Serde {
    /// none: the source must compile alone
    None,
    /// those written `as data`
    Said,
    All,
}
/// These values and all that they call
fn reached(p: &Program, mut want: Vec<usize>) -> BTreeSet<usize> {
    let mut all: BTreeSet<usize> = BTreeSet::new();
    while let Some(k) = want.pop() {
        if all.insert(k) {
            if let Some(b) = &p.funcs[k].body {
                each(b, &mut |e| if let K::Call(k, _) = &e.k { want.push(*k) });
            }
        }
    }
    all
}
/// The shapes that are keys of maps
fn key_shapes(p: &Program) -> BTreeSet<usize> {
    fn look(p: &Program, t: &Type, key: bool, out: &mut BTreeSet<usize>) {
        match t {
            Type::Map(k, v) => {
                look(p, k, true, out);
                look(p, v, key, out);
            }
            Type::List(t) | Type::Opt(t) | Type::Array(t, _) | Type::Ref(t) | Type::Arc(t) => look(p, t, key, out),
            Type::Tuple(v) => v.iter().for_each(|t| look(p, t, key, out)),
            Type::Shape(i) if key && out.insert(*i) => p.shapes[*i].fields.iter().for_each(|f| look(p, &f.1, true, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    p.shapes.iter().flat_map(|s| &s.fields).for_each(|f| look(p, &f.1, false, &mut out));
    p.funcs.iter().for_each(|f| f.locals.iter().map(|l| &l.ty).chain([&f.ret]).for_each(|t| look(p, t, false, &mut out)));
    out
}
/// What `std.kin` has for `Json` is only written where it is used, since it needs serde_json
fn asides(p: &Program, k: usize) -> bool {
    let f = &p.funcs[k];
    p.index.get("json_null").is_some_and(|j| p.funcs[*j].pos.file == f.pos.file) && (f.ret.loose(&p.shapes) || f.params.iter().any(|i| f.locals[i.0].ty.loose(&p.shapes)))
}
/// The traits of Rust that the shapes of the program have
fn implements(o: &mut Out, all: &BTreeSet<usize>) {
    let p = o.p;
    for t in p.traits.iter().filter(|t| t.rust.is_some()) {
        let path = t.rust.as_ref().unwrap();
        // the choice of all of them, if the program itself uses it
        for s in t.shapes.iter().chain([&t.name]) {
            let Some(first) = t.methods.first().and_then(|m| p.index.get(&format!("{s}::{}", m.name)).or(p.index.get(&format!("{s}.{}", m.name)))) else { continue };
            if !all.contains(first) { continue; }
            let _ = writeln!(o.s, "\nimpl {path} for {s} {{");
            for m in &t.methods {
                let k = p.index.get(&format!("{s}::{}", m.name)).unwrap_or_else(|| &p.index[&format!("{s}.{}", m.name)]);
                let f = &p.funcs[*k];
                let mut give = vec!["self".to_string()];
                let mut take = vec![if f.params[0].1 { "&mut self" } else { "&self" }.to_string()];
                for (n, (name, wide)) in m.params.iter().enumerate() {
                    take.push(format!("{}: {}", word(name), wide.clone().unwrap_or_else(|| o.param(*k, n + 1))));
                    give.push(format!("{}{}", word(name), if wide.is_some() { " as i64" } else { "" }));
                }
                let ret = if f.ret == Type::Unit { String::new() } else { format!(" -> {}", m.ret.clone().unwrap_or_else(|| o.gives(*k))) };
                let _ = writeln!(o.s, "    fn {}({}){ret} {{ {}({}){} }}", word(&m.name), take.join(", "), o.names[*k], give.join(", "), m.ret.as_ref().map_or(String::new(), |t| format!(" as {t}")));
            }
            o.s += "}\n";
        }
    }
}
fn write(p: &Program, tests: bool, serde: Serde, live: Vec<usize>, plug: bool, plain: Option<&[Source]>) -> String {
    let std = |k: usize| plain.is_some_and(|f| f[p.funcs[k].pos.file as usize].name == "std.kin");
    let mut want: Vec<usize> = p.index.iter().filter(|(n, k)| !n.contains('.') && p.funcs[**k].body.is_some() && !std(**k) && !asides(p, **k)).map(|x| *x.1).collect();
    if tests {
        want.extend(p.checks.iter().map(|c| c.1));
    }
    // whether files hold the shape, and the values that its defaults are
    let data = |s: &Shape| !s.tried() && match serde { Serde::None => false, Serde::Said => s.form.is_some(), Serde::All => true };
    for s in p.shapes.iter().filter(|s| data(s) && s.form.is_some() && s.choice.is_empty() && s.rust.is_none()) {
        want.extend(s.fields.iter().zip(&s.defaults).filter(|x| x.1.is_some()).map(|(f, _)| p.index[&format!("{}.{}", s.name, f.0)]));
    }
    let all = reached(p, want);
    let mut head = String::from(HEAD);
    if all.iter().any(|k| p.funcs[*k].body.is_none()) {
        head = head.replacen("use std::sync", "use super::outside::*;\nuse std::sync", 1);
    }
    if all.iter().any(|k| p.funcs[*k].pars.iter().any(|x| p.funcs[*k].locals[x.1].name != crate::tir::SIDES)) {
        head += TOGETHER;
    }
    let uses: String = p.shapes.iter().filter_map(|s| Some((s, s.rust.as_ref()?))).map(|(s, path)| if path.rsplit("::").next() == Some(&s.name) { format!("use {path};\n") } else { format!("use {path} as {};\n", s.name) }).collect();
    head = head.replacen("use std::sync", &format!("{uses}use std::sync"), 1);
    let mut o = Out { p, plug, live, names: names(p), s: head, deep: 0, loops: Vec::new(), count: 0, f: 0, lean: Lean::default(), few: HashMap::new(), small: Cell::new(false), tried: Cell::new(false), loose: Cell::new(false), life: Cell::new(""), texts: BTreeSet::new(), items: HashSet::new(), held: Some(Vec::new()), plain: None, said: BTreeSet::new() };
    o.plain = plain;
    if plain.is_some() {
        o.names = names_plain(p);
        // Rust's own casts, and the helpers first
        let (a, b) = (o.s.find("/// Casts are calls").unwrap(), o.s.find("fn sort_keys").unwrap());
        o.s.replace_range(a..b, "");
        if !(all.iter().all(|k| p.funcs[*k].places.is_none())) {
            o.s += KEPT;
        }
        all.iter().copied().filter(|k| std(*k)).for_each(|k| o.func(k));
    }
    if plain.is_some() {
        o.s += crate::plain::SPLIT;
    }
    let keys = key_shapes(p);
    let keyed = |s: &Shape| p.shapes.iter().position(|x| x.name == s.name).is_some_and(|i| keys.contains(&i));
    for s in p.shapes.iter().filter(|s| !s.choice.is_empty() && !s.tried() && !s.json()) {
        // the shapes with a trait of Rust are only a choice where the program itself needs one
        if p.traits.iter().any(|t| t.rust.is_some() && t.name == s.name) && !in_use(p, &all, &s.name) {
            continue;
        }
        o.above_shape(&s.name);
        o.choice(s, data(s), keyed(s));
    }
    for s in p.shapes.iter().filter(|s| s.choice.is_empty() && s.rust.is_none()) {
        let copy = s.fields.iter().all(|f| copies(p, &f.1));
        o.above_shape(&s.name);
        // what borrows can be written to a file, but not read from it
        let life = borrowed(s, p);
        o.life.set(life.1);
        let _ = write!(o.s, "\n#[derive(Clone, Debug, PartialEq{}{}{})]\n{}pub struct {}{} {{\n", if copy { ", Copy" } else { "" }, if keyed(s) { ", Eq, PartialOrd, Ord" } else { "" }, if !data(s) { "" } else if life.0.is_empty() { ", serde::Serialize, serde::Deserialize" } else { ", serde::Serialize" }, if data(s) && life.0.is_empty() && s.form.as_ref().is_some_and(|f| !f.open) { "#[serde(deny_unknown_fields)]\n" } else { "" }, s.name, life.0);
        for (k, (n, _)) in s.fields.iter().enumerate() {
            let said = if data(s) { o.said(s, k) } else { String::new() };
            if !said.is_empty() {
                let _ = writeln!(o.s, "    {said}");
            }
            let _ = writeln!(o.s, "    pub {}: {},", word(n), o.ty(&s.fields[k].1));
        }
        o.s += "}\n";
        o.life.set("");
        if data(s) {
            o.defaults(s);
        }
    }
    let kept: Vec<usize> = all.iter().copied().filter(|k| p.funcs[*k].places.is_some()).collect();
    if !kept.is_empty() {
        if plain.is_none() {
            o.s += KEPT;
        }
        o.keys(&kept);
    }
    let written: Vec<(usize, bool)> = all.iter().filter(|k| !std(**k)).map(|k| (*k, false)).chain(kept.iter().map(|k| (*k, true))).collect();
    let mut open: Option<String> = None;
    for (k, table) in written {
        let of = if plain.is_some() { None } else { o.names[k].split_once("::").map(|x| x.0.to_string()) };
        if of != open {
            o.s += if open.is_some() { "}\n" } else { "" };
            if let Some(s) = &of { let _ = writeln!(o.s, "\nimpl {s} {{"); }
            open = of;
        }
        if table { o.kept(k) } else { o.func(k) }
    }
    o.s += if open.is_some() { "}\n" } else { "" };
    implements(&mut o, &all);
    if plug {
        o.takes();
    } else if !o.live.is_empty() {
        o.swaps(hosts(p));
    }
    if !o.texts.is_empty() {
        o.s.push('\n');
        let mut files = false;
        for n in std::mem::take(&mut o.texts) {
            let source = (crate::text::OPS[n].source)();
            files |= source.contains("kin_files::");
            let _ = writeln!(o.s, "{source}");
        }
        if files {
            let _ = write!(o.s, "/// Files, paths and time\n#[allow(dead_code)]\nmod kin_files {{\n{}}}\n", FILES.replace("\r\n", "\n"));
        }
    }
    if o.tried.get() {
        o.s += TRIED;
    }
    if o.loose.get() {
        o.s += LOOSE;
    }
    if o.small.get() {
        if plain.is_none() {
            o.s += SMALL;
        }
        if !kept.is_empty() {
            for s in Small::ALL.map(Small::name) {
                let _ = writeln!(o.s, "impl tables::Key for {s} {{ fn mix(&self, h: u64) -> u64 {{ tables::Key::mix(&i64::from(*self), h) }} fn same(&self, o: &Self) -> bool {{ self == o }} }}");
            }
        }
    }
    o.s
}

/// Whether one of these values, or another shape, has a shape of this name in it
fn in_use(p: &Program, all: &BTreeSet<usize>, name: &str) -> bool {
    let has = |t: &Type| t.any(&p.shapes, &|t| matches!(t, Type::Shape(i) if p.shapes[*i].name == name));
    p.shapes.iter().any(|s| s.name != name && s.fields.iter().any(|f| has(&f.1))) || all.iter().any(|k| { let f = &p.funcs[*k]; has(&f.ret) || f.locals.iter().any(|l| has(&l.ty)) })
}
/// The lifetime after the name of a shape that borrows, and in its fields
fn borrowed(s: &Shape, p: &Program) -> (&'static str, &'static str) {
    if s.fields.iter().any(|f| f.1.borrows(&p.shapes)) { ("<'a>", "'a ") } else { ("", "") }
}
/// How Rust copies it. A list or a string may be a part of another, which has no `clone`
fn copied(t: &Type) -> &'static str {
    match t { Type::List(_) => "to_vec()", Type::Str => "to_string()", _ => "clone()" }
}
/// The expression inside blocks without lines
fn bare(e: &E) -> &E {
    match &e.k {
        K::Block(None, v, Some(x)) if v.iter().all(|s| matches!(s, S::Line(_))) => bare(x),
        _ => e,
    }
}

/// Whether the expression reads this name
fn uses(e: &E, i: Option<Id>) -> bool {
    let mut any = false;
    each(e, &mut |e| any |= matches!(e.k, K::Local(k) if Some(k) == i));
    any
}

const I32: Type = Type::Small(Small::I32);

/// Only numbers as they stand in the source, so that Rust can lay them out before the program runs
fn written(e: &E) -> bool {
    match &e.k {
        K::F(_) | K::D(_) | K::I(_) | K::B(_) => true,
        K::Neg(a) => matches!(a.k, K::F(_) | K::D(_)),
        K::Vec(v) | K::Tuple(v) => v.iter().map(bare).all(written),
        K::List(v) => matches!(e.ty, Type::Array(..)) && v.iter().map(bare).all(written),
        K::Fill(a, _) => matches!(e.ty, Type::Array(..)) && written(bare(a)),
        _ => false,
    }
}

/// An expression that gives a single name as it is (or copied)
fn own_name(e: &E) -> Option<Id> {
    match &e.k {
        K::Local(i) => Some(*i),
        K::Copy(a) => own_name(a),
        _ => None,
    }
}

impl Out<'_> {
    /// The comment lines right above line `n` of a file, and the comment at its end
    fn remarks(&self, file: u16, n: usize) -> Vec<String> {
        let Some(f) = self.plain else { return Vec::new() };
        let lines: Vec<&str> = f[file as usize].text.lines().collect();
        let mut v: Vec<String> = lines[..n].iter().rev().map_while(|l| l.trim().strip_prefix("//")).map(|l| l.trim().to_string()).collect();
        v.reverse();
        // a quote after the marks could mean that they stand in a string
        if let Some((code, c)) = lines[n].split_once("//") {
            if !code.trim().is_empty() && !c.contains('"') { v.push(c.trim().to_string()); }
        }
        v
    }
    fn row_of(&self, p: Pos) -> usize {
        self.plain.map_or(0, |f| f[p.file as usize].text[..p.at as usize].matches('\n').count())
    }
    fn above(&mut self, file: u16, n: usize) {
        for l in self.remarks(file, n) { let _ = writeln!(self.s, "/// {l}"); }
    }
    fn above_shape(&mut self, name: &str) {
        let Some(f) = self.plain else { return };
        for (k, f) in f.iter().enumerate() {
            if let Some(n) = f.text.lines().position(|l| l.trim_start().strip_prefix("value ").and_then(|l| l.trim_start().strip_prefix(name)).is_some_and(|l| l.starts_with([' ', '{']))) {
                self.s.push('\n');
                return self.above(k as u16, n);
            }
        }
    }
    /// The default of a field, which serde calls
    fn of_file(&self, k: usize) -> bool {
        self.p.funcs[k].name.contains('.')
    }
    /// A constant that Rust can hold as one
    fn fixed(&self, k: usize) -> bool {
        let f = &self.p.funcs[k];
        self.plain.is_some() && f.params.is_empty() && !self.of_file(k) && f.body.as_ref().is_some_and(|b| matches!(bare(b).k, K::F(_) | K::D(_) | K::I(_) | K::B(_)) || matches!(f.ret, Type::Array(..) | Type::V2 | Type::V3 | Type::Tuple(_)) && written(bare(b)))
    }
    /// How serde reads and writes field `k`
    fn said(&self, s: &Shape, k: usize) -> String {
        let name = &s.fields[k].0;
        let short = if s.choice.is_empty() { name } else { s.short(k) };
        let mut v = Vec::new();
        let tuple = s.choice.iter().any(|a| a.tuple && a.fields.contains(&k));
        let key = s.form.as_ref().map_or(short, |f| f.keys[k].as_str());
        if !tuple && key != word(short) {
            v.push(format!("rename = {key:?}"));
        }
        let own = s.choice.is_empty() && s.defaults[k].is_some() && s.form.is_some();
        if own {
            v.push(format!("default = \"{}__new\"", word(&format!("{}.{name}", s.name))));
        }
        if s.form.as_ref().is_some_and(|f| f.omit[k]) {
            v.push(if own { format!("skip_serializing_if = \"{}__same\"", word(&format!("{}.{name}", s.name))) } else { "skip_serializing_if = \"Option::is_none\"".into() });
        }
        if v.is_empty() { String::new() } else { format!("#[serde({})]", v.join(", ")) }
    }
    /// The functions that `said` names
    fn defaults(&mut self, s: &Shape) {
        if s.form.is_none() || !s.choice.is_empty() {
            return;
        }
        for (k, (n, t)) in s.fields.iter().enumerate().filter(|x| s.defaults[x.0].is_some()) {
            let (f, t) = (word(&format!("{}.{n}", s.name)), self.ty(t));
            let _ = writeln!(self.s, "fn {f}__new() -> {t} {{ {f}().clone() }}");
            if s.form.as_ref().unwrap().omit[k] {
                let _ = writeln!(self.s, "fn {f}__same(x: &{t}) -> bool {{ x == {f}() }}");
            }
        }
    }
    fn data(&mut self, d: Data, e: &E, x: &E) -> String {
        let (krate, name) = match d {
            Data::ReadJson => ("serde_json", "from_str"),
            Data::ReadToml => ("toml", "from_str"),
            Data::WriteJson => ("serde_json", "to_string"),
            Data::WriteJsonPretty => ("serde_json", "to_string_pretty"),
            Data::WriteToml => ("toml", "to_string"),
            Data::ToJson => ("serde_json", "to_value"),
            Data::FromJson => ("", ""),
        };
        if d.reads() {
            let Type::Shape(i) = e.ty else { unreachable!() };
            let t = &self.p.shapes[i].fields[1].1;
            let (t, x) = (self.ty(t), self.refer(x));
            if d == Data::FromJson {
                return format!("<{t} as serde::Deserialize>::deserialize({x}).map_err(|e: serde_json::Error| e.to_string())");
            }
            return format!("{krate}::{name}::<{t}>({x}).map_err(|e| e.to_string())");
        }
        let x = self.place(x, false);
        format!("{krate}::{name}(&{x}){}", if d == Data::WriteToml { ".map_err(|e| e.to_string())" } else { ".unwrap()" })
    }
    /// The order of two keys at these places
    fn order(&self, t: &Type, a: &str, b: &str) -> String {
        match t {
            Type::F32 | Type::F64 => format!("{a}.total_cmp(&{b})"),
            Type::Tuple(v) => {
                let mut v = v.iter().enumerate().map(|(k, t)| self.order(t, &format!("{a}.{k}"), &format!("{b}.{k}")));
                let first = v.next().unwrap();
                v.fold(first, |s, x| format!("{s}.then_with(|| {x})"))
            }
            _ => format!("Ord::cmp(&{a}, &{b})"),
        }
    }
    /// A choice is an enum. Code reads its number and its fields through functions; a field is only read after the number was looked at
    fn choice(&mut self, s: &Shape, json: bool, keyed: bool) {
        let copy = s.fields.iter().all(|f| copies(self.p, &f.1));
        let life = borrowed(s, self.p);
        self.life.set(life.1);
        if s.rust.is_some() {
            // its functions have to stand in a trait
            let from = self.s.len();
            self.reads(s, "");
            let open = self.s.split_off(from);
            let signs: String = open.lines().filter_map(|l| Some(format!("    {};\n", l.split_once(" { match self")?.0))).collect();
            let _ = writeln!(self.s, "\ntrait {0}InKin {{\n{signs}}}\nimpl{1} {0}InKin for {0}{1} {{{open}", s.name, life.0);
            self.life.set("");
            return;
        }
        let simple = s.fields.len() == 1;
        let mut how: Vec<String> = Vec::new();
        if let (true, Some(f)) = (json, &s.form) {
            how.extend((!f.open).then(|| "deny_unknown_fields".into()));
            how.extend(f.tag.iter().map(|t| format!("tag = {t:?}")));
        }
        let how = if how.is_empty() { String::new() } else { format!("#[serde({})]\n", how.join(", ")) };
        let _ = write!(self.s, "\n#[derive(Clone, Debug, PartialEq{}{}{})]\n{how}pub enum {} {{\n", if copy { ", Copy" } else { "" }, match (simple, keyed) { (true, true) => ", Eq, Hash, PartialOrd, Ord", (true, _) => ", Eq, Hash", (_, true) => ", Eq, PartialOrd, Ord", _ => "" }, if json { ", serde::Serialize, serde::Deserialize" } else { "" }, format_args!("{}{}", s.name, life.0));
        for a in &s.choice {
            if let (true, Some(f)) = (json, &s.form) {
                let key = &f.alts[s.choice.iter().position(|x| x.name == a.name).unwrap()];
                if *key != a.name {
                    let _ = writeln!(self.s, "    #[serde(rename = {key:?})]");
                }
            }
            let fields: Vec<String> = a.fields.clone().map(|k| {
                let t = &s.fields[k].1;
                let mut serde = if json { self.said(s, k) } else { String::new() };
                if !serde.is_empty() {
                    serde.push(' ');
                }
                if a.tuple { format!("{serde}{}", self.ty(t)) } else { format!("{serde}{}: {}", word(s.short(k)), self.ty(t)) }
            }).collect();
            let _ = writeln!(self.s, "    {}{},", a.name, if fields.is_empty() { String::new() } else if a.tuple { format!("({})", fields.join(", ")) } else { format!(" {{ {} }}", fields.join(", ")) });
        }
        let _ = write!(self.s, "}}\nimpl{0} {1}{0} {{", life.0, s.name);
        self.reads(s, "#[inline(always)] ");
        self.life.set("");
        if json {
            self.defaults(s);
        }
    }
    /// The functions that read a choice
    fn reads(&mut self, s: &Shape, hint: &str) {
        let n = &s.name;
        let tags: String = s.choice.iter().enumerate().map(|(i, a)| format!("{n}::{} {{ .. }} => {i}, ", a.name)).collect();
        let _ = writeln!(self.s, "\n    {hint}fn kin_tag(&self) -> i64 {{ match self {{ {tags}}} }}");
        for a in &s.choice {
            for k in a.fields.clone() {
                let other = if s.choice.len() > 1 { ", _ => unreachable!()" } else { "" };
                if self.p.traits.iter().any(|t| t.name == s.name) {
                    let _ = writeln!(self.s, "    {hint}fn {}_mut(&mut self) -> &mut {} {{ match self {{ {n}::{}(x) => x{other} }} }}", word(&s.fields[k].0), self.ty(&s.fields[k].1), a.name);
                }
                let _ = writeln!(self.s, "    {hint}fn {}(&self) -> &{} {{ match self {{ {n}::{} {{ {}: x, .. }} => x{other} }} }}", word(&s.fields[k].0), self.ty(&s.fields[k].1), a.name, if a.tuple { s.short(k).to_string() } else { word(s.short(k)) });
            }
        }
        self.s += "}\n";
    }
    /// The shapes and tuples among the arguments of these values as keys
    fn keys(&mut self, kept: &[usize]) {
        fn look(p: &Program, t: &Type, shapes: &mut BTreeSet<usize>, tuples: &mut BTreeSet<usize>) {
            match t {
                Type::List(t) | Type::Opt(t) | Type::Array(t, _) => look(p, t, shapes, tuples),
                Type::Map(k, v) => [k, v].into_iter().for_each(|t| look(p, t, shapes, tuples)),
                Type::Tuple(v) => {
                    tuples.insert(v.len());
                    v.iter().for_each(|t| look(p, t, shapes, tuples));
                }
                Type::Shape(i) => if shapes.insert(*i) {
                    p.shapes[*i].fields.iter().for_each(|f| look(p, &f.1, shapes, tuples));
                },
                _ => {}
            }
        }
        let (mut shapes, mut tuples) = (BTreeSet::new(), BTreeSet::new());
        for k in kept {
            let f = &self.p.funcs[*k];
            f.params.iter().for_each(|i| look(self.p, &f.locals[i.0].ty, &mut shapes, &mut tuples));
        }
        if shapes.iter().any(|i| self.p.shapes[*i].json()) {
            // text tells numbers apart to the bit
            self.s += "impl tables::Key for serde_json::Value { fn mix(&self, h: u64) -> u64 { tables::Key::mix(&self.to_string(), h) } fn same(&self, o: &Self) -> bool { self.to_string() == o.to_string() } }\nimpl tables::Key for serde_json::Map<String, serde_json::Value> { fn mix(&self, h: u64) -> u64 { self.iter().fold(h, |h, (k, v)| tables::Key::mix(v, tables::Key::mix(k, h))) } fn same(&self, o: &Self) -> bool { self.len() == o.len() && self.iter().zip(o).all(|(a, b)| a.0 == b.0 && tables::Key::same(a.1, b.1)) } }\n";
            shapes.retain(|i| !self.p.shapes[*i].json());
        }
        let mut choices: Vec<String> = Vec::new();
        let named: HashMap<usize, String> = shapes.iter().map(|i| (*i, self.ty(&Type::Shape(*i)))).collect();
        let mut give = |open: String, parts: Vec<String>| {
            let mix = parts.iter().fold("h".to_string(), |h, x| format!("tables::Key::mix(&self.{x}, {h})"));
            let same = parts.iter().map(|x| format!("tables::Key::same(&self.{x}, &o.{x})")).collect::<Vec<_>>().join(" && ");
            let _ = writeln!(self.s, "{open} {{ fn mix(&self, h: u64) -> u64 {{ {mix} }} fn same(&self, o: &Self) -> bool {{ {} }} }}", if same.is_empty() { "true" } else { &same });
        };
        for n in tuples {
            let v: Vec<String> = (0..n).map(|k| format!("T{k}")).collect();
            give(format!("impl<{}> tables::Key for ({},)", v.iter().map(|t| format!("{t}: tables::Key")).collect::<Vec<_>>().join(", "), v.join(", ")), (0..n).map(|k| k.to_string()).collect());
        }
        for i in shapes {
            let s = &self.p.shapes[i];
            if !s.choice.is_empty() {
                // the number of the alternative, then its fields
                let arm = |a: &Alt, by: &str| format!("{}::{}{}", if s.tried() { "Result" } else { &s.name }, a.name, if a.fields.is_empty() { String::new() } else {
                    let v: Vec<String> = a.fields.clone().map(|k| if a.tuple { format!("{by}{}", s.short(k)) } else { format!("{}: {by}{}", word(s.short(k)), s.short(k)) }).collect();
                    if a.tuple { format!("({})", v.join(", ")) } else { format!(" {{ {} }}", v.join(", ")) }
                });
                let mix: String = s.choice.iter().map(|a| format!("{} => {}, ", arm(a, "a_"), a.fields.clone().fold("h".to_string(), |h, k| format!("tables::Key::mix(a_{}, {h})", s.short(k))))).collect();
                let same: String = s.choice.iter().filter(|a| !a.fields.is_empty()).map(|a| format!("({}, {}) => {}, ", arm(a, "a_"), arm(a, "b_"), a.fields.clone().map(|k| format!("tables::Key::same(a_{0}, b_{0})", s.short(k))).collect::<Vec<_>>().join(" && "))).collect();
                choices.push(format!("impl tables::Key for {} {{ fn mix(&self, h: u64) -> u64 {{ let h = tables::Key::mix(&self.kin_tag(), h); match self {{ {mix}}} }} #[allow(unreachable_patterns)] fn same(&self, o: &Self) -> bool {{ match (self, o) {{ {same}_ => self.kin_tag() == o.kin_tag() }} }} }}\n", named[&i]));
                continue;
            }
            give(format!("impl tables::Key for {}", s.name), s.fields.iter().map(|f| word(&f.0)).collect());
        }
        self.s.extend(choices);
    }
    /// What the callers of a value with a table call: a shared answer, or the answer itself when it is small
    fn kept(&mut self, k: usize) {
        let f = &self.p.funcs[k];
        self.f = k;
        let (n, t, name) = (f.places.unwrap(), self.ty(&f.ret), self.names[k].clone());
        // a list lies beside the count of its readers, one step away instead of two
        let v = match &f.ret { r if r.flat() => t, Type::List(e) => format!("std::rc::Rc<[{}]>", self.ty(e)), _ => format!("std::rc::Rc<{t}>") };
        let args: Vec<(String, String, &Type)> = f.params.iter().enumerate().map(|(n, p)| (self.local(p.0), self.param(k, n), &f.locals[p.0].ty)).collect();
        let list = |f: &dyn Fn(usize, &(String, String, &Type)) -> String, by: &str| args.iter().enumerate().map(|(n, a)| f(n, a)).collect::<Vec<_>>().join(by);
        let call = format!("{name}({})", list(&|_, a| a.0.clone(), ", "));
        let name = self.given_name(k);
        let made = if f.ret.flat() { call.clone() } else if let Type::List(e) = &f.ret {
            // the memory of the answer that has to leave is used again
            if copies(self.p, e) { format!("tables::again(T.with(|t| t.borrow_mut().leave(at)), {call})") } else { format!("std::rc::Rc::from({call})") }
        } else { format!("std::rc::Rc::new({call})") };
        let hash = args.iter().fold("0".to_string(), |h, a| format!("tables::Key::mix({}{}, {h})", if a.2.flat() { "&" } else { "" }, a.0));
        let old = self.own("k");
        let same = list(&|n, a| format!("tables::Key::same(&{old}.{n}{}, {}{})", if matches!(a.2, Type::List(_) | Type::Str) { "[..]" } else { "" }, if a.2.flat() { "&" } else { "" }, a.0), " && ");
        let own = list(&|_, a| format!("{}.{}", a.0, copied(a.2)), ", ");
        // an answer kept from before a swap would be the old one
        let live = if self.live.is_empty() { String::new() } else { format!("    #[cfg(feature = \"live\")]\n    return {};\n", if f.ret.flat() { call.clone() } else if matches!(f.ret, Type::List(_)) { format!("std::rc::Rc::from({call})") } else { format!("std::rc::Rc::new({call})") }) };
        let _ = write!(self.s, "\nfn {name}__kept({}) -> {v} {{\n{live}    thread_local! {{ static T: std::cell::RefCell<tables::Kept<({},), {v}>> = const {{ std::cell::RefCell::new(tables::Kept::new()) }}; }}
    let at = tables::room({hash}, {n});\n    if let Some(v) = T.with(|t| t.borrow().get(at, |{old}| {same})) {{ return v; }}\n    let v: {v} = {made};
    T.with(|t| t.borrow_mut().put({n}, at, || ({own},), v.clone()));\n    v\n}}\n",
            list(&|_, a| format!("{}: {}", a.0, a.1), ", "), args.iter().map(|a| self.ty(a.2)).collect::<Vec<_>>().join(", "));
    }
    /// An expression that gives an answer shared with a table
    fn shared(&self, e: &E) -> bool {
        matches!(&e.k, K::Call(k, _) if self.p.funcs[*k].places.is_some()) && !e.ty.flat()
    }
    /// A call as it is written, before a shared answer is copied
    fn call(&mut self, k: usize, v: &[E]) -> String {
        // Rust lends a place to be changed before it computes the other arguments, so those that read the same thing are computed first
        let lent: Vec<Id> = v.iter().filter_map(|a| if let K::Mut(p) = &a.k { p.root() } else { None }).map(|i| self.lean.bottom(i)).collect();
        let mut first = String::new();
        let clash = |o: &Self, a: &E| {
            let mut any = false;
            each(a, &mut |e| if let K::Local(i) = &e.k { any |= lent.contains(&o.lean.bottom(*i)) });
            any && !matches!(a.k, K::Mut(_))
        };
        let early = v.iter().any(|a| clash(self, a));
        let a: Vec<String> = v.iter().enumerate().map(|(n, a)| match &a.k {
            K::Mut(p) => format!("&mut {}", self.place(p, true)),
            _ if early && (a.ty.flat() || clash(self, a)) => {
                let x = self.val(a);
                let _ = write!(first, "let a{n} = {x}; ");
                format!("{}a{n}", if a.ty.flat() { "" } else { "&" })
            }
            _ if a.ty.flat() => self.val(a),
            _ => self.refer(a),
        }).collect();
        let f = &self.p.funcs[k];
        let a = if f.params.first().is_some_and(|p| f.locals[p.0].name == UNSEEN) { Vec::new() } else { a };
        let call = format!("{}{}({})", self.names[k], if self.p.funcs[k].places.is_some() { "__kept" } else { "" }, a.join(", "));
        if first.is_empty() { call } else { format!("{{ {first}{call} }}") }
    }
    /// Whether something that value `k` gives back borrows from its parameters
    fn flows(&self, k: usize) -> bool {
        let f = &self.p.funcs[k];
        let gives = f.ret.borrows(&self.p.shapes) || f.params.iter().any(|p| p.1 && f.locals[p.0].ty.borrows(&self.p.shapes));
        gives && self.p.lends[k].iter().any(|x| x.own || x.within)
    }
    /// The type of the answer of value `k`
    fn gives(&self, k: usize) -> String {
        self.life.set(if self.flows(k) { "'a " } else { "'static " });
        let t = self.ty(&self.p.funcs[k].ret);
        self.life.set("");
        t
    }
    /// The parameters of a value as Rust writes them
    fn param(&self, k: usize, n: usize) -> String {
        let f = &self.p.funcs[k];
        let (i, inout) = f.params[n];
        // the answer can borrow from the parameter, or from what the parameter borrows from
        let (own, within) = if self.flows(k) { (self.p.lends[k][n].own, self.p.lends[k][n].within || inout) } else { (false, false) };
        let own = if own { "'a " } else { "" };
        self.life.set(if within { "'a " } else { "" });
        let t = match &f.locals[i].ty {
            Type::List(e) if inout && self.p.slices.contains(&(k, n)) => format!("&mut [{}]", self.ty(e)),
            t if inout => format!("&mut {}", self.ty(t)),
            Type::List(e) => format!("&{own}[{}]", self.ty(e)),
            Type::Str => format!("&{own}str"),
            t if t.flat() => self.ty(t),
            t => format!("&{own}{}", self.ty(t)),
        };
        self.life.set("");
        t
    }
    /// The module `plug` of the program
    fn takes(&mut self) {
        let n = self.live.len();
        let _ = write!(self.s, "\n/// Values of this file from a library made by `kin plug`\n#[cfg(feature = \"live\")]\npub mod plug {{{}{}", crate::plug::CALL, crate::plug::TAKE);
        let _ = writeln!(self.s, "    static DOORS: [AtomicUsize; N] = [const {{ AtomicUsize::new(0) }}; N];\n    const N: usize = {n};\n    const NAMES: &str = {:?};", self.live.iter().map(|k| self.p.funcs[*k].name.as_str()).collect::<Vec<_>>().join(","));
        self.border();
        self.s += "}\n";
    }
    /// The end of the library
    fn library(&mut self) {
        let n = self.live.len();
        let _ = write!(self.s, "\nmod plug {{{}{}    const N: usize = {n};\n", crate::plug::CALL, crate::plug::GIVE);
        let _ = writeln!(self.s, "    static SERVE: [Door; N] = [{}];", (0..n).map(|k| format!("serve{k}")).collect::<Vec<_>>().join(", "));
        for (at, k) in self.live.clone().into_iter().enumerate() {
            let a = (0..self.p.funcs[k].params.len()).map(|i| format!("(*a.add({i})).cast::<{}>().read()", self.param(k, i))).collect::<Vec<_>>().join(", ");
            let _ = writeln!(self.s, "    unsafe extern \"C\" fn serve{at}(a: *const *const (), out: unsafe extern \"C\" fn(*mut (), *const ()), to: *mut ()) -> bool {{\n        std::panic::catch_unwind(|| unsafe {{ let v = {}({a}); out(to, (&raw const v).cast()) }}).is_ok()\n    }}", self.names[k]);
        }
        self.border();
        self.s += "}\n";
    }
    /// The types of the values with doors, in words and as they lie in memory
    fn border(&mut self) {
        let p = self.p;
        self.s += "    fn shape() -> String {\n        let mut s = format!(\"lists {:?}\\n\", list());\n";
        let mut seen = Vec::new();
        fn look(p: &Program, t: &Type, seen: &mut Vec<Type>) {
            if seen.contains(t) {
                return;
            }
            seen.push(t.clone());
            match t {
                Type::Shape(i) => p.shapes[*i].fields.iter().for_each(|f| look(p, &f.1, seen)),
                Type::Tuple(v) => v.iter().for_each(|t| look(p, t, seen)),
                Type::Opt(t) | Type::List(t) | Type::Array(t, _) => look(p, t, seen),
                Type::Map(k, v) => [k, v].into_iter().for_each(|t| look(p, t, seen)),
                _ => {}
            }
        }
        for &k in &self.live {
            let f = &p.funcs[k];
            let _ = writeln!(self.s, "        s += {:?};", format!("{}{}\n", f.name, signature(p, k)));
            f.params.iter().for_each(|i| look(p, &f.locals[i.0].ty, &mut seen));
            look(p, &f.ret, &mut seen);
        }
        for t in seen {
            let ty = self.ty(&t);
            let parts: Vec<String> = match &t {
                Type::Shape(i) if p.shapes[*i].choice.is_empty() => p.shapes[*i].fields.iter().map(|f| word(&f.0)).collect(),
                Type::Tuple(v) => (0..v.len()).map(|i| i.to_string()).collect(),
                _ => Vec::new(),
            };
            let at = parts.iter().map(|n| format!("std::mem::offset_of!({ty}, {n})")).collect::<Vec<_>>().join(", ");
            let _ = writeln!(self.s, "        s += &format!(\"{} {{}} {{}} {{:?}}\\n\", size_of::<{ty}>(), align_of::<{ty}>(), [{at}] as [usize; {}]);", ty.replace('{', "{{"), parts.len());
        }
        self.s += "        s\n    }\n";
    }
    /// The line that hands a call to the library, if there is one
    fn plug(&mut self, at: usize, k: usize) {
        let a = self.p.funcs[k].params.iter().map(|(i, _)| format!("(&raw const {}).cast()", self.local(*i))).collect::<Vec<_>>().join(", ");
        let _ = writeln!(self.s, "    #[cfg(feature = \"live\")]\n    if let Some(d) = plug::door({at}) {{ return plug::ask(d, &[{a}]); }}");
    }
    /// The module `live`
    fn swaps(&mut self, hosts: Vec<usize>) {
        let p = self.p;
        let n = self.live.len();
        let _ = write!(self.s, "\n/// What `kinyras::live` needs to run changed source in this program\n#[cfg(feature = \"live\")]\npub mod live {{{LIVE}");
        let _ = writeln!(self.s, "    pub static DOORS: [AtomicUsize; {n}] = [const {{ AtomicUsize::new(0) }}; {n}];");
        self.s += "    /// Values that can be swapped, in the order of `DOORS`, with their types\n    pub const ENTRIES: &[(&str, &str)] = &[\n";
        for &k in &self.live {
            let _ = writeln!(self.s, "        ({:?}, {:?}),", p.funcs[k].name, signature(p, k));
        }
        self.s += "    ];\n    pub const HOSTS: &[(&str, &str, Host)] = &[\n";
        for &k in &hosts {
            let f = &p.funcs[k];
            let mut a = String::new();
            for (i, (l, _)) in f.params.iter().enumerate() {
                let _ = write!(a, "{}{}Pack::get(a[{i}])", if i > 0 { ", " } else { "" }, if f.locals[*l].ty.flat() { "" } else { "&" });
            }
            let _ = writeln!(self.s, "        ({:?}, {:?}, |a, out| unsafe {{ {}({a}).put(out) }}),", f.name, signature(p, k), self.names[k]);
        }
        self.s += "    ];\n";
        for s in (0..p.shapes.len()).filter(|i| packs(p, &Type::Shape(*i))).map(|i| &p.shapes[i]) {
            let mut at = 0;
            let (mut put, mut get) = (String::new(), String::new());
            for (n, t) in &s.fields {
                let _ = write!(put, "self.{0}.put(p.add({at})); ", word(n));
                let _ = write!(get, "{}: Pack::get(p.add({at})), ", word(n));
                at += rt::size(t, &p.shapes);
            }
            let _ = writeln!(self.s, "    impl Pack for {0} {{\n        const SIZE: usize = {at};\n        unsafe fn put(&self, p: *mut u8) {{ unsafe {{ {put}}} }}\n        unsafe fn get(p: *const u8) -> {0} {{ unsafe {{ {0} {{ {get}}} }} }}\n    }}", s.name);
        }
        // tuples of every length that is used
        let mut lens = BTreeSet::new();
        fn look(t: &Type, lens: &mut BTreeSet<usize>) {
            match t {
                Type::Tuple(v) => {
                    lens.insert(v.len());
                    v.iter().for_each(|t| look(t, lens));
                }
                Type::Opt(t) | Type::List(t) | Type::Array(t, _) => look(t, lens),
                _ => {}
            }
        }
        for &k in self.live.iter().chain(&hosts) {
            let f = &p.funcs[k];
            f.params.iter().for_each(|i| look(&f.locals[i.0].ty, &mut lens));
            look(&f.ret, &mut lens);
        }
        p.shapes.iter().flat_map(|s| &s.fields).for_each(|f| look(&f.1, &mut lens));
        for n in lens {
            let all = |f: &dyn Fn(usize) -> String, by: &str| (0..n).map(f).collect::<Vec<_>>().join(by);
            let before = |k: usize| (0..k).map(|i| format!(" + T{i}::SIZE")).collect::<String>();
            let _ = writeln!(self.s, "    impl<{}> Pack for ({},) {{\n        const SIZE: usize = {};\n        unsafe fn put(&self, p: *mut u8) {{ unsafe {{ {} }} }}\n        unsafe fn get(p: *const u8) -> Self {{ unsafe {{ ({},) }} }}\n    }}",
                all(&|k| format!("T{k}: Pack"), ", "), all(&|k| format!("T{k}"), ", "), all(&|k| format!("T{k}::SIZE"), " + "),
                all(&|k| format!("self.{k}.put(p.add(0{}))", before(k)), "; "), all(&|k| format!("T{k}::get(p.add(0{}))", before(k)), ", "));
        }
        self.s += "}\n";
    }
    /// The lines that hand a call to the swapped value, if there is one
    fn swap(&mut self, k: usize) {
        let Some(at) = self.live.iter().position(|x| *x == k) else { return };
        if self.plug {
            return self.plug(at, k);
        }
        let f = &self.p.funcs[k];
        let size = |t: &Type| rt::size(t, &self.p.shapes);
        let (mut make, mut put, mut args) = (String::new(), String::new(), String::new());
        for (n, (i, _)) in f.params.iter().enumerate() {
            let _ = write!(make, "let mut a{n} = [0u8; {}]; ", size(&f.locals[*i].ty));
            let _ = write!(put, "{}.put(a{n}.as_mut_ptr()); ", self.local(*i));
            let _ = write!(args, "a{n}.as_ptr(), ");
        }
        let text = format!("    #[cfg(feature = \"live\")]\n    if let Some(door) = live::door({at}) {{\n        use live::Pack;\n        {make}\n        let mut out = [0u8; {}];\n        return unsafe {{ {put}door(out.as_mut_ptr(), [{args}].as_ptr()); Pack::get(out.as_ptr()) }};\n    }}\n", size(&f.ret) + 8);
        self.s += &text;
    }
    fn ty(&self, t: &Type) -> String {
        match t {
            Type::Unit | Type::Never => "()".into(),
            Type::Bool => "bool".into(),
            Type::Int => "i64".into(),
            Type::Small(s) => {
                self.small.set(true);
                s.name().into()
            }
            Type::F32 => "f32".into(),
            Type::F64 => "f64".into(),
            Type::V2 => "[f32; 2]".into(),
            Type::V3 => "[f32; 3]".into(),
            Type::Str => "String".into(),
            Type::Ref(t) => {
                let a = self.life.get();
                match &**t {
                    Type::Str => format!("&{a}str"),
                    Type::List(t) => format!("&{a}[{}]", self.ty(t)),
                    t => format!("&{a}{}", self.ty(t)),
                }
            }
            Type::Arc(t) => match &**t {
                Type::Str => "std::sync::Arc<str>".into(),
                Type::List(t) => format!("std::sync::Arc<[{}]>", self.ty(t)),
                t => format!("std::sync::Arc<{}>", self.ty(t)),
            },
            Type::Map(k, v) if **k == Type::Str && matches!(**v, Type::Shape(i) if self.p.shapes[i].json()) => {
                self.loose.set(true);
                "serde_json::Map<String, serde_json::Value>".into()
            }
            Type::Map(k, v) if **v == Type::Unit => format!("std::collections::BTreeSet<{}>", self.ty(k)),
            Type::Map(k, v) => format!("std::collections::BTreeMap<{}, {}>", self.ty(k), self.ty(v)),
            Type::List(t) => format!("Vec<{}>", self.ty(t)),
            Type::Array(t, n) => format!("[{}; {n}]", self.ty(t)),
            Type::Opt(t) => format!("Option<{}>", self.ty(t)),
            Type::Tuple(v) => format!("({},)", v.iter().map(|t| self.ty(t)).collect::<Vec<_>>().join(", ")),
            Type::Shape(i) if self.p.shapes[*i].tried() => {
                self.tried.set(true);
                let f = &self.p.shapes[*i].fields;
                format!("Result<{}, {}>", self.ty(&f[1].1), self.ty(&f[2].1))
            }
            Type::Shape(i) if self.p.shapes[*i].json() => {
                self.loose.set(true);
                "serde_json::Value".into()
            }
            Type::Shape(i) if !self.life.get().is_empty() && t.borrows(&self.p.shapes) => format!("{}<{}>", self.p.shapes[*i].name, self.life.get().trim_end()),
            Type::Shape(i) => self.p.shapes[*i].name.clone(),
        }
    }
    fn local(&self, i: Id) -> String {
        let n = &self.p.funcs[self.f].locals[i].name;
        if i == 0 && n == "self" && self.names[self.f].contains("::") {
            return n.into();
        }
        format!("{}{}{i}", if n == "_" { "u" } else { n }, if self.plain.is_some() { "__l" } else { "_" })
    }
    /// A name for a value in between. In plain Rust the lines may leave their block, so the name is like no other
    fn own(&mut self, n: &str) -> String {
        if self.plain.is_none() { return n.into(); }
        self.count += 1;
        format!("{n}__l{}", 1_000_000 + self.count)
    }
    fn line(&mut self, s: &str) {
        for h in self.held.as_mut().map(std::mem::take).unwrap_or_default() {
            self.line(&h);
        }
        self.s.extend(std::iter::repeat_n("    ", self.deep));
        self.s += s;
        self.s.push('\n');
    }
    /// The name of a value where it is written: `method` inside `impl Shape`. `plain` puts it there itself
    fn given_name(&self, k: usize) -> String {
        match self.names[k].split_once("::") {
            Some(_) if self.plain.is_some() => self.names[k].replace("::", "__"),
            Some((_, m)) => m.into(),
            None => self.names[k].clone(),
        }
    }
    fn func(&mut self, k: usize) {
        let f = &self.p.funcs[k];
        let Some(body) = &f.body else { return };
        self.f = k;
        self.lean = lean(f, &self.p.funcs);
        self.few.clear();
        self.items.clear();
        let name = self.given_name(k);
        self.s.push('\n');
        if self.plain.is_some() {
            let n = self.row_of(f.pos);
            self.said.insert((f.pos.file, n));
            self.above(f.pos.file, n);
            if self.fixed(k) {
                let (t, v) = (self.ty(&f.ret), self.val(bare(body)));
                return self.line(&format!("pub const {name}: {t} = {v};"));
            }
        }
        if self.p.checks.iter().any(|c| c.1 == k) {
            self.line("#[test]");
            self.line(&format!("fn {name}() {{"));
        } else if f.params.is_empty() && (matches!(bare(body).k, K::F(_) | K::I(_) | K::B(_)) || matches!(f.ret, Type::Array(..)) && written(bare(body))) {
            // numbers written in the source are laid out by the compiler and need no lock
            let (t, v) = (self.ty(&f.ret), self.val(bare(body)));
            if !self.live.contains(&k) {
                self.line(&format!("{}fn {name}() -> &'static {t} {{ &{v} }}", if self.plug { "" } else { "pub " }));
                return;
            }
            self.line(&format!("pub fn {name}() -> &'static {t} {{"));
            self.swap(k);
            self.line(&format!("    &{v}"));
            self.line("}");
            return;
        } else if f.params.is_empty() {
            let t = self.gives(k);
            self.line(&format!("{}fn {name}() -> &'static {t} {{", if self.plug && !self.live.contains(&k) { "" } else { "pub " }));
            self.swap(k);
            self.line(&format!("    static V: OnceLock<{t}> = OnceLock::new();"));
            self.line("    V.get_or_init(|| {");
        } else {
            let mut ps: Vec<String> = f.params.iter().enumerate().filter(|(_, p)| f.locals[p.0].name != UNSEEN).map(|(n, (i, _))| format!("{}: {}", self.local(*i), self.param(k, n))).collect();
            let mut ret = if f.ret == Type::Unit { String::new() } else { format!(" -> {}", self.gives(k)) };
            let mut life = if self.flows(k) { "<'a>" } else { "" };
            // with one thing to borrow from, Rust needs no name for the lifetime
            let from = f.params.iter().zip(&ps).map(|(p, t)| t.matches('&').count() + 2 * usize::from(f.locals[p.0].ty.borrows(&self.p.shapes))).sum::<usize>();
            if self.plain.is_some() && !life.is_empty() && from == 1 {
                life = "";
                ps.iter_mut().for_each(|p| *p = p.replace("&'a ", "&"));
                ret = ret.replace("&'a ", "&").replace("<'a>", "<'_>");
            }
            let name = format!("{name}{life}");
            if f.act {
                self.line("/// An act: uses files, the clock or something else outside the program");
            }
            let open = if self.live.is_empty() || self.live.contains(&k) { "pub " } else { "" };
            if let (Some(n), Type::List(t)) = (self.lean.gives, &f.ret) {
                let args = f.params.iter().map(|(i, _)| self.local(*i)).collect::<Vec<_>>().join(", ");
                self.line(&format!("{open}fn {name}({}){ret} {{ {}__few({args}).to_vec() }}", ps.join(", "), self.names[k]));
                self.line(&format!("#[inline(always)]\nfn {name}__few({}) -> [{}; {n}] {{", ps.join(", "), self.ty(t)));
            } else {
                self.line(&format!("{open}fn {name}({}){ret} {{", ps.join(", ")));
            }
        }
        if !f.params.is_empty() {
            self.swap(k);
        }
        let once = f.params.is_empty() && !self.p.checks.iter().any(|c| c.1 == k);
        self.deep = 1 + usize::from(once);
        self.wanted(body, &f.ret);
        self.deep = 0;
        if once {
            self.line("    })");
        }
        self.line("}");
    }
    /// The lines of a body and its last value
    fn inside(&mut self, e: &E) {
        match &e.k {
            K::Block(None, v, last) if self.sides(v).is_none() => self.rows(v, last.as_deref()),
            _ => {
                let v = self.val(e);
                self.line(&v);
            }
        }
    }
    /// The same where nothing is wanted: an answer that the lines end with is dropped
    fn wanted(&mut self, e: &E, whole: &Type) {
        self.inside(e);
        if *whole == Type::Unit && !matches!(e.ty, Type::Unit | Type::Never) && self.s.pop().is_some() {
            self.s += ";\n";
        }
    }
    /// Lines and a last value. If the last value is a name made here, it is moved out, not copied
    fn rows(&mut self, v: &[S], last: Option<&E>) {
        self.stmts(v);
        let Some(e) = last else { return };
        match own_name(e) {
            Some(i) if !self.points(i) && v.iter().any(|s| matches!(s, S::Let(k, _) if *k == i)) => {
                let n = self.local(i);
                self.line(&n);
            }
            _ => self.inside(e),
        }
    }
    /// The lines written inside `{ }`
    fn body(&mut self, f: impl FnOnce(&mut Self)) -> String {
        let old = std::mem::take(&mut self.s);
        let held = self.held.replace(Vec::new());
        self.deep += 1;
        f(self);
        self.held = held;
        self.deep -= 1;
        let s = std::mem::replace(&mut self.s, old);
        format!("{{\n{s}{}}}", "    ".repeat(self.deep))
    }
    /// This name is a reference, so it is read with `*`
    fn points(&self, i: Id) -> bool {
        let f = &self.p.funcs[self.f];
        let l = &f.locals[i];
        l.alias.is_some() || self.lean.reads.contains(&i) || self.lean.shared.contains(&i) || f.params.iter().any(|p| p.0 == i && (p.1 || !l.ty.flat()))
    }
    fn stmts(&mut self, v: &[S]) {
        for (n, s) in v.iter().enumerate() {
            if let (S::Let(i, E { k: K::List(_), .. }), Some(S::Range(at, _, _, _))) = (s, v[n + 1..].iter().find(|s| !matches!(s, S::Line(_)))) {
                if let Some(long) = self.lean.few.get(i).copied() {
                    let empty = match &self.p.funcs[self.f].locals[*i].ty { Type::List(t) => match **t { Type::Int => "0i64".to_string(), Type::Small(s) => format!("0{}", s.name()), Type::Bool => "false".into(), Type::F64 => "0.0f64".into(), _ => "0.0f32".into() }, _ => unreachable!() };
                    self.line(&format!("let mut {} = [{empty}; {long}];", self.local(*i)));
                    self.few.insert(*i, *at);
                    continue;
                }
            }
            if let S::Let(i, E { k: K::List(x), .. }) = s {
                let next = v[n + 1..].iter().find(|s| !matches!(s, S::Line(_)));
                if let (true, Some((a, b))) = (x.is_empty(), next.and_then(|s| rounds(*i, s, &self.p.funcs[self.f]))) {
                    let (n, t, a, b) = (self.local(*i), self.ty(&self.p.funcs[self.f].locals[*i].ty), self.val(a), self.val(b));
                    if self.plain.is_some() {
                        let long = if a == "0i64" { b } else { format!("({b} - {a})") };
                        self.line(&format!("let mut {n}: {t} = Vec::with_capacity(kin_index(({long}).max(0)));"));
                        continue;
                    }
                    self.line(&format!("let mut {n}: {t} = Vec::with_capacity(kin_index(({b}).saturating_sub({a}).max(0)));"));
                    continue;
                }
            }
            self.stmt(s);
        }
    }
    fn stmt(&mut self, s: &S) {
        match s {
            S::Let(id, E { k: K::Map(Keyed::Items, m), .. }) => {
                let Type::Map(k, v) = &m[0].ty else { unreachable!() };
                let t = if **v == Type::Unit { format!("&{}", self.ty(k)) } else { format!("(&{}, &{})", self.ty(k), self.ty(v)) };
                let line = format!("let {}: Vec<{t}> = {}.iter().collect();", self.local(*id), self.place(&m[0], false));
                self.items.insert(*id);
                self.line(&line);
            }
            S::Let(id, e) => {
                let l = &self.p.funcs[self.f].locals[*id];
                let reads = self.lean.reads.contains(id);
                let (n, alias) = (self.local(*id), if reads { Some(false) } else { l.alias });
                let e = match &e.k { K::Copy(a) if reads => a, _ => e };
                let t = match (&l.ty, self.lean.few.get(id)) {
                    (Type::List(t), Some(n)) => format!("[{}; {n}]", self.ty(t)),
                    (t, _) => self.ty(t),
                };
                let line = match alias {
                    None if self.lean.shared.contains(id) => {
                        let K::Call(k, v) = &e.k else { unreachable!() };
                        format!("let {n} = {};", self.call(*k, v))
                    }
                    Some(m) => format!("let {n} = &{}{};", if m { "mut " } else { "" }, self.place(e, m)),
                    None => {
                        let mut v = self.val(e);
                        if let (K::Call(k, _), true) = (&e.k, self.lean.few.contains_key(id)) {
                            v = v.replacen(&format!("{}(", self.names[*k]), &format!("{}__few(", self.names[*k]), 1);
                        }
                        format!("let mut {n}: {t} = {v};")
                    }
                };
                self.line(&line);
            }
            S::Set(a, e) => {
                let v = self.val(e);
                let a = self.place(a, true);
                self.line(&format!("{a} = {v};"));
            }
            S::Range(i, a, b, v) => {
                let (a, b, n) = (self.val(a), self.val(b), self.local(*i));
                if let Some((_, acc)) = self.p.funcs[self.f].pars.iter().find(|p| p.0 == *i) {
                    let (out, t) = (self.local(*acc), self.ty(&self.p.funcs[self.f].locals[*acc].ty));
                    self.line(&format!("{out} = together({a}, {b}, |{n}| {{"));
                    self.deep += 1;
                    self.line(&format!("let mut {out}: {t} = Vec::new();"));
                    // a loop that runs once, so that `continue` works
                    self.looped("for _ in 0..1", v);
                    self.line(&out);
                    self.deep -= 1;
                    self.line("});");
                    return;
                }
                let head = format!("for {n} in {a}..{b}");
                self.looped(&head, v);
            }
            S::While(c, v) => {
                let held = self.held.take();
                let head = if matches!(c.k, K::B(true)) { "loop".into() } else { format!("while {}", self.val(c)) };
                self.held = held;
                self.looped(&head, v);
            }
            S::Break => {
                let l = self.loops.last().unwrap();
                self.line(&format!("break 'w{l};"));
            }
            S::Continue => {
                let l = self.loops.last().unwrap();
                self.line(&format!("continue 'w{l};"));
            }
            S::Return(None) => self.line("return;"),
            S::Return(Some(e)) => {
                // a name that ends with the return is not copied
                let v = match own_name(e) {
                    Some(i) if !self.points(i) => self.local(i),
                    _ => self.val(e),
                };
                self.line(&format!("return {v};"));
            }
            S::Leave(l, None) => self.line(&format!("break 'b{l};")),
            S::Leave(l, Some(e)) => {
                let v = self.val(e);
                self.line(&format!("break 'b{l} {v};"));
            }
            S::Expr(e) => {
                if let K::Block(None, v, None) = &e.k {
                    self.stmts(v);
                } else if !matches!((&e.k, &e.ty), (K::Local(_), Type::Unit)) {
                    let v = self.val(e);
                    self.line(&format!("{v};"));
                }
            }
            S::Line(p) => {
                let n = self.row_of(*p);
                if self.plain.is_some() && self.said.insert((p.file, n)) {
                    for l in self.remarks(p.file, n) { self.line(&format!("{}{l:?});", crate::plain::NOTE)); }
                }
            }
            S::Must(c, show, _, say) => {
                let c = self.val(c);
                let mut args = String::new();
                let mut text = say.clone().unwrap_or_default().replace('{', "{{").replace('}', "}}");
                // to be read, a check does not repeat its own two sides
                let all = self.plain.is_none();
                for (n, e) in show.iter().filter(|s| all || s.0 != "left" && s.0 != "right").take(6) {
                    let _ = write!(text, " {n}={{:?}}");
                    let _ = write!(args, ", {}", self.val(e));
                }
                self.line(&format!("assert!({c}, {text:?}{args});"));
            }
        }
    }
    fn looped(&mut self, head: &str, v: &[S]) {
        self.count += 1;
        let n = self.count;
        self.loops.push(n);
        let b = self.body(|o| o.stmts(v));
        self.loops.pop();
        self.line(&format!("'w{n}: {head} {b}"));
    }
    /// Text used as a place
    /// A place in front of a field or `len()`, where Rust goes through an Arc by itself
    fn reach(&mut self, e: &E, change: bool) -> String {
        match &e.k {
            K::Deref(a) if matches!(a.ty, Type::Arc(_)) => self.place(a, false),
            _ => self.place(e, change),
        }
    }
    fn place(&mut self, e: &E, change: bool) -> String {
        match &e.k {
            K::Local(i) => if self.points(*i) { format!("(*{})", self.local(*i)) } else { self.local(*i) },
            // a key or a value, by the reference among the items of a map
            K::Field(a, k) if matches!(&a.k, K::At(l, ..) if matches!(l.k, K::Local(i) if self.items.contains(&i))) => {
                let K::At(l, i, _) = &a.k else { unreachable!() };
                let i = self.val(i);
                format!("(*{}[kin_index({i})].{k})", self.place(l, false))
            }
            K::At(l, i, _) if matches!(l.k, K::Local(i) if self.items.contains(&i)) => {
                let i = self.val(i);
                format!("(*{}[kin_index({i})])", self.place(l, false))
            }
            K::Field(a, k) => {
                let p = self.reach(a, change);
                match &a.ty {
                    Type::Shape(i) if self.p.shapes[*i].json() && *k > 0 && e.ty.flat() => format!("{p}.{}()", word(&self.p.shapes[*i].fields[*k].0)),
                    Type::Shape(i) if !self.p.shapes[*i].choice.is_empty() => if *k == 0 { format!("{p}.kin_tag()") } else { format!("(*{p}.{}{}())", word(&self.p.shapes[*i].fields[*k].0), if change { "_mut" } else { "" }) },
                    // the crate may count with another integer
                    Type::Shape(i) if e.ty == Type::Int && !change && self.p.shapes[*i].rust.is_some() => format!("({p}.{} as i64)", word(&self.p.shapes[*i].fields[*k].0)),
                    Type::Shape(i) => format!("{p}.{}", word(&self.p.shapes[*i].fields[*k].0)),
                    _ => format!("{p}.{k}"),
                }
            }
            K::Comp(a, k) => format!("{}[{k}]", self.place(a, change)),
            K::CompAt(a, i, _) | K::At(a, i, _) => {
                let (root, mut same) = (a.root(), false);
                each(i, &mut |e| same |= change && root.is_some() && matches!(e.k, K::Local(i) if Some(i) == root));
                let mut i = format!("kin_index({})", self.val(i));
                if let (true, Some(h)) = (same, &mut self.held) {
                    // `v[len(v) - 1].tags` cannot be borrowed for a change while `v` is read
                    self.count += 1;
                    h.push(format!("let at{} = {i};", self.count));
                    i = format!("at{}", self.count);
                }
                format!("{}[{i}]", self.place(a, change))
            }
            K::Key(a, k, _) => {
                let k = self.refer(k);
                format!("(*{}.{}({k}).expect(\"there is no such key in the map\"))", self.place(a, change), if change { "get_mut" } else { "get" })
            }
            // `plain` leaves out a `*` in front of a method, which would clone the Arc in place of what it holds
            K::Deref(a) if matches!(a.ty, Type::Arc(_)) => format!("(*{}{})", self.place(a, false), if self.plain.is_some() { ".as_ref()" } else { "" }),
            K::Deref(a) => format!("(*{})", self.val(a)),
            K::S(x) => format!("(*{x:?})"),
            K::Text(n, v) if crate::text::OPS[*n].part => format!("(*{})", self.text(*n, v)),
            K::Unwrap(a, _) => format!("(*{}.{}().unwrap())", self.place(a, change), if change { "as_mut" } else { "as_ref" }),
            K::Call(k, v) if v.is_empty() && self.fixed(*k) => self.names[*k].clone(),
            K::Call(k, v) if v.is_empty() && e.place() => format!("(*{}())", self.names[*k]),
            K::Call(k, v) if self.shared(e) => format!("(*{})", self.call(*k, v)),
            K::Slice(a, i, j, _) => {
                let a = self.place(a, change);
                let end = |o: &mut Self, e: &Option<Box<E>>| e.as_ref().map_or(String::new(), |e| format!("kin_index({})", o.val(e)));
                let (i, j) = (end(self, i), end(self, j));
                format!("{a}[{i}..{j}]")
            }
            _ => format!("({})", self.val(e)),
        }
    }
    /// Text used as a reference that is only read
    fn refer(&mut self, e: &E) -> String {
        match &e.k {
            K::S(x) => format!("{x:?}"),
            K::Text(n, v) if crate::text::OPS[*n].part => self.text(*n, v),
            K::Deref(a) if matches!(a.ty, Type::Arc(_)) => if self.plain.is_some() { format!("{}.as_ref()", self.place(a, false)) } else { format!("&*{}", self.place(a, false)) },
            K::Deref(a) => self.val(a),
            _ => format!("&{}", self.place(e, false)),
        }
    }
    fn text(&mut self, n: usize, v: &[E]) -> String {
        self.texts.insert(n);
        let v: Vec<String> = v.iter().map(|a| if a.ty.flat() { self.val(a) } else { self.refer(a) }).collect();
        format!("kin_{}({})", crate::text::OPS[n].name, v.join(", "))
    }
    fn format(&mut self, s: &str, v: &[E]) -> String {
        let counts: Vec<String> = crate::text::pieces(s).unwrap_or_default().into_iter().filter_map(|p| p.1).flat_map(|h| [h.width, h.digits]).filter(|n| n.ends_with('$')).collect();
        let v: Vec<String> = v.iter().enumerate().map(|(i, a)| match &a.k {
            K::S(x) => format!(", {x:?}"),
            _ if counts.contains(&format!("{i}$")) => format!(", kin_index({})", self.val(a)),
            _ if a.ty.flat() => format!(", {}", self.val(a)),
            _ => format!(", {}", self.refer(a)),
        }).collect();
        format!("format!({s:?}{})", v.concat())
    }
    /// What is done with a map
    fn keyed(&mut self, k: Keyed, t: &Type, v: &[E]) -> String {
        if k == Keyed::Of {
            let t = self.ty(t).replacen('<', "::<", 1);
            if matches!(&v[0].k, K::List(x) if x.is_empty()) {
                return format!("{t}::new()");
            }
            return format!("{}.into_iter().collect::<{}>()", self.val(&v[0]), t.replacen("::<", "<", 1));
        }
        let set = matches!(&v[0].ty, Type::Map(_, v) if **v == Type::Unit);
        if matches!(k, Keyed::Get | Keyed::Has) {
            let k2 = self.refer(&v[1]);
            let m = self.place(&v[0], false);
            if let (Keyed::Get, Type::Opt(t), Type::Map(_, v)) = (k, t, &v[0].ty) {
                if matches!(&**t, Type::Ref(t) if t == v) {
                    return format!("{m}.get({k2}){}", if matches!(**v, Type::Str | Type::List(_)) { ".map(|x| &x[..])" } else { "" });
                }
            }
            return if k == Keyed::Get { format!("{m}.get({k2}).cloned()") } else { format!("{m}.{}({k2})", if set { "contains" } else { "contains_key" }) };
        }
        let key = self.val(&v[1]);
        let k2 = self.own("k");
        let v2 = self.own("v");
        let value = if set || k == Keyed::Remove { String::new() } else { format!("let {v2} = {}; ", self.val(&v[2])) };
        let m = self.place(&v[0], true);
        let then = match k {
            Keyed::Remove => format!("remove(&{k2})"),
            Keyed::Insert if set => format!("insert({k2})"),
            Keyed::Insert => format!("insert({k2}, {v2})"),
            _ => format!("entry({k2}).or_insert({v2});"),
        };
        format!("{{ let {k2} = {key}; {value}{m}.{then} }}")
    }
    fn many(&mut self, v: &[E]) -> String {
        v.iter().map(|e| self.val(e)).collect::<Vec<_>>().join(", ")
    }
    /// Text used as a value
    fn val(&mut self, e: &E) -> String {
        if e.place() {
            let p = self.place(e, false);
            return if e.ty.flat() || matches!(e.ty, Type::Ref(_)) { p } else { format!("{p}.{}", copied(&e.ty)) };
        }
        match &e.k {
            K::F(x) if self.plain.is_some() && x.abs() == f32::MAX => if *x > 0.0 { "f32::MAX".into() } else { "f32::MIN".into() },
            K::F(x) if x.is_finite() => format!("{}{x:?}f32{}", if *x < 0.0 { "(" } else { "" }, if *x < 0.0 { ")" } else { "" }),
            K::F(x) => if *x > 0.0 { "f32::INFINITY".into() } else if *x < 0.0 { "f32::NEG_INFINITY".into() } else { "f32::NAN".into() },
            K::D(x) => format!("({x:?}f64)"),
            K::I(x) => {
                let t = self.ty(&e.ty);
                if *x < 0 { format!("({x}{t})") } else { format!("{x}{t}") }
            }
            K::B(x) => x.to_string(),
            K::S(x) => if x.is_empty() { "String::new()".into() } else { format!("{x:?}.to_string()") },
            K::Field(..) | K::Comp(..) | K::At(..) | K::CompAt(..) | K::Unwrap(..) | K::Key(..) => {
                let p = self.place(e, false);
                if e.ty.flat() || matches!(e.ty, Type::Ref(_)) { p } else { format!("{p}.{}", copied(&e.ty)) }
            }
            K::Slice(..) => format!("{}.{}", self.place(e, false), copied(&e.ty)),
            K::Text(n, v) => {
                let s = self.text(*n, v);
                if crate::text::OPS[*n].part { format!("{s}.to_string()") } else { s }
            }
            K::Format(s, v) => self.format(s, v),
            K::Map(k, v) => self.keyed(*k, &e.ty, v),
            K::Copy(a) => {
                let p = self.place(a, false);
                if self.lean.moves.contains(&std::ptr::from_ref(e)) { p } else { format!("{p}.{}", copied(&a.ty)) }
            }
            K::Bin(op, a, b, _) => {
                let (x, y) = if a.ty.flat() { (self.val(a), self.val(b)) } else if a.ty == Type::Str { (self.place(a, false) + "[..]", self.place(b, false) + "[..]") } else { (self.place(a, false), self.place(b, false)) };
                let vec = |t: &Type| matches!(t, Type::V2 | Type::V3);
                let sign = match op {
                    Op::Add => "+",
                    Op::Sub => "-",
                    Op::Mul => "*",
                    Op::Div => "/",
                    Op::Rem => "%",
                    Op::Lt => "<",
                    Op::Le => "<=",
                    Op::Gt => ">",
                    Op::Ge => ">=",
                    Op::Eq => "==",
                    Op::Ne => "!=",
                    Op::And => "&&",
                    Op::Or => "||",
                };
                // wraps on overflow: the same as the machine code, and it does not stop in builds that check for overflow
                if let (true, Some(n)) = (a.ty.whole() && (self.plain.is_none() || a.ty != Type::Int), match op { Op::Add => Some("add"), Op::Sub => Some("sub"), Op::Mul => Some("mul"), Op::Div if a.ty == I32 => Some("div"), Op::Rem if a.ty == I32 => Some("rem"), _ => None }) {
                    return format!("({x}).wrapping_{n}({y})");
                }
                match (op, vec(&a.ty), vec(&b.ty)) {
                    (Op::Eq | Op::Ne, ..) | (_, false, false) => format!("({x} {sign} {y})"),
                    (Op::Add, ..) => format!("vadd({x}, {y})"),
                    (Op::Sub, ..) => format!("vsub({x}, {y})"),
                    (Op::Mul, true, true) => format!("vmul({x}, {y})"),
                    (Op::Mul, true, _) => format!("vscale({x}, {y})"),
                    (Op::Mul, ..) => format!("vscale({y}, {x})"),
                    (Op::Div, _, true) => format!("vdiv({x}, {y})"),
                    _ => format!("vover({x}, {y})"),
                }
            }
            K::Neg(a) => {
                let v = self.val(a);
                if a.ty.whole() && self.plain.is_none() { format!("({v}).wrapping_neg()") } else if matches!(a.ty, Type::V2 | Type::V3) { format!("vneg({v})") } else { format!("(-{v})") }
            }
            K::Not(a) => format!("(!{})", self.val(a)),
            K::Math(m, v) => self.math(*m, v),
            K::Call(k, v) => {
                let c = self.call(*k, v);
                if self.shared(e) { format!("(*{c}).{}", copied(&e.ty)) } else { c }
            }
            K::Lend(a, _) => {
                let whole = matches!(a.k, K::Slice(..)) || !matches!(a.ty, Type::Str | Type::List(_)) || matches!(a.k, K::S(_)) || matches!(a.k, K::Text(n, _) if crate::text::OPS[n].part);
                format!("{}{}", self.refer(a), if whole { "" } else { "[..]" })
            }
            K::Deref(_) => unreachable!("a place"),
            K::Share(a) => format!("std::sync::Arc::from({})", self.val(a)),
            K::Mut(_) => unreachable!("the caller writes the place to pass"),
            K::Shape(v, _) => {
                let Type::Shape(i) = e.ty else { unreachable!() };
                let s = &self.p.shapes[i];
                if let (Some(E { k: K::I(tag), .. }), false) = (v.first(), s.choice.is_empty()) {
                    let a = &s.choice[*tag as usize];
                    if s.json() {
                        self.loose.set(true);
                        let x = if a.fields.is_empty() { String::new() } else { self.val(&v[a.fields.start]) };
                        return match a.name.as_str() {
                            "Null" => "serde_json::Value::Null".into(),
                            "Bool" => format!("serde_json::Value::Bool({x})"),
                            "Str" => format!("serde_json::Value::String({x})"),
                            "List" => format!("serde_json::Value::Array({x})"),
                            "Map" => format!("serde_json::Value::Object({x})"),
                            _ => format!("serde_json::Value::from({x})"),
                        };
                    }
                    let f: Vec<String> = a.fields.clone().map(|k| if a.tuple { self.val(&v[k]) } else { format!("{}: {}", word(s.short(k)), self.val(&v[k])) }).collect();
                    let f = if f.is_empty() { String::new() } else if a.tuple { format!("({})", f.join(", ")) } else { format!(" {{ {} }}", f.join(", ")) };
                    return format!("{}::{}{f}", if s.tried() { "Result" } else { &s.name }, a.name);
                }
                let f: Vec<String> = v.iter().enumerate().map(|(k, e)| format!("{}: {}{}", word(&self.p.shapes[i].fields[k].0), self.val(e), if e.ty == Type::Int && self.p.shapes[i].rust.is_some() { " as _" } else { "" })).collect();
                format!("{} {{ {} }}", self.p.shapes[i].name, f.join(", "))
            }
            K::Tuple(v) => format!("({},)", self.many(v)),
            K::Vec(v) => format!("[{}]", self.many(v)),
            K::List(v) if matches!(e.ty, Type::Array(..)) => format!("[{}]", self.many(v)),
            K::Fill(a, _) if matches!(e.ty, Type::Array(..)) => {
                let (Type::Array(_, n), v) = (&e.ty, self.val(a)) else { unreachable!() };
                if copies(self.p, &a.ty) { format!("[{v}; {n}]") } else { format!("{{ let x = {v}; std::array::from_fn(|_| x.clone()) }}") }
            }
            K::List(v) => format!("vec![{}]", self.many(v)),
            K::Fill(a, n) => format!("vec![{}; kin_index({})]", self.val(a), self.val(n)),
            K::None => "None".into(),
            K::Some(a) => format!("Some({})", self.val(a)),
            K::IsSome(a) => format!("{}.is_some()", self.place(a, false)),
            K::If(c, a, b) => {
                let c = self.val(c);
                let a = self.body(|o| o.wanted(a, &e.ty));
                if matches!(&b.k, K::Block(None, v, None) if v.is_empty()) {
                    return format!("if {c} {a}");
                }
                let b = self.body(|o| o.wanted(b, &e.ty));
                format!("(if {c} {a} else {b})")
            }
            K::Block(None, v, Some(_)) if self.sides(v).is_some() => {
                let parts = self.sides(v).unwrap();
                let b = self.body(|o| {
                    o.line("let rest = |e| -> ! { std::panic::resume_unwind(e) };");
                    for (n, e) in parts.iter().enumerate().skip(1) {
                        let b = o.body(|o| o.inside(e));
                        o.line(&format!("let side{n} = scope.spawn(|| {b});"));
                    }
                    let b = o.body(|o| o.inside(parts[0]));
                    o.line(&format!("let side0 = {b};"));
                    let all: String = (1..parts.len()).map(|n| format!(", side{n}.join().unwrap_or_else(|e| rest(e))")).collect();
                    o.line(&format!("(side0{all})"));
                });
                format!("std::thread::scope(|scope| {b})")
            }
            K::Block(l, v, last) => {
                let b = self.body(|o| o.rows(v, last.as_deref()));
                l.map_or(format!("({b})"), |l| format!("('b{l}: {b})"))
            }
            K::Len(a) => format!("KinCast::int({}.len())", self.reach(a, false)),
            K::Push(a, x) => {
                let x = self.val(x);
                if let K::Local(acc) = &a.k {
                    if let Some(at) = self.few.get(acc) {
                        return format!("{}[kin_index({})] = {x}", self.local(*acc), self.local(*at));
                    }
                }
                if let (true, false, K::Local(_)) = (self.plain.is_some(), uses(match &e.k { K::Push(_, x) => x, _ => unreachable!() }, a.root()), &a.k) {
                    return format!("{}.push({x})", self.place(a, true));
                }
                let v = self.own("v");
                format!("{{ let {v} = {x}; {}.push({v}); }}", self.place(a, true))
            }
            K::Append(a, x) if a.ty == Type::Str => {
                // a string that is added to itself is read before it is borrowed for the change
                let (to, mut read) = (a.root().map(|i| self.lean.bottom(i)), false);
                each(x, &mut |e| read |= matches!(e.k, K::Local(i) if Some(self.lean.bottom(i)) == to));
                if read {
                    let v = self.own("v");
                    return format!("{{ let {v} = {}; {}.push_str(&{v}); }}", self.val(x), self.place(a, true));
                }
                let x = self.refer(x);
                format!("{}.push_str({x})", self.place(a, true))
            }
            K::Append(a, x) => {
                let x = self.val(x);
                let v = self.own("v");
                format!("{{ let {v} = {x}; {}.extend({v}); }}", self.place(a, true))
            }
            K::Truncate(a, n) => {
                let n = self.val(n);
                let v = self.own("n");
                format!("{{ let {v} = kin_index(({n}).max(0)); {}.truncate({v}); }}", self.place(a, true))
            }
            K::Reverse(a) => format!("{}.reverse()", self.place(a, true)),
            K::SortBy(a, k) => {
                let cmp = match &k.ty { Type::List(t) if **t == Type::Int => "i64::cmp".into(), Type::List(t) if **t == Type::F64 => "f64::total_cmp".into(), Type::List(t) if **t == Type::F32 => "f32::total_cmp".into(), Type::List(t) => format!("|a, b| {}", self.order(t, "a", "b")), _ => unreachable!() };
                let k = self.val(k);
                let v = self.own("k");
                format!("{{ let {v} = {k}; sort_keys(&mut {}, {v}, {cmp}); }}", self.place(a, true))
            }
            K::Rng(a, b) => format!("rng_new({}, {})", self.val(a), self.val(b)),
            K::Rand(a) => format!("rng_rand(&mut {})", self.place(a, true)),
            K::Data(d, v) => self.data(*d, e, &v[0]),
            K::Local(_) => unreachable!(),
        }
    }
    /// The parts of `par(a, b)`, if this block is one
    fn sides<'b>(&self, v: &'b [S]) -> Option<Vec<&'b E>> {
        let [S::Let(acc, _), S::Range(_, _, _, body)] = v else { return None };
        if self.p.funcs[self.f].locals[*acc].name != crate::tir::SIDES { return None }
        let [S::Expr(E { k: K::Push(_, x), .. })] = &body[..] else { unreachable!() };
        let (mut x, mut out) = (&**x, Vec::new());
        loop {
            let (this, rest) = match &x.k { K::If(_, a, b) => (&**a, Some(&**b)), _ => (x, None) };
            let K::Tuple(v) = &this.k else { unreachable!() };
            out.push(v.iter().find_map(|e| if let K::Some(e) = &e.k { Some(&**e) } else { None }).unwrap());
            let Some(rest) = rest else { return Some(out) };
            x = rest;
        }
    }
    fn math(&mut self, m: Math, v: &[E]) -> String {
        let a = self.val(&v[0]);
        let b = v.get(1).map(|e| self.val(e)).unwrap_or_default();
        let f = |n: &str| format!("{a}.{n}({b})");
        match m {
            Math::Sin => f("sin"),
            Math::Cos => f("cos"),
            Math::Tan => f("tan"),
            Math::Asin => f("asin"),
            Math::Acos => f("acos"),
            Math::Atan => f("atan"),
            Math::Exp => f("exp"),
            Math::Exp2 => f("exp2"),
            Math::Ln1p => f("ln_1p"),
            Math::Log2 => f("log2"),
            Math::ExpM1 => f("exp_m1"),
            Math::Ln => f("ln"),
            Math::Sqrt => f("sqrt"),
            Math::Abs => f("abs"),
            Math::IntAbs => format!("({a}).wrapping_abs()"),
            Math::Floor => f("floor"),
            Math::Ceil => f("ceil"),
            Math::Round => f("round"),
            Math::Trunc => f("trunc"),
            Math::Signum => f("signum"),
            Math::Fract => f("fract"),
            Math::Atan2 => f("atan2"),
            Math::Powf => f("powf"),
            Math::Powi => format!("{a}.powi(({b}) as i32)"),
            Math::Hypot => f("hypot"),
            Math::IntRemEuclid if v[0].ty == I32 => f("wrapping_rem_euclid"),
            Math::RemEuclid | Math::IntRemEuclid => f("rem_euclid"),
            Math::Min | Math::IntMin => f("min"),
            Math::Max | Math::IntMax => f("max"),
            Math::Finite => f("is_finite"),
            Math::F32 => format!("KinCast::real({a})"),
            Math::F64 => format!("KinCast::wide({a})"),
            Math::Int if v[0].ty == Type::Bool => format!("kin_truth({a})"),
            Math::Int => format!("KinCast::int({a})"),
            Math::FloatBits => format!("({a}.to_bits() as i64)"),
            Math::BitAnd => format!("({a} & {b})"),
            Math::BitOr => format!("({a} | {b})"),
            Math::BitXor => format!("({a} ^ {b})"),
            Math::Shl => format!("({a}).wrapping_shl(({b}) as u32)"),
            // the types without a sign fill the empty places with 0 themselves
            Math::Shr if v[0].ty == I32 => format!("((({a}) as u32).wrapping_shr(({b}) as u32) as i32)"),
            Math::Shr if v[0].ty != Type::Int => format!("({a}).wrapping_shr(({b}) as u32)"),
            Math::FromBits => format!("f32::from_bits({a})"),
            Math::U8 | Math::U16 | Math::U32 | Math::I32 => {
                self.small.set(true);
                format!("KinNarrow::{}({a})", Small::ALL.into_iter().find(|s| s.math() == m).unwrap().name())
            }
            Math::Shr => format!("((({a}) as u64).wrapping_shr(({b}) as u32) as i64)"),
            Math::TrailingZeros => format!("(({a}).trailing_zeros() as i64)"),
            Math::ReverseBits => format!("({a}).reverse_bits()"),
        }
    }
}
