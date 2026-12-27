//! What machine code calls while it runs: memory, reporting failures, outside values, strings, maps.
use crate::tir::{Keyed, Shape, Type};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Condvar, Mutex};

/// The head of a list: place, length, capacity.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct List {
    pub ptr: *mut u8,
    /// Machine code takes 8 bytes for a place everywhere
    #[cfg(target_pointer_width = "32")]
    above: u32,
    pub len: i64,
    pub cap: i64,
}
impl List {
    pub fn new(ptr: *mut u8, len: i64, cap: i64) -> List {
        List { ptr, #[cfg(target_pointer_width = "32")] above: 0, len, cap }
    }
}
pub const LIST: usize = 24;

pub fn size(t: &Type, shapes: &[Shape]) -> usize {
    match t {
        Type::Ref(t) | Type::Arc(t) => size(t, shapes),
        Type::Unit | Type::Never => 0,
        Type::Bool | Type::F32 | Type::Small(_) => 4,
        Type::Int | Type::V2 | Type::F64 => 8,
        Type::V3 => 12,
        Type::List(_) | Type::Str | Type::Map(..) => LIST,
        Type::Array(t, n) => n * size(t, shapes),
        Type::Opt(t) => 4 + size(t, shapes),
        Type::Tuple(v) => v.iter().map(|t| size(t, shapes)).sum(),
        Type::Shape(i) => shapes[*i].fields.iter().map(|f| size(&f.1, shapes)).sum(),
    }
}

/// Memory that is thrown away all at once when the thread ends.
pub struct Arena {
    blocks: Vec<Vec<u64>>,
    at: *mut u8,
    left: usize,
    used: usize,
}
impl Arena {
    pub const fn new() -> Arena {
        Arena { blocks: Vec::new(), at: std::ptr::null_mut(), left: 0, used: 0 }
    }
}
const BLOCK: usize = 1 << 20;
/// The stack of a thread that runs machine code
pub const STACK: usize = 64 << 20;
thread_local! {
    static ARENA: RefCell<Arena> = const { RefCell::new(Arena::new()) };
    #[cfg(target_family = "wasm")]
    static KEPT: RefCell<Arena> = const { RefCell::new(Arena::new()) };
    static KEEP: Cell<bool> = const { Cell::new(false) };
    static OUT: RefCell<Option<std::sync::mpsc::Sender<Failure>>> = const { RefCell::new(None) };
    static MAKING: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Why a run stopped: a site and two numbers, or the values of a failed condition.
#[derive(Clone, Debug)]
pub enum Failure {
    At(u64, i64, i64),
    Must(u64, Vec<u8>),
    Told(String),
}

pub extern "C" fn alloc(n: i64) -> *mut u8 {
    let n = (n.max(0) as usize + 7) & !7;
    // a page loads one program after another, and nothing of the one before is read again
    #[cfg(target_family = "wasm")]
    if KEEP.get() {
        KEEP.set(false);
        let p = KEPT.with_borrow_mut(|a| in_arena(a, || alloc(n as i64)));
        KEEP.set(true);
        return p;
    }
    if KEEP.get() {
        return Box::leak(vec![0u64; n / 8 + 1].into_boxed_slice()).as_mut_ptr().cast();
    }
    ARENA.with_borrow_mut(|a| {
        a.used += n;
        if n > a.left {
            // small at first: many threads live only for a moment
            let size = (a.blocks.last().map_or(0, Vec::len) * 16).clamp(4096, BLOCK);
            if n > size / 4 {
                a.blocks.push(vec![0u64; n / 8]);
                return a.blocks.last_mut().unwrap().as_mut_ptr().cast();
            }
            a.blocks.push(vec![0u64; size / 8]);
            a.at = a.blocks.last_mut().unwrap().as_mut_ptr().cast();
            a.left = size;
        }
        let p = a.at;
        a.at = unsafe { a.at.add(n) };
        a.left -= n;
        p
    })
}
/// Forgets what a run that stopped was in the middle of
#[cfg(target_family = "wasm")]
pub fn reset() {
    KEEP.set(false);
    MAKING.take();
    arena_clear();
    crate::memo::reset();
}
pub fn arena_used() -> usize {
    ARENA.with_borrow(|a| a.used)
}
/// The memory used so far. `release` goes back to this point
pub fn mark() -> (usize, *mut u8, usize) {
    ARENA.with_borrow(|a| (a.blocks.len(), a.at, a.left))
}
/// Throws away everything taken after `mark`. Only for when values made in between are never read again
pub fn release(m: (usize, *mut u8, usize)) {
    ARENA.with_borrow_mut(|a| {
        if a.at != m.1 && !m.1.is_null() {
            // newly taken memory is always 0
            let end = if a.at as usize > m.1 as usize && a.at as usize <= m.1 as usize + m.2 { a.at as usize - m.1 as usize } else { m.2 };
            unsafe { std::ptr::write_bytes(m.1, 0, end) };
        }
        a.blocks.truncate(m.0);
        (a.at, a.left) = (m.1, m.2);
    });
}
/// Throws away all memory of this thread. Values made by it must not be read any more.
pub fn arena_clear() {
    ARENA.with_borrow_mut(|a| *a = Arena::new());
}
/// Memory that other threads used for this one
pub fn arena_add(n: usize) {
    ARENA.with_borrow_mut(|a| a.used += n);
}
/// Takes memory from `other` while this runs
pub fn in_arena<X>(other: &mut Arena, f: impl FnOnce() -> X) -> X {
    ARENA.with_borrow_mut(|a| std::mem::swap(a, other));
    let x = f();
    ARENA.with_borrow_mut(|a| std::mem::swap(a, other));
    x
}
/// Memory taken inside this is given back at its end, also inside `keeping`
pub fn giving_back<X>(f: impl FnOnce() -> X) -> X {
    let old = KEEP.replace(false);
    if mark().1.is_null() {
        // so that the first block is kept
        alloc(8);
    }
    let m = mark();
    let x = f();
    release(m);
    KEEP.set(old);
    x
}
/// How many values this thread is making now: values without parameters, and steps
pub fn making() -> [usize; 2] {
    [MAKING.with_borrow(Vec::len), crate::memo::making()]
}

pub extern "C" fn grow(l: *mut List, stride: i64, need: i64) {
    unsafe {
        let mut x = l.read_unaligned();
        let cap = (x.cap * 2).max(need).max(8);
        let p = alloc(cap * stride);
        std::ptr::copy_nonoverlapping(x.ptr, p, (x.len * stride) as usize);
        (x.ptr, x.cap) = (p, cap);
        l.write_unaligned(x);
    }
}
pub extern "C" fn copy_bytes(to: *mut u8, from: *const u8, n: i64) {
    unsafe { std::ptr::copy(from, to, n as usize) }
}
pub extern "C" fn reverse(l: *const List, stride: i64) {
    unsafe {
        let x = l.read_unaligned();
        let s = stride as usize;
        let b = std::slice::from_raw_parts_mut(if x.len == 0 { std::ptr::NonNull::dangling().as_ptr() } else { x.ptr }, x.len as usize * s);
        let n = x.len as usize;
        for i in 0..n / 2 {
            for k in 0..s {
                b.swap(i * s + k, (n - 1 - i) * s + k);
            }
        }
    }
}
/// The order of two strings: -1, 0 or 1
pub extern "C" fn text_order(a: *const u8, b: *const u8) -> i64 {
    unsafe { text(a).cmp(text(b)) as i64 }
}
/// The order of two keys, as exported Rust has it
unsafe fn order(t: &Type, w: &World, a: *const u8, b: *const u8) -> std::cmp::Ordering {
    unsafe {
        fn at<T>(p: *const u8) -> T { unsafe { p.cast::<T>().read_unaligned() } }
        let row = |v: &mut dyn Iterator<Item = &Type>| {
            let mut o = 0;
            v.map(|t| { let r = order(t, w, a.add(o), b.add(o)); o += size(t, &w.shapes); r }).find(|r| r.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
        };
        match t {
            Type::Str => text(a).cmp(text(b)),
            Type::Int => at::<i64>(a).cmp(&at(b)),
            Type::Small(crate::tir::Small::I32) => at::<i32>(a).cmp(&at(b)),
            Type::Small(_) => at::<u32>(a).cmp(&at(b)),
            Type::Bool => a.read().cmp(&b.read()),
            Type::F32 => at::<f32>(a).total_cmp(&at(b)),
            Type::F64 => at::<f64>(a).total_cmp(&at(b)),
            Type::Opt(t) => a.read().cmp(&b.read()).then_with(|| if a.read() == 0 { std::cmp::Ordering::Equal } else { order(t, w, a.add(4), b.add(4)) }),
            Type::Tuple(v) => row(&mut v.iter()),
            Type::Array(t, n) => row(&mut std::iter::repeat_n(&**t, *n)),
            // the number of the alternative comes first, and the fields of the others hold the same everywhere
            Type::Shape(i) => row(&mut w.shapes[*i].fields.iter().map(|f| &f.1)),
            _ => unreachable!("the compiler lets no other type be a key"),
        }
    }
}
/// Smallest key first. Ties keep their order. `kind` is the type of the key: 0 int, 1 f32, 2 f64, otherwise the place of a `Type`
pub extern "C" fn sort_by(l: *const List, keys: *const List, stride: i64, kind: i64) {
    unsafe fn order<T: Copy>(k: List, n: usize, cmp: impl Fn(&T, &T) -> std::cmp::Ordering) -> Vec<usize> {
        let key: Vec<T> = (0..n).map(|i| unsafe { k.ptr.cast::<T>().add(i).read_unaligned() }).collect();
        let mut ix: Vec<usize> = (0..n).collect();
        ix.sort_by(|a, b| cmp(&key[*a], &key[*b]));
        ix
    }
    unsafe {
        let (x, k) = (l.read_unaligned(), keys.read_unaligned());
        let (n, s) = (x.len as usize, stride as usize);
        if n < 2 {
            return;
        }
        let ix = match kind {
            0 => order::<i64>(k, n, i64::cmp),
            1 => order::<f32>(k, n, f32::total_cmp),
            2 => order::<f64>(k, n, f64::total_cmp),
            t => {
                let t = &*(t as *const Type);
                let w = world();
                let s = size(t, &w.shapes);
                let mut ix: Vec<usize> = (0..n).collect();
                ix.sort_by(|a, b| self::order(t, w, k.ptr.add(a * s), k.ptr.add(b * s)));
                ix
            }
        };
        let b = std::slice::from_raw_parts_mut(x.ptr, n * s);
        let old = b.to_vec();
        for (to, from) in ix.into_iter().enumerate() {
            b[to * s..(to + 1) * s].copy_from_slice(&old[from * s..(from + 1) * s]);
        }
    }
}

/// The shapes and types of the running program. Machine code only knows their numbers.
pub struct World {
    pub shapes: Vec<Shape>,
    pub outside: Vec<Option<Outside>>,
    /// Parameter types and result type of each value
    pub params: Vec<Vec<Type>>,
    pub rets: Vec<Type>,
    /// Which parameters are changed
    pub lent: Vec<Vec<usize>>,
    /// Whether it is an outside value that gives an outside thing
    pub gives: Vec<bool>,
    /// Which parameters of an outside value hold an outside thing
    pub takes: Vec<Vec<usize>>,
    pub image: &'static crate::jit::Image,
}
/// An outside value: takes the places of the arguments and the place for the result. Gives a message on failure.
pub type Outside = std::sync::Arc<dyn Fn(&World, &[*const u8], *mut u8) -> Result<(), String> + Send + Sync>;

// read on every call outside, from every thread: a lock would make them wait for each other
static WORLD: AtomicPtr<World> = AtomicPtr::new(std::ptr::null_mut());
pub fn set_world(w: World) {
    WORLD.store(Box::leak(Box::new(w)), Ordering::Release);
    *MADE.0.lock().unwrap() = HashMap::new();
    #[cfg(target_family = "wasm")]
    KEPT.with_borrow_mut(|a| *a = Arena::new());
}
/// Only for `Loaded::free`
#[cfg(target_family = "wasm")]
pub(crate) fn free_world() {
    let old = WORLD.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !old.is_null() {
        drop(unsafe { Box::from_raw(old) });
    }
}
pub fn world() -> &'static World {
    // a world is never freed while its program can run
    unsafe { WORLD.load(Ordering::Acquire).as_ref() }.expect("no program is loaded yet")
}

/// Makes a list as long as another. `copy` fills it
unsafe fn items(from: *const u8, to: *mut u8, s: usize, copy: impl FnOnce(*const u8, *mut u8, usize)) {
    unsafe {
        let x = from.cast::<List>().read_unaligned();
        let p = if x.len == 0 { std::ptr::null_mut() } else { alloc(x.len * s as i64) };
        if x.len > 0 {
            copy(x.ptr, p, x.len as usize);
        }
        to.cast::<List>().write_unaligned(List::new(p, x.len, x.len));
    }
}
/// Copies anew, including the lists inside. `to` may already hold the same bytes.
pub unsafe fn deep(t: &Type, w: &World, from: *const u8, to: *mut u8) {
    unsafe {
        match t {
            Type::Str => put_text(text(from), to),
            Type::List(e) => {
                let s = size(e, &w.shapes);
                items(from, to, s, |a, b, n| if e.plain(&w.shapes) { std::ptr::copy_nonoverlapping(a, b, n * s) } else { (0..n).for_each(|i| deep(e, w, a.add(i * s), b.add(i * s))) });
            }
            Type::Map(k, v) => {
                let (ks, s) = (size(k, &w.shapes), size(k, &w.shapes) + size(v, &w.shapes));
                items(from, to, s, |a, b, n| if k.plain(&w.shapes) && v.plain(&w.shapes) { std::ptr::copy_nonoverlapping(a, b, n * s) } else {
                    for i in (0..n).map(|i| i * s) {
                        deep(k, w, a.add(i), b.add(i));
                        deep(v, w, a.add(i + ks), b.add(i + ks));
                    }
                });
            }
            Type::Opt(e) => {
                let on = from.read();
                to.cast::<u32>().write_unaligned(u32::from(on));
                if on != 0 {
                    deep(e, w, from.add(4), to.add(4));
                }
            }
            Type::Tuple(v) => {
                let mut o = 0;
                for e in v {
                    deep(e, w, from.add(o), to.add(o));
                    o += size(e, &w.shapes);
                }
            }
            Type::Shape(i) => {
                let mut o = 0;
                for (_, e) in &w.shapes[*i].fields {
                    deep(e, w, from.add(o), to.add(o));
                    o += size(e, &w.shapes);
                }
            }
            Type::Array(e, n) if !e.plain(&w.shapes) => {
                let s = size(e, &w.shapes);
                (0..*n).for_each(|i| deep(e, w, from.add(i * s), to.add(i * s)));
            }
            _ => std::ptr::copy(from, to, size(t, &w.shapes)),
        }
    }
}
pub extern "C" fn deep_copy(t: i64, from: *const u8, to: *mut u8) {
    let w = world();
    unsafe { deep(&*(t as *const Type), w, from, to) }
}

/// Whether two values are equal all the way down. Numbers are compared with `==`
pub unsafe fn equal(t: &Type, w: &World, a: *const u8, b: *const u8) -> bool {
    unsafe {
        let floats = |n: usize| (0..n).all(|k| a.cast::<f32>().add(k).read_unaligned() == b.cast::<f32>().add(k).read_unaligned());
        let row = |v: &mut dyn Iterator<Item = &Type>| {
            let mut o = 0;
            for e in v {
                if !equal(e, w, a.add(o), b.add(o)) {
                    return false;
                }
                o += size(e, &w.shapes);
            }
            true
        };
        match t {
            Type::Ref(t) | Type::Arc(t) => equal(t, w, a, b),
            Type::Unit | Type::Never => true,
            Type::Bool => a.read() == b.read(),
            Type::Int => a.cast::<i64>().read_unaligned() == b.cast::<i64>().read_unaligned(),
            Type::Small(_) => a.cast::<u32>().read_unaligned() == b.cast::<u32>().read_unaligned(),
            Type::F64 => a.cast::<f64>().read_unaligned() == b.cast::<f64>().read_unaligned(),
            Type::F32 | Type::V2 | Type::V3 => floats(t.parts()),
            Type::List(e) => {
                let (x, y) = (a.cast::<List>().read_unaligned(), b.cast::<List>().read_unaligned());
                let s = size(e, &w.shapes);
                x.len == y.len && (0..x.len as usize).all(|i| equal(e, w, x.ptr.add(i * s), y.ptr.add(i * s)))
            }
            Type::Str => text(a) == text(b),
            Type::Map(k, v) => {
                let (x, y) = (a.cast::<List>().read_unaligned(), b.cast::<List>().read_unaligned());
                let (ks, s) = (size(k, &w.shapes), size(k, &w.shapes) + size(v, &w.shapes));
                x.len == y.len && (0..x.len as usize).map(|i| i * s).all(|i| equal(k, w, x.ptr.add(i), y.ptr.add(i)) && equal(v, w, x.ptr.add(i + ks), y.ptr.add(i + ks)))
            }
            Type::Array(e, n) => row(&mut std::iter::repeat_n(&**e, *n)),
            Type::Opt(e) => a.read() == b.read() && (a.read() == 0 || equal(e, w, a.add(4), b.add(4))),
            Type::Tuple(v) => row(&mut v.iter()),
            Type::Shape(i) => row(&mut w.shapes[*i].fields.iter().map(|f| &f.1)),
        }
    }
}
pub extern "C" fn same(t: i64, a: *const u8, b: *const u8) -> i64 {
    let w = world();
    i64::from(unsafe { equal(&*(t as *const Type), w, a, b) })
}

pub fn listen(s: std::sync::mpsc::Sender<Failure>) {
    OUT.with_borrow_mut(|o| *o = Some(s));
}
/// There is no way back out of the middle of machine code, so this reports why and parks the thread.
pub fn stop(f: Failure) -> ! {
    let mark = |from: [usize; 2], f: &Failure| {
        crate::memo::failed(f, from[1]);
        MAKING.with_borrow_mut(|m| {
            let mut g = MADE.0.lock().unwrap_or_else(|e| e.into_inner());
            for k in m.drain(from[0]..) {
                g.insert(k, Made::Failed(f.clone()));
            }
            MADE.1.notify_all();
        });
    };
    let f = crate::par::failed(f, mark);
    mark([0, 0], &f);
    crate::par::leave();
    #[cfg(target_family = "wasm")]
    crate::wasm::stop(f);
    #[cfg(not(target_family = "wasm"))]
    park(f)
}
#[cfg(not(target_family = "wasm"))]
fn park(f: Failure) -> ! {
    OUT.with_borrow(|o| {
        if let Some(o) = o {
            let _ = o.send(f);
        } else {
            eprintln!("failed: {f:?}");
            std::process::exit(3);
        }
    });
    loop {
        std::thread::park();
    }
}
pub extern "C" fn fail(site: i64, a: i64, b: i64) {
    stop(Failure::At(site as u64, a, b))
}
pub extern "C" fn must(site: i64, p: *const u8, n: i64) {
    stop(Failure::Must(site as u64, unsafe { std::slice::from_raw_parts(p, n as usize) }.to_vec()))
}

pub extern "C" fn call_outside(k: i64, args: *const *const u8, n: i64, out: *mut u8) {
    let args = if n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(args, n as usize) } };
    run_outside(world(), k as usize, args, out);
    crate::memo::outside_done(world(), k as usize, args, out);
}
pub fn run_outside(w: &World, k: usize, args: &[*const u8], out: *mut u8) {
    if let Err(e) = try_outside(w, k, args, out) {
        stop(Failure::Told(e));
    }
}
pub fn try_outside(w: &World, k: usize, args: &[*const u8], out: *mut u8) -> Result<(), String> {
    match &w.outside[k] {
        Some(f) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::memo::with_real(w, k, args, |args| f(w, args, out)))).unwrap_or_else(|_| Err("an outside value panicked".into())),
        None => Err("no host program is attached to compute this value".into()),
    }
}
/// Runs one value plainly
pub fn enter(k: usize, out: *mut u8, args: *const *const u8, n: usize) {
    let w = world();
    if w.outside[k].is_some() {
        return call_outside(k as i64, args, n as i64, out);
    }
    match w.image.door(k) {
        Ok(0) => call_outside(k as i64, args, n as i64, out),
        #[cfg(target_family = "wasm")]
        Ok(d) => unsafe { crate::wasm::enter(d, out, args, n) },
        #[cfg(not(target_family = "wasm"))]
        Ok(d) => {
            let d: extern "C" fn(*mut u8, *const *const u8) = unsafe { std::mem::transmute(d) };
            d(out, args);
        }
        Err(e) => stop(Failure::Told(format!("{}\n{}", e.what, e.why))),
    }
}
/// Memory taken inside this stays after the thread ends
pub fn keeping<X>(f: impl FnOnce() -> X) -> X {
    let old = KEEP.replace(true);
    let x = f();
    KEEP.set(old);
    x
}

