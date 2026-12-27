//! Compares converted functions with the Rust they came from, while the Rust program runs (`kin-from-rust --compare`).
//! A wrapped function takes a sample of its calls: it copies what it is given, runs the old body, runs the converted one with
//! the copy, and compares the two answers and everything that was lent for changing, to the bit.
#![allow(warnings)]
#[path = "all_kin.rs"]
pub mod kin;
#[path = "doors.rs"]
mod doors;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// A value of either side
#[derive(Clone, Debug)]
pub enum V {
    Unit,
    I(i64),
    F(u32),
    D(u64),
    B(bool),
    S(String),
    /// A list, an array, a tuple, a shape
    L(Vec<V>),
    None,
    Some(Box<V>),
    /// An alternative of an enum
    C(u32, Vec<V>),
}
pub fn same(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Unit, V::Unit) | (V::None, V::None) => true,
        (V::I(a), V::I(b)) => a == b,
        // which bits a NaN has is not promised by Rust
        (V::F(a), V::F(b)) => a == b || f32::from_bits(*a).is_nan() && f32::from_bits(*b).is_nan(),
        (V::D(a), V::D(b)) => a == b || f64::from_bits(*a).is_nan() && f64::from_bits(*b).is_nan(),
        (V::B(a), V::B(b)) => a == b,
        (V::S(a), V::S(b)) => a == b,
        (V::L(a), V::L(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (V::Some(a), V::Some(b)) => same(a, b),
        (V::C(i, a), V::C(j, b)) => i == j && a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        _ => false,
    }
}
/// The first difference, in words
fn differ(a: &V, b: &V, at: String) -> Option<String> {
    if same(a, b) {
        return None;
    }
    match (a, b) {
        (V::L(x), V::L(y)) | (V::C(_, x), V::C(_, y)) if x.len() == y.len() && !matches!((a, b), (V::C(i, _), V::C(j, _)) if i != j) => x.iter().zip(y).enumerate().find_map(|(k, (a, b))| differ(a, b, format!("{at}.{k}"))),
        (V::L(x), V::L(y)) => Some(format!("{at}: {} items, not {}", y.len(), x.len())),
        (V::Some(a), V::Some(b)) => differ(a, b, at),
        (V::F(x), V::F(y)) => Some(format!("{at}: {:?}, not {:?}", f32::from_bits(*y), f32::from_bits(*x))),
        (V::D(x), V::D(y)) => Some(format!("{at}: {:?}, not {:?}", f64::from_bits(*y), f64::from_bits(*x))),
        _ => Some(format!("{at}: {}, not {}", short(b), short(a))),
    }
}
fn short(v: &V) -> String {
    let s: String = format!("{v:?}").chars().take(160).collect();
    s.replace(['\n', '\t'], " ")
}