/// A value without parameters is computed only once.
enum Made {
    Busy,
    Done(usize),
    Failed(Failure),
}
static MADE: (std::sync::LazyLock<Mutex<HashMap<usize, Made>>>, Condvar) = (std::sync::LazyLock::new(|| Mutex::new(HashMap::new())), Condvar::new());
pub extern "C" fn made(k: i64) -> *const u8 {
    let k = k as usize;
    if let Some(p) = crate::memo::made(k) {
        return p;
    }
    {
        let mut g = MADE.0.lock().unwrap();
        loop {
            match g.get(&k) {
                None => break,
                Some(Made::Done(p)) => return *p as *const u8,
                Some(Made::Failed(f)) => {
                    let f = f.clone();
                    drop(g);
                    stop(f);
                }
                Some(Made::Busy) => g = MADE.1.wait(g).unwrap(),
            }
        }
        g.insert(k, Made::Busy);
    }
    let w = world();
    MAKING.with_borrow_mut(|m| m.push(k));
    let out = keeping(|| {
        let out = alloc(size(&w.rets[k], &w.shapes) as i64 + 8);
        enter(k, out, std::ptr::NonNull::dangling().as_ptr(), 0);
        out
    });
    MAKING.with_borrow_mut(|m| m.pop());
    crate::memo::watched(k, out);
    MADE.0.lock().unwrap().insert(k, Made::Done(out as usize));
    MADE.1.notify_all();
    out
}

/// The text of the string at this place
///
/// # Safety
/// `p` must point to a live string. The text stays as long as the memory it was made in.
pub unsafe fn text<'a>(p: *const u8) -> &'a str {
    unsafe {
        let x = p.cast::<List>().read_unaligned();
        if x.len == 0 { "" } else { std::str::from_utf8_unchecked(std::slice::from_raw_parts(x.ptr, x.len as usize)) }
    }
}
/// Makes a string at this place
///
/// # Safety
/// `p` must have room for a string.
pub unsafe fn put_text(s: &str, p: *mut u8) {
    unsafe {
        let q = if s.is_empty() { std::ptr::null_mut() } else { alloc(s.len() as i64) };
        std::ptr::copy_nonoverlapping(s.as_ptr(), if q.is_null() { std::ptr::NonNull::dangling().as_ptr() } else { q }, s.len());
        p.cast::<List>().write_unaligned(List::new(q, s.len() as i64, s.len() as i64));
    }
}
/// Refers to text that lies elsewhere. Without room of its own, so adding to it copies it first
///
/// # Safety
/// `p` must have room for a string, and the text must stay as long as it.
pub unsafe fn put_part(s: &str, p: *mut u8) {
    unsafe { p.cast::<List>().write_unaligned(List::new(s.as_ptr().cast_mut(), s.len() as i64, 0)) }
}
/// Whether a string can be cut at these two places
pub extern "C" fn cuts(p: *const u8, i: i64, j: i64) -> i64 {
    let s = unsafe { text(p) };
    i64::from(s.is_char_boundary(i as usize) && s.is_char_boundary(j as usize))
}