/// Of the old program: can be copied out
pub trait Val {
    fn to(&self) -> V;
    fn weight(&self) -> usize { 1 }
}
/// Of the converted program: can be made from a copy, and copied out
pub trait Kin: Sized {
    fn of(v: &V) -> Self;
    fn out(&self) -> V;
}
macro_rules! ints { ($($t:ty)*) => { $(
    impl Val for $t { fn to(&self) -> V { V::I(*self as i64) } }
    impl Kin for $t { fn of(v: &V) -> Self { let V::I(i) = v else { panic!("door") }; *i as $t } fn out(&self) -> V { V::I(*self as i64) } }
)* } }
ints!(i64 u8 u16 u32 i32);
impl Val for u64 { fn to(&self) -> V { V::I(*self as i64) } }
impl Val for isize { fn to(&self) -> V { V::I(*self as i64) } }
// the largest usize stands for "none" and is written as the largest whole number of Kinyras
impl Val for usize { fn to(&self) -> V { V::I(if *self == usize::MAX { i64::MAX } else { *self as i64 }) } }
impl Val for f32 { fn to(&self) -> V { V::F(self.to_bits()) } }
impl Val for f64 { fn to(&self) -> V { V::D(self.to_bits()) } }
impl Val for bool { fn to(&self) -> V { V::B(*self) } }
impl Val for str { fn to(&self) -> V { V::S(self.into()) } }
impl Val for String { fn to(&self) -> V { V::S(self.clone()) } }
impl Val for () { fn to(&self) -> V { V::Unit } }
impl<T: Val + ?Sized> Val for &T { fn to(&self) -> V { (**self).to() } fn weight(&self) -> usize { (**self).weight() } }
impl<T: Val + ?Sized> Val for &mut T { fn to(&self) -> V { (**self).to() } fn weight(&self) -> usize { (**self).weight() } }
impl<T: Val> Val for [T] { fn to(&self) -> V { V::L(self.iter().map(|x| x.to()).collect()) } fn weight(&self) -> usize { 1 + self.len() * self.first().map_or(1, |x| x.weight()) } }
impl<T: Val + ?Sized> Val for std::sync::Arc<T> { fn to(&self) -> V { (**self).to() } fn weight(&self) -> usize { (**self).weight() } }
impl<T: Val> Val for Vec<T> { fn to(&self) -> V { self[..].to() } fn weight(&self) -> usize { self[..].weight() } }
impl<T: Val, const N: usize> Val for [T; N] { fn to(&self) -> V { self[..].to() } fn weight(&self) -> usize { self[..].weight() } }
impl<T: Val> Val for Option<T> { fn to(&self) -> V { self.as_ref().map_or(V::None, |x| V::Some(Box::new(x.to()))) } fn weight(&self) -> usize { self.as_ref().map_or(1, |x| x.weight()) } }
impl Kin for f32 { fn of(v: &V) -> Self { let V::F(i) = v else { panic!("door") }; f32::from_bits(*i) } fn out(&self) -> V { V::F(self.to_bits()) } }
impl Kin for f64 { fn of(v: &V) -> Self { let V::D(i) = v else { panic!("door") }; f64::from_bits(*i) } fn out(&self) -> V { V::D(self.to_bits()) } }
impl Kin for bool { fn of(v: &V) -> Self { let V::B(i) = v else { panic!("door") }; *i } fn out(&self) -> V { V::B(*self) } }
impl Kin for () { fn of(v: &V) -> Self {} fn out(&self) -> V { V::Unit } }
impl Kin for String { fn of(v: &V) -> Self { let V::S(i) = v else { panic!("door") }; i.clone() } fn out(&self) -> V { V::S(self.clone()) } }
impl Val for char { fn to(&self) -> V { V::S(self.to_string()) } }
macro_rules! said { ($($t:ty)*) => { $( impl Val for $t { fn to(&self) -> V { V::S(self.to_string()) } } )* } }
// Rust joins names with `\` on Windows, Kinyras with `/` everywhere: the same path
impl Val for std::path::Path { fn to(&self) -> V { let s = self.to_string_lossy().into_owned(); V::S(if cfg!(windows) { s.replace('\\', "/") } else { s }) } }
impl Val for std::path::PathBuf { fn to(&self) -> V { self.as_path().to() } }
impl Val for std::ffi::OsStr { fn to(&self) -> V { V::S(self.to_string_lossy().into_owned()) } }
impl Val for std::ffi::OsString { fn to(&self) -> V { self.as_os_str().to() } }
impl Val for std::time::Duration { fn to(&self) -> V { V::D(self.as_secs_f64().to_bits()) } }
// a moment has no number outside its program
impl Val for std::time::Instant { fn to(&self) -> V { V::D(0) } }
said!(std::io::Error std::num::ParseIntError std::num::ParseFloatError std::str::ParseBoolError);
// an error of `anyhow` and those of serde. come with the crates that the program uses
impl Val for Box<dyn std::error::Error> { fn to(&self) -> V { V::S(self.to_string()) } }
impl Val for Box<dyn std::error::Error + Send + Sync> { fn to(&self) -> V { V::S(self.to_string()) } }
//@errors
impl<T: Val, E: Val> Val for Result<T, E> { fn to(&self) -> V { match self { Ok(x) => V::C(0, vec![x.to()]), Err(x) => V::C(1, vec![x.to()]) } } fn weight(&self) -> usize { self.as_ref().map_or(1, |x| x.weight()) } }
impl<T: Kin, E: Kin> Kin for Result<T, E> { fn of(v: &V) -> Self { match v { V::C(0, x) => Ok(T::of(&x[0])), V::C(1, x) => Err(E::of(&x[0])), _ => panic!("door") } } fn out(&self) -> V { match self { Ok(x) => V::C(0, vec![x.out()]), Err(x) => V::C(1, vec![x.out()]) } } }
impl<K: Val, T: Val> Val for BTreeMap<K, T> { fn to(&self) -> V { V::L(self.iter().map(|x| V::L(vec![x.0.to(), x.1.to()])).collect()) } fn weight(&self) -> usize { 1 + self.iter().map(|x| x.0.weight() + x.1.weight()).sum::<usize>() } }
impl<K: Val> Val for BTreeSet<K> { fn to(&self) -> V { V::L(self.iter().map(|x| x.to()).collect()) } fn weight(&self) -> usize { 1 + self.len() } }
// one without an order is compared in the order of its keys
impl<K: Val + Ord, T: Val, S> Val for HashMap<K, T, S> { fn to(&self) -> V { let mut v: Vec<_> = self.iter().collect(); v.sort_by(|a, b| a.0.cmp(b.0)); V::L(v.iter().map(|x| V::L(vec![x.0.to(), x.1.to()])).collect()) } fn weight(&self) -> usize { 1 + self.iter().map(|x| x.0.weight() + x.1.weight()).sum::<usize>() } }
impl<K: Val + Ord, S> Val for HashSet<K, S> { fn to(&self) -> V { let mut v: Vec<_> = self.iter().collect(); v.sort(); V::L(v.iter().map(|x| x.to()).collect()) } fn weight(&self) -> usize { 1 + self.len() } }
impl<K: Kin + Ord, T: Kin> Kin for BTreeMap<K, T> { fn of(v: &V) -> Self { let v: Vec<(K, T)> = Kin::of(v); v.into_iter().collect() } fn out(&self) -> V { V::L(self.iter().map(|x| V::L(vec![x.0.out(), x.1.out()])).collect()) } }
impl<K: Kin + Ord> Kin for BTreeSet<K> { fn of(v: &V) -> Self { let v: Vec<K> = Kin::of(v); v.into_iter().collect() } fn out(&self) -> V { V::L(self.iter().map(|x| x.out()).collect()) } }
impl<T: Kin> Kin for Vec<T> { fn of(v: &V) -> Self { let V::L(i) = v else { panic!("door") }; i.iter().map(T::of).collect() } fn out(&self) -> V { V::L(self.iter().map(|x| x.out()).collect()) } }
impl<T: Kin, const N: usize> Kin for [T; N] { fn of(v: &V) -> Self { let v: Vec<T> = Kin::of(v); v.try_into().ok().expect("door") } fn out(&self) -> V { V::L(self.iter().map(|x| x.out()).collect()) } }
impl<T: Kin> Kin for std::sync::Arc<T> { fn of(v: &V) -> Self { T::of(v).into() } fn out(&self) -> V { (**self).out() } }
impl<T: Kin> Kin for std::sync::Arc<[T]> { fn of(v: &V) -> Self { <Vec<T>>::of(v).into() } fn out(&self) -> V { V::L(self.iter().map(|x| x.out()).collect()) } }
impl Kin for std::sync::Arc<str> { fn of(v: &V) -> Self { String::of(v).into() } fn out(&self) -> V { V::S(self.to_string()) } }
impl<T: Kin> Kin for Option<T> { fn of(v: &V) -> Self { match v { V::None => None, V::Some(x) => Some(T::of(x)), _ => panic!("door") } } fn out(&self) -> V { self.as_ref().map_or(V::None, |x| V::Some(Box::new(x.out()))) } }
macro_rules! tuples { ($(($($t:ident $k:tt)*))*) => { $(
    impl<$($t: Val),*> Val for ($($t,)*) { fn to(&self) -> V { V::L(vec![$(self.$k.to()),*]) } fn weight(&self) -> usize { 0 $(+ self.$k.weight())* } }
    impl<$($t: Kin),*> Kin for ($($t,)*) { fn of(v: &V) -> Self { let V::L(i) = v else { panic!("door") }; ($($t::of(&i[$k]),)*) } fn out(&self) -> V { V::L(vec![$(self.$k.out()),*]) } }
)* } }
tuples!((A 0) (A 0 B 1) (A 0 B 1 C 2) (A 0 B 1 C 2 D 3) (A 0 B 1 C 2 D 3 E 4) (A 0 B 1 C 2 D 3 E 4 F 5) (A 0 B 1 C 2 D 3 E 4 F 5 G 6) (A 0 B 1 C 2 D 3 E 4 F 5 G 6 H 7) (A 0 B 1 C 2 D 3 E 4 F 5 G 6 H 7 I 8) (A 0 B 1 C 2 D 3 E 4 F 5 G 6 H 7 I 8 J 9));