/// Where the key is among the items of a map, or where it would be
unsafe fn seek(k: &Type, s: usize, w: &World, m: List, key: *const u8) -> (usize, bool) {
    let (mut a, mut b) = (0, m.len as usize);
    while a < b {
        let c = (a + b) / 2;
        match unsafe { order(k, w, m.ptr.add(c * s), key) } {
            std::cmp::Ordering::Less => a = c + 1,
            std::cmp::Ordering::Greater => b = c,
            std::cmp::Ordering::Equal => return (c, true),
        }
    }
    (a, false)
}
/// The item of this key, or nothing. `t` is the type of the map
pub extern "C" fn item(t: *const Type, m: *const List, key: *const u8) -> *mut u8 {
    let w = world();
    unsafe {
        let Type::Map(k, v) = &*t else { unreachable!() };
        let (s, m) = (size(k, &w.shapes) + size(v, &w.shapes), m.read_unaligned());
        let (i, there) = seek(k, s, w, m, key);
        if there { m.ptr.add(i * s) } else { std::ptr::null_mut() }
    }
}
/// The other things done with a map (`Keyed`). `a` holds the places of the map, the key and the value
pub extern "C" fn keyed(what: i64, t: *const Type, a: *const *mut u8, out: *mut u8) {
    let w = world();
    unsafe {
        let Type::Map(k, v) = &*t else { unreachable!() };
        let (ks, vs) = (size(k, &w.shapes), size(v, &w.shapes));
        let s = ks + vs;
        let at = a.read().cast::<List>();
        if what == Keyed::Of as i64 {
            // `at` is a list made for this map
            let mut m = at.read_unaligned();
            let mut ix: Vec<usize> = (0..m.len as usize).collect();
            let key = |i: usize| m.ptr.add(i * s).cast_const();
            // the later of two with the same key comes first, and stays
            if !ix.windows(2).all(|x| order(k, w, key(x[0]), key(x[1])).is_lt()) {
                ix.sort_by(|a, b| order(k, w, key(*a), key(*b)).then(b.cmp(a)));
                ix.dedup_by(|b, a| order(k, w, key(*a), key(*b)).is_eq());
                let p = alloc((ix.len() * s) as i64);
                for (to, from) in ix.iter().enumerate() {
                    std::ptr::copy_nonoverlapping(key(*from), p.add(to * s), s);
                }
                m = List::new(p, ix.len() as i64, ix.len() as i64);
            }
            return out.cast::<List>().write_unaligned(m);
        }
        let mut m = at.read_unaligned();
        let key = a.add(1).read();
        let (i, there) = seek(k, s, w, m, key);
        if what == Keyed::Remove as i64 {
            out.cast::<u32>().write_unaligned(u32::from(there));
            if there {
                std::ptr::copy_nonoverlapping(m.ptr.add(i * s + ks), out.add(4), vs);
                std::ptr::copy(m.ptr.add((i + 1) * s), m.ptr.add(i * s), (m.len as usize - i - 1) * s);
                m.len -= 1;
                at.write_unaligned(m);
            }
            return;
        }
        let put = what == Keyed::Insert as i64;
        if put {
            // a set says whether the key is new, a map gives the value that was there
            out.cast::<u32>().write_unaligned(u32::from(there != (**v == Type::Unit)));
        }
        if there {
            if put {
                std::ptr::copy_nonoverlapping(m.ptr.add(i * s + ks), out.add(4), vs);
                std::ptr::copy_nonoverlapping(a.add(2).read(), m.ptr.add(i * s + ks), vs);
            }
            return;
        }
        if m.len == m.cap {
            grow(at, s as i64, m.len + 1);
            m = at.read_unaligned();
        }
        let p = m.ptr.add(i * s);
        std::ptr::copy(p, p.add(s), (m.len as usize - i) * s);
        std::ptr::copy_nonoverlapping(key, p, ks);
        std::ptr::copy_nonoverlapping(a.add(2).read(), p.add(ks), vs);
        m.len += 1;
        at.write_unaligned(m);
    }
}

/// Maths. Calls the Rust functions directly, so answers match to the bit.
macro_rules! math64 {
    ($($n:ident($($a:ident),*) = $e:expr;)*) => { $(pub extern "C" fn $n($($a: f64),*) -> f64 { $e })* };
}
math64! {
    sin64(x) = x.sin();
    cos64(x) = x.cos();
    tan64(x) = x.tan();
    asin64(x) = x.asin();
    acos64(x) = x.acos();
    atan64(x) = x.atan();
    exp64(x) = x.exp();
    exp2_64(x) = x.exp2();
    ln_1p_64(x) = x.ln_1p();
    log2_64(x) = x.log2();
    exp_m1_64(x) = x.exp_m1();
    ln64(x) = x.ln();
    round64(x) = x.round();
    atan264(y, x) = y.atan2(x);
    powf64(x, y) = x.powf(y);
    hypot64(x, y) = x.hypot(y);
}
macro_rules! math {
    ($($n:ident($($a:ident),*) = $e:expr;)*) => { $(pub extern "C" fn $n($($a: f32),*) -> f32 { $e })* };
}
math! {
    sin(x) = x.sin();
    cos(x) = x.cos();
    tan(x) = x.tan();
    asin(x) = x.asin();
    acos(x) = x.acos();
    atan(x) = x.atan();
    exp(x) = x.exp();
    exp2(x) = x.exp2();
    ln_1p(x) = x.ln_1p();
    log2(x) = x.log2();
    exp_m1(x) = x.exp_m1();
    ln(x) = x.ln();
    round(x) = x.round();
    atan2(y, x) = y.atan2(x);
    powf(x, y) = x.powf(y);
    hypot(x, y) = x.hypot(y);
    rem(x, y) = x % y;
    rem_euclid(x, y) = x.rem_euclid(y);
}
pub extern "C" fn powi(x: f32, n: i64) -> f32 {
    x.powi(n as i32)
}

const MULT: u64 = 6_364_136_223_846_793_005;
fn next(s: &mut (u64, u64)) -> u32 {
    let old = s.0;
    s.0 = old.wrapping_mul(MULT).wrapping_add(s.1);
    ((((old >> 18) ^ old) >> 27) as u32).rotate_right((old >> 59) as u32)
}
/// PCG32. Every seed and stream gives a different sequence.
pub extern "C" fn rng(seed: i64, stream: i64, out: *mut u8) {
    let mut s = (0u64, ((stream as u64) << 1) | 1);
    next(&mut s);
    s.0 = s.0.wrapping_add(seed as u64);
    next(&mut s);
    unsafe { out.cast::<(u64, u64)>().write_unaligned(s) }
}
pub extern "C" fn rand(p: *mut u8) -> f32 {
    unsafe {
        let p = p.cast::<(u64, u64)>();
        let mut s = p.read_unaligned();
        let x = (next(&mut s) >> 8) as f32 / (1u32 << 24) as f32;
        p.write_unaligned(s);
        x
    }
}