const MOST: usize = doors::MOST;
static CALLS: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static TOOK: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static GOOD: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static BAD: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static THROUGH: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];

thread_local! {
    /// The converted functions that ran in this comparison
    static RAN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static ON: Cell<bool> = const { Cell::new(false) };
}
pub fn enter(id: u32) {
    if ON.get() {
        RAN.with_borrow_mut(|v| if v.len() < 100_000 && v.last() != Some(&id) { v.push(id) });
    }
}
fn log(s: &str) {
    let Ok(p) = std::env::var("KIN_COMPARE_LOG") else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(p) {
        let _ = f.write_all(format!("{s}\n").as_bytes());
    }
}
pub struct Call {
    id: u32,
    args: Vec<V>,
}
/// Whether this call is compared: the first ones, then ever fewer, as long as the comparing takes less than about two seconds
pub fn take(id: u32, weight: impl Fn() -> usize, args: impl Fn() -> Vec<V>) -> Option<Call> {
    let k = id as usize;
    let n = CALLS[k].fetch_add(1, Relaxed);
    if n >= 48 && !(n % 64 == 0 && n < 4096) && !n.is_power_of_two() || TOOK[k].load(Relaxed) > 2_000_000 || BAD[k].load(Relaxed) > 2 {
        return None;
    }
    if weight() > 2_000_000 {
        if n == 0 {
            log(&format!("big\t{id}"));
        }
        return None;
    }
    if n == 0 {
        log(&format!("called\t{id}"));
    }
    Some(Call { id, args: args() })
}
/// `ret` and `lent` are what the old function left behind
pub fn compare(c: Call, ret: V, lent: Vec<V>) {
    let (id, k) = (c.id, c.id as usize);
    let t = Instant::now();
    let hook = ON.replace(true);
    RAN.with_borrow_mut(|v| v.clear());
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| doors::call(id, &c.args)));
    ON.set(hook);
    let why = match &got {
        Err(e) => Some(format!("stopped: {}", e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default().replace(['\n', '\t'], " "))),
        Ok((r, l)) => differ(&ret, r, "answer".into()).or_else(|| lent.iter().zip(l).enumerate().find_map(|(k, (a, b))| differ(a, b, format!("lent {k}")))),
    };
    TOOK[k].fetch_add(t.elapsed().as_micros() as u64 + 1, Relaxed);
    match why {
        Some(why) => {
            if BAD[k].fetch_add(1, Relaxed) < 2 {
                log(&format!("bad\t{id}\t{why}\t{}", c.args.iter().map(short).collect::<Vec<_>>().join(" ; ")));
            }
        }
        None => {
            if (GOOD[k].fetch_add(1, Relaxed) + 1).is_power_of_two() {
                log(&format!("good\t{id}\t{}", GOOD[k].load(Relaxed)));
            }
            RAN.with_borrow_mut(|v| {
                v.sort_unstable();
                v.dedup();
                v.iter().filter(|i| **i != id && THROUGH[**i as usize].fetch_add(1, Relaxed) == 0).for_each(|i| log(&format!("through\t{i}\t{id}")));
            });
        }
    }
}
/// A constant: its value is compared once
pub fn constant(id: u32, v: V) {
    compare(Call { id, args: Vec::new() }, v, Vec::new());
}
