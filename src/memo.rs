//! Recomputing only what changed. For each step (`key::Keys::step`) it records what it was given, which steps it called and what they returned, and what it gave.
//!
//! On the next run, if there is a record with the same code key and the same arguments, the calls in it are confirmed one by one. If every answer is unchanged,
//! the step is not run. If the code of one call has changed, only that call is run, and if its answer is the same it stops there.
//! A parameter that is changed (`&mut`) is both an argument and a result.
//! Failures (a `must` that does not hold) are not recorded. The number of an outside thing (a shape with the single field `outside: int`) differs on every run, so the call that made it is recorded instead.
//! An outside thing revived from a record is not made until an outside value really uses it. Until then it only has a negative number.
use crate::key::{Keys, Use};
use crate::rt::{self, Failure, List, World, size};
use crate::store::{Entry, Store, hash};
use crate::tir::Type;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Off: runs plainly, without steps. Watch: runs everything without skipping and only records a hash of each step's result. On.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Off,
    Watch,
    On,
}

pub struct Memo {
    pub mode: Mode,
    pub keys: Keys,
    pub store: Arc<Store>,
    /// For each field of a shape, the text of its default
    plain: Vec<Vec<Option<Vec<u8>>>>,
    by_id: HashMap<u128, usize>,
    cells: Mutex<HashMap<u128, Cell>>,
    wake: Condvar,
    /// Where values without parameters are unpacked
    kept: Mutex<HashMap<usize, usize>>,
    handles: Mutex<Handles>,
    making: Mutex<()>,
    /// (step, hash of the arguments) → hash of the result
    pub seen: Mutex<HashMap<(u128, u128), u128>>,
    /// How many steps were run and skipped
    pub ran: AtomicUsize,
    pub kept_as_is: AtomicUsize,
    /// Steps that were run, with their seconds, not counting the steps they called
    pub timed: Mutex<Vec<(usize, f64)>>,
}
enum Cell {
    Busy,
    Done(u128),
    /// A value that cannot be recorded. Every caller runs it for itself
    Loose,
    Failed(Failure),
}
/// The hash of the call that made an outside thing, and which of its results it is
type Born = (u128, u32);
#[derive(Default)]
struct Handles {
    born: HashMap<(usize, i64), Born>,
    live: HashMap<Born, i64>,
    /// Negative numbers of things not made yet
    waits: HashMap<Born, i64>,
}
#[derive(Default)]
pub struct Frame {
    calls: Vec<(u128, u128, u128)>,
    loose: bool,
    /// Seconds used by the steps called inside
    pub inner: f64,
}
thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    static REAL: RefCell<Vec<((usize, usize, i64), i64)>> = const { RefCell::new(Vec::new()) };
    /// Big lists that the text being written refers to by hash only
    static PARTS: RefCell<Vec<u128>> = const { RefCell::new(Vec::new()) };
    static OWN: RefCell<Vec<u128>> = const { RefCell::new(Vec::new()) };
}
/// A list larger than this is stored apart and the text holds only its hash: a big mesh given to many steps is kept only once
const PART: usize = 1024;
const APART: u64 = 1 << 63;
static MEMO: AtomicPtr<Memo> = AtomicPtr::new(std::ptr::null_mut());
pub fn set(m: Memo) -> &'static Memo {
    let m: &'static Memo = Box::leak(Box::new(m));
    MEMO.store(std::ptr::from_ref(m).cast_mut(), Ordering::Release);
    m
}
/// Only for `Loaded::free`
#[cfg(target_family = "wasm")]
pub(crate) fn free() {
    let old = MEMO.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !old.is_null() {
        drop(unsafe { Box::from_raw(old) });
    }
}
pub fn get() -> Option<&'static Memo> {
    // a memo is never freed while its program can run
    unsafe { MEMO.load(Ordering::Acquire).as_ref() }
}

impl Memo {
    pub fn new(mode: Mode, keys: Keys, store: Arc<Store>, w: &World) -> Memo {
        let by_id = keys.id.iter().enumerate().map(|(k, i)| (*i, k)).collect();
        let mut m = Memo { mode, keys, store, plain: Vec::new(), by_id, cells: Mutex::default(), wake: Condvar::new(), kept: Mutex::default(), handles: Mutex::default(), making: Mutex::default(), seen: Mutex::default(), ran: AtomicUsize::new(0), kept_as_is: AtomicUsize::new(0), timed: Mutex::default() };
        m.plain = w.shapes.iter().zip(&m.keys.forms.default).map(|(s, d)| s.fields.iter().zip(d).map(|((_, t), d)| {
            let p = rt::alloc(size(t, &w.shapes) as i64 + 8);
            let mut o = Vec::new();
            // if a default does not fit its type, the field is always written
            let ok = unsafe { crate::data::from_json(t, w, d.as_ref()?, p, "") }.is_ok() && m.write(t, w, p, &mut o);
            ok.then_some(o)
        }).collect()).collect();
        m
    }
    fn key(&self, k: usize, args: u128) -> u128 {
        let mut o = [0; 32];
        o[..16].copy_from_slice(&self.keys.code[k].to_le_bytes());
        o[16..].copy_from_slice(&args.to_le_bytes());
        hash(&o)
    }
    fn finish(&self, key: u128, c: Cell) {
        self.cells.lock().unwrap().insert(key, c);
        OWN.with_borrow_mut(|o| { o.pop(); });
        self.wake.notify_all();
    }
    /// The hash of a step's answer. None if it cannot be recorded. `args` are the texts of the arguments, already in the store.
    fn resolve(&self, w: &World, k: usize, args: u128, read: Option<u128>) -> Option<u128> {
        // only the fields of the arguments that are really read go into the key
        let read = match read {
            Some(r) => r,
            None if self.keys.uses[k].iter().all(|u| *u == Use::All) => args,
            None => {
                let at = self.unpack(w, k, args)?;
                let mut o = Vec::new();
                w.params[k].iter().zip(&at).zip(&self.keys.uses[k]).all(|((t, p), u)| self.write_used(t, w, *p, u, &mut o)).then(|| hash(&o))?
            }
        };
        let r = self.resolve_key(w, k, args, self.key(k, read));
        if let Some(h) = r {
            self.seen.lock().unwrap().insert((self.keys.id[k], args), h);
        }
        r
    }
    /// Unpacks arguments recorded in the store
    fn unpack(&self, w: &World, k: usize, args: u128) -> Option<Vec<*const u8>> {
        let blob = self.store.blob(args)?;
        let mut from = &blob[..];
        let mut at = Vec::new();
        for t in &w.params[k] {
            let p = rt::alloc(size(t, &w.shapes) as i64 + 8);
            self.read(t, w, &mut from, p)?;
            at.push(p.cast_const());
        }
        from.is_empty().then_some(at)
    }
    /// Writes only the fields that are read. It is used for keys only and cannot be read back. What is read is written too: when the code of a called step changes,
    /// the fields read change, and without this the key could happen to equal that of a record made when other fields were read
    fn write_used(&self, t: &Type, w: &World, p: *const u8, u: &Use, o: &mut Vec<u8>) -> bool {
        let used = match u {
            Use::All => {
                o.push(1);
                return self.write(t, w, p, o);
            }
            Use::Some(m) => m,
        };
        o.push(2);
        if let Type::Shape(i) = t {
            let mut at = 0;
            for (n, (_, e)) in w.shapes[*i].fields.iter().enumerate() {
                if let Some(u) = used.get(&n) {
                    o.extend(self.keys.forms.field[*i][n].to_le_bytes());
                    if !self.write_used(e, w, unsafe { p.add(at) }, u, o) {
                        return false;
                    }
                }
                at += size(e, &w.shapes);
            }
            o.extend(0u64.to_le_bytes());
        }
        true
    }
    fn resolve_key(&self, w: &World, k: usize, args: u128, key: u128) -> Option<u128> {
        {
            let mut g = self.cells.lock().unwrap();
            loop {
                match g.get(&key) {
                    None => break,
                    Some(Cell::Done(h)) => return Some(*h),
                    Some(Cell::Loose) => return None,
                    Some(Cell::Failed(f)) => {
                        let f = f.clone();
                        drop(g);
                        rt::stop(f);
                    }
                    Some(Cell::Busy) => g = self.wake.wait(g).unwrap(),
                }
            }
            g.insert(key, Cell::Busy);
        }
        OWN.with_borrow_mut(|o| o.push(key));
        let mut r = None;
        if self.mode == Mode::On {
            for e in self.store.entries(key) {
                if self.store.has(e.out) && e.calls.iter().all(|(id, a, h)| self.by_id.get(id).is_some_and(|c| self.keys.step[*c] && self.store.has(*a) && self.resolve(w, *c, *a, None) == Some(*h))) {
                    self.kept_as_is.fetch_add(1, Ordering::Relaxed);
                    self.store.touch(key, &e);
                    r = Some(e.out);
                    break;
                }
            }
        }
        if r.is_none() {
            r = self.execute(w, k, args, key);
        }
        self.finish(key, r.map_or(Cell::Loose, Cell::Done));
        r
    }
    fn execute(&self, w: &World, k: usize, args: u128, key: u128) -> Option<u128> {
        let mark = rt::mark();
        let at = self.unpack(w, k, args)?;
        let out = rt::alloc(size(&w.rets[k], &w.shapes) as i64 + 8);
        FRAMES.with_borrow_mut(|f| f.push(Frame::default()));
        let t = std::time::Instant::now();
        rt::enter(k, out, at.as_ptr(), at.len());
        self.ran.fetch_add(1, Ordering::Relaxed);
        let took = t.elapsed().as_secs_f64();
        let f = FRAMES.with_borrow_mut(|f| f.pop().unwrap());
        self.timed.lock().unwrap().push((k, took - f.inner));
        let mut o = Vec::new();
        PARTS.take();
        let ok = !f.loose && self.write_out(w, k, &at, out, &mut o);
        rt::release(mark);
        if !ok {
            return None;
        }
        let h = self.store.put_parts(o, PARTS.take());
        if self.mode == Mode::On {
            self.store.add(key, Entry { calls: f.calls, out: h });
        }
        Some(h)
    }
    /// The result, and the arguments that were changed
    fn write_out(&self, w: &World, k: usize, args: &[*const u8], out: *const u8, o: &mut Vec<u8>) -> bool {
        self.write(&w.rets[k], w, out, o) && w.lent[k].iter().all(|i| self.write(&w.params[k][*i], w, args[*i], o))
    }
    fn read_out(&self, w: &World, k: usize, mut from: &[u8], args: &[*const u8], out: *mut u8) -> Option<()> {
        self.read(&w.rets[k], w, &mut from, out)?;
        w.lent[k].iter().try_for_each(|i| self.read(&w.params[k][*i], w, &mut from, args[*i].cast_mut()))
    }
    fn note(&self, k: usize, args: u128, out: u128) {
        FRAMES.with_borrow_mut(|f| if let Some(f) = f.last_mut() {
            let c = (self.keys.id[k], args, out);
            if !f.calls.contains(&c) {
                f.calls.push(c);
            }
        });
    }
    /// The answer of a step that is running cannot be revived from records alone
    fn loosen(&self) {
        FRAMES.with_borrow_mut(|f| if let Some(f) = f.last_mut() { f.loose = true; });
    }

    /// Turns a value into text that does not depend on the run. False if it holds an unknown outside thing
    fn write(&self, t: &Type, w: &World, p: *const u8, o: &mut Vec<u8>) -> bool {
        unsafe {
            match t {
                Type::Ref(_) | Type::Arc(_) => unreachable!("erased before machine code"),
                Type::Unit | Type::Never => true,
                Type::Bool => { o.push(u8::from(p.read() != 0)); true }
                Type::Str => {
                    let s = rt::text(p);
                    o.extend((s.len() as u32).to_le_bytes());
                    o.extend(s.as_bytes());
                    true
                }
                Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::V2 | Type::V3 => {
                    o.extend_from_slice(std::slice::from_raw_parts(p, size(t, &w.shapes)));
                    true
                }
                Type::Map(..) => self.write(&Type::List(Box::new(t.pair())), w, p, o),
                Type::List(e) => {
                    let x = p.cast::<List>().read_unaligned();
                    let (n, s) = (x.len as usize, size(e, &w.shapes));
                    if n * s >= PART && solid(e, w) {
                        let h = self.store.put(std::slice::from_raw_parts(x.ptr, n * s).to_vec());
                        PARTS.with_borrow_mut(|p| p.push(h));
                        o.extend((n as u64 | APART).to_le_bytes());
                        o.extend(h.to_le_bytes());
                        return true;
                    }
                    o.extend((n as u64).to_le_bytes());
                    if n > 0 && solid(e, w) {
                        o.extend_from_slice(std::slice::from_raw_parts(x.ptr, n * s));
                        return true;
                    }
                    (0..n).all(|i| self.write(e, w, x.ptr.add(i * s), o))
                }
                Type::Opt(e) => {
                    let on = p.read() != 0;
                    o.push(u8::from(on));
                    !on || self.write(e, w, p.add(4), o)
                }
                Type::Array(e, n) => {
                    let s = size(e, &w.shapes);
                    (0..*n).all(|i| self.write(e, w, p.add(i * s), o))
                }
                Type::Tuple(v) => {
                    let mut at = 0;
                    v.iter().all(|e| { let ok = self.write(e, w, p.add(at), o); at += size(e, &w.shapes); ok })
                }
                Type::Shape(i) if opaque(*i, w) => {
                    let born = self.handles.lock().unwrap().born.get(&(*i, p.cast::<i64>().read_unaligned())).copied();
                    let Some((call, n)) = born else { return false };
                    o.extend(call.to_le_bytes());
                    o.extend(n.to_le_bytes());
                    true
                }
                // fields with a default come last, and are written only when they differ from it
                Type::Shape(i) => {
                    let (fields, plain) = (&w.shapes[*i].fields, &self.plain[*i]);
                    let mut at = 0;
                    for ((_, e), d) in fields.iter().zip(plain) {
                        if d.is_none() && !self.write(e, w, p.add(at), o) {
                            return false;
                        }
                        at += size(e, &w.shapes);
                    }
                    at = 0;
                    for (k, ((_, e), d)) in fields.iter().zip(plain).enumerate() {
                        if let Some(d) = d {
                            let old = o.len();
                            o.extend(self.keys.forms.field[*i][k].to_le_bytes());
                            if !self.write(e, w, p.add(at), o) {
                                return false;
                            }
                            if o[old + 8..] == d[..] {
                                o.truncate(old);
                            }
                        }
                        at += size(e, &w.shapes);
                    }
                    if plain.iter().any(Option::is_some) {
                        o.extend(0u64.to_le_bytes());
                    }
                    true
                }
            }
        }
    }
    /// Turns text into a value. None if the text is too short or an outside thing cannot be made again
    fn read(&self, t: &Type, w: &World, from: &mut &[u8], p: *mut u8) -> Option<()> {
        fn take<'a>(from: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let (a, b) = from.split_at_checked(n)?;
            *from = b;
            Some(a)
        }
        unsafe {
            match t {
                Type::Ref(_) | Type::Arc(_) => unreachable!("erased before machine code"),
                Type::Unit | Type::Never => {}
                Type::Bool => p.cast::<u32>().write_unaligned(u32::from(take(from, 1)?[0])),
                Type::Str => {
                    let n = u32::from_le_bytes(take(from, 4)?.try_into().unwrap());
                    rt::put_text(std::str::from_utf8(take(from, n as usize)?).ok()?, p);
                }
                Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::V2 | Type::V3 => {
                    let b = take(from, size(t, &w.shapes))?;
                    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
                }
                Type::Map(..) => self.read(&Type::List(Box::new(t.pair())), w, from, p)?,
                Type::List(e) => {
                    let n = u64::from_le_bytes(take(from, 8)?.try_into().unwrap());
                    let (n, apart) = ((n & !APART) as usize, n & APART != 0);
                    let s = size(e, &w.shapes);
                    if apart {
                        let b = self.store.blob(u128::from_le_bytes(take(from, 16)?.try_into().unwrap()))?;
                        if !solid(e, w) || n.checked_mul(s)? != b.len() {
                            return None;
                        }
                        let q = rt::alloc(b.len() as i64);
                        std::ptr::copy_nonoverlapping(b.as_ptr(), q, b.len());
                        p.cast::<List>().write_unaligned(List::new(q, n as i64, n as i64));
                        return Some(());
                    }
                    let whole = solid(e, w);
                    let bytes = if whole { take(from, n.checked_mul(s)?)? } else { &[] };
                    let q = if n == 0 { std::ptr::null_mut() } else { rt::alloc((n * s) as i64) };
                    if whole && n > 0 {
                        std::ptr::copy_nonoverlapping(bytes.as_ptr(), q, bytes.len());
                    } else if !whole {
                        for i in 0..n {
                            self.read(e, w, from, q.add(i * s))?;
                        }
                    }
                    p.cast::<List>().write_unaligned(List::new(q, n as i64, n as i64));
                }
                Type::Opt(e) => {
                    let on = take(from, 1)?[0];
                    p.cast::<u32>().write_unaligned(u32::from(on));
                    if on != 0 {
                        self.read(e, w, from, p.add(4))?;
                    }
                }
                Type::Array(e, n) => {
                    let s = size(e, &w.shapes);
                    for i in 0..*n {
                        self.read(e, w, from, p.add(i * s))?;
                    }
                }
                Type::Tuple(v) => {
                    let mut at = 0;
                    for e in v {
                        self.read(e, w, from, p.add(at))?;
                        at += size(e, &w.shapes);
                    }
                }
                Type::Shape(i) if opaque(*i, w) => {
                    let b = take(from, 20)?;
                    let born = (u128::from_le_bytes(b[..16].try_into().unwrap()), u32::from_le_bytes(b[16..].try_into().unwrap()));
                    p.cast::<i64>().write_unaligned(self.alive(*i, born)?);
                }
                Type::Shape(i) => {
                    let (fields, plain) = (&w.shapes[*i].fields, &self.plain[*i]);
                    let mut at = 0;
                    for ((_, e), d) in fields.iter().zip(plain) {
                        if d.is_none() {
                            self.read(e, w, from, p.add(at))?;
                        }
                        at += size(e, &w.shapes);
                    }
                    at = 0;
                    for (k, ((_, e), d)) in fields.iter().zip(plain).enumerate() {
                        if let Some(d) = d {
                            if from.get(..8)? == self.keys.forms.field[*i][k].to_le_bytes() {
                                take(from, 8)?;
                                self.read(e, w, from, p.add(at))?;
                            } else {
                                self.read(e, w, &mut &d[..], p.add(at))?;
                            }
                        }
                        at += size(e, &w.shapes);
                    }
                    // a field that no longer exists makes the text unreadable
                    if plain.iter().any(Option::is_some) && take(from, 8)? != [0; 8] {
                        return None;
                    }
                }
            }
        }
        Some(())
    }
    /// The number of an outside thing in this run. If it does not exist yet, only checks that it can be made again and gives a negative number
    fn alive(&self, shape: usize, born: Born) -> Option<i64> {
        let mut g = self.handles.lock().unwrap();
        if let Some(i) = g.live.get(&born).or(g.waits.get(&born)) {
            return Some(*i);
        }
        let (id, args) = self.store.made_by(born.0)?;
        let k = *self.by_id.get(&id)?;
        if self.outside_key(k, args) != born.0 || !self.store.has(args) {
            return None;
        }
        let i = -2 - g.waits.len() as i64;
        g.waits.insert(born, i);
        g.born.insert((shape, i), born);
        Some(i)
    }
    /// The real number for a negative one. If there is none, repeats the recorded call
    fn real(&self, w: &World, shape: usize, id: i64) -> Option<i64> {
        if id >= -1 {
            return Some(id);
        }
        // some outside values, such as ray casts, are called very often, so each thread remembers them
        let me = (std::ptr::from_ref(self) as usize, shape, id);
        if let Some(r) = REAL.with_borrow(|v| v.iter().find(|x| x.0 == me).map(|x| x.1)) {
            return Some(r);
        }
        let r = self.make_real(w, shape, id)?;
        REAL.with_borrow_mut(|v| v.push((me, r)));
        Some(r)
    }
    fn make_real(&self, w: &World, shape: usize, id: i64) -> Option<i64> {
        let born = {
            let g = self.handles.lock().unwrap();
            let b = *g.born.get(&(shape, id))?;
            if let Some(i) = g.live.get(&b) {
                return Some(*i);
            }
            b
        };
        let (name, args) = self.store.made_by(born.0)?;
        let k = *self.by_id.get(&name)?;
        let at = self.unpack(w, k, args)?;
        for (t, p) in w.params[k].iter().zip(&at) {
            // other outside things needed to make this one come first
            let mut lost = false;
            ids(t, w, *p, &mut |s, p| unsafe {
                match self.real(w, s, p.read_unaligned()) {
                    Some(r) => p.write_unaligned(r),
                    None => lost = true,
                }
            });
            if lost {
                return None;
            }
        }
        // so that two threads do not make the same thing together
        let _one = self.making.lock().unwrap_or_else(|e| e.into_inner());
        let got = self.handles.lock().unwrap().live.get(&born).copied();
        if got.is_some() {
            return got;
        }
        let out = rt::alloc(size(&w.rets[k], &w.shapes) as i64 + 8);
        // parking the thread here would never release the lock
        rt::try_outside(w, k, &at, out).ok()?;
        self.born(w, k, args, out);
        self.handles.lock().unwrap().live.get(&born).copied()
    }
    fn outside_key(&self, k: usize, args: u128) -> u128 {
        self.key(k, args)
    }
    fn born(&self, w: &World, k: usize, args: u128, out: *const u8) {
        let call = self.outside_key(k, args);
        self.store.set_made_by(call, (self.keys.id[k], args));
        let mut n = 0;
        let mut g = self.handles.lock().unwrap();
        ids(&w.rets[k], w, out, &mut |shape, p| {
            let id = unsafe { p.read_unaligned() };
            // the same number is the same thing: keep the call that made it first
            g.born.entry((shape, id)).or_insert((call, n));
            g.live.entry((call, n)).or_insert(id);
            n += 1;
        });
    }
}

/// Records the call that made a new outside thing. `rt` reports it after calling the outside value
pub fn outside_done(w: &World, k: usize, args: &[*const u8], out: *const u8) {
    let Some(m) = get().filter(|m| m.mode != Mode::Off) else { return };
    if !w.gives[k] {
        return;
    }
    let mut o = Vec::new();
    PARTS.take();
    if w.params[k].iter().zip(args).all(|(t, p)| m.write(t, w, *p, &mut o)) {
        let a = m.store.put_parts(o, PARTS.take());
        m.born(w, k, a, out);
    }
}

/// Computes one value from outside. A step goes through the store
pub fn enter(k: usize, out: *mut u8, args: &[*const u8]) {
    if get().is_some_and(|m| m.mode != Mode::Off && m.keys.step[k]) {
        step(k as i64, args.as_ptr(), args.len() as i64, out);
    } else {
        rt::enter(k, out, args.as_ptr(), args.len());
    }
}
/// Watch: runs plainly without the store and records a hash of the result
fn watch(w: &World, m: &Memo, k: usize, args: &[*const u8], out: *mut u8) {
    let mut o = Vec::new();
    let known = w.params[k].iter().zip(args).all(|(t, p)| m.write(t, w, *p, &mut o));
    let mark = rt::mark();
    rt::enter(k, out, args.as_ptr(), args.len());
    let mut r = Vec::new();
    if known && m.write_out(w, k, args, out, &mut r) {
        let h = hash(&r);
        let old = m.seen.lock().unwrap().insert((m.keys.id[k], hash(&o)), h);
        assert!(old.is_none_or(|x| x == h), "the same arguments gave different answers");
        // gives back the memory used by the run, as the On mode does. Otherwise calling a heavy step many times runs out of memory.
        // the number of an outside thing cannot be revived from text, so it is left as it is
        if !w.lent[k].iter().map(|i| &w.params[k][*i]).chain([&w.rets[k]]).any(|t| has_opaque(t, w)) {
            rt::release(mark);
            m.read_out(w, k, &r, args, out).expect("reads the value just written");
        }
    }
    PARTS.take();
}

/// Watch: also records what values without parameters give
pub fn watched(k: usize, out: *const u8) {
    let (w, Some(m)) = (rt::world(), get().filter(|m| m.mode == Mode::Watch)) else { return };
    let mut r = Vec::new();
    if m.write(&w.rets[k], w, out, &mut r) {
        m.seen.lock().unwrap().insert((m.keys.id[k], hash(&[])), hash(&r));
    }
}

/// Where machine code calls a step
pub extern "C" fn step(k: i64, args: *const *const u8, n: i64, out: *mut u8) {
    let (w, m, k) = (rt::world(), get().unwrap(), k as usize);
    let args = unsafe { std::slice::from_raw_parts(args, n as usize) };
    if m.mode == Mode::Watch {
        return watch(w, m, k, args, out);
    }
    let mut o = Vec::new();
    PARTS.take();
    if w.params[k].iter().zip(args).all(|(t, p)| m.write(t, w, *p, &mut o)) {
        let a = m.store.put_parts(o, PARTS.take());
        let t = std::time::Instant::now();
        let h = m.resolve(w, k, a, None);
        FRAMES.with_borrow_mut(|f| if let Some(f) = f.last_mut() { f.inner += t.elapsed().as_secs_f64(); });
        if let Some(h) = h {
            if m.store.blob(h).is_some_and(|b| m.read_out(w, k, &b, args, out).is_some()) {
                m.note(k, a, h);
                return;
            }
        }
    }
    m.loosen();
    rt::enter(k, out, args.as_ptr(), args.len());
}

/// The place of a value without parameters. Unpacked once per run
pub fn made(k: usize) -> Option<*const u8> {
    let (w, m) = (rt::world(), get().filter(|m| m.mode == Mode::On)?);
    let a = m.store.put(Vec::new());
    let Some(h) = m.resolve(w, k, a, Some(a)) else {
        m.loosen();
        return None;
    };
    let had = m.kept.lock().unwrap().get(&k).copied();
    let p = match had {
        Some(p) => p,
        None => {
            let b = m.store.blob(h)?;
            let p = rt::keeping(|| {
                let p = rt::alloc(size(&w.rets[k], &w.shapes) as i64 + 8);
                m.read(&w.rets[k], w, &mut &b[..], p).map(|()| p as usize)
            });
            let Some(p) = p else {
                m.loosen();
                return None;
            };
            *m.kept.lock().unwrap().entry(k).or_insert(p)
        }
    };
    m.note(k, a, h);
    Some(p as *const u8)
}

/// Forgets the steps that were running
#[cfg(target_family = "wasm")]
pub fn reset() {
    FRAMES.take();
    OWN.take();
    PARTS.take();
}
/// How many steps this thread is computing
pub fn making() -> usize {
    OWN.with_borrow(Vec::len)
}
/// Runs one item of a `for par` and gives apart what it noted: the items may end in any order
pub fn apart<X>(f: impl FnOnce() -> X) -> (X, Frame) {
    FRAMES.with_borrow_mut(|f| f.push(Frame::default()));
    let x = f();
    (x, FRAMES.with_borrow_mut(|f| f.pop().unwrap()))
}
/// Puts what the items noted into the step around them, in the order of the items. A record must not depend on the cores
pub fn gather(items: impl Iterator<Item = Frame>, inner: f64) {
    FRAMES.with_borrow_mut(|f| if let Some(f) = f.last_mut() {
        f.inner += inner;
        for i in items {
            f.loose |= i.loose;
            for c in i.calls {
                if !f.calls.contains(&c) {
                    f.calls.push(c);
                }
            }
        }
    });
}

/// The steps this thread was computing, from this one on, have failed
pub fn failed(f: &Failure, from: usize) {
    let Some(m) = get() else { return };
    let mut g = m.cells.lock().unwrap_or_else(|e| e.into_inner());
    OWN.with_borrow_mut(|o| o.drain(from..).for_each(|k| { g.insert(k, Cell::Failed(f.clone())); }));
    m.wake.notify_all();
}

fn opaque(i: usize, w: &World) -> bool {
    w.shapes[i].opaque()
}
fn has_opaque(t: &Type, w: &World) -> bool {
    match t {
        Type::List(t) | Type::Opt(t) | Type::Array(t, _) => has_opaque(t, w),
        Type::Tuple(v) => v.iter().any(|t| has_opaque(t, w)),
        Type::Map(_, v) => has_opaque(v, w),
        Type::Shape(i) => opaque(*i, w) || w.shapes[*i].fields.iter().any(|f| has_opaque(&f.1, w)),
        _ => false,
    }
}
/// Types whose bytes are the value. Not bool or a value that may be missing, which have unused bytes, nor strings and outside things, which are numbers
pub(crate) fn solid(t: &Type, w: &World) -> bool {
    match t {
        Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::V2 | Type::V3 => true,
        Type::Array(t, _) => solid(t, w),
        Type::Tuple(v) => v.iter().all(|t| solid(t, w)),
        Type::Shape(i) => !opaque(*i, w) && w.shapes[*i].defaults.iter().all(Option::is_none) && w.shapes[*i].fields.iter().all(|f| solid(&f.1, w)),
        _ => false,
    }
}
/// Makes the outside things among the arguments that do not exist yet, and passes their real numbers to the outside value
pub fn with_real<X>(w: &World, k: usize, args: &[*const u8], f: impl FnOnce(&[*const u8]) -> Result<X, String>) -> Result<X, String> {
    let mut waits = false;
    w.takes[k].iter().for_each(|i| ids(&w.params[k][*i], w, args[*i], &mut |_, p| waits |= unsafe { p.read_unaligned() } < -1));
    let Some(m) = get().filter(|_| waits) else { return f(args) };
    let mut to = args.to_vec();
    // things that are a single number are passed very often, so no new memory is taken for them
    let mut one = vec![0i64; args.len()];
    let mut lost = false;
    for &i in &w.takes[k] {
        let t = &w.params[k][i];
        to[i] = if matches!(t, Type::Shape(_)) && size(t, &w.shapes) == 8 {
            one[i] = unsafe { args[i].cast::<i64>().read_unaligned() };
            unsafe { one.as_ptr().add(i) }.cast()
        } else {
            let p = rt::alloc(size(t, &w.shapes) as i64 + 8);
            unsafe { rt::deep(t, w, args[i], p) };
            p
        };
        ids(t, w, to[i], &mut |s, p| unsafe {
            match m.real(w, s, p.read_unaligned()) {
                Some(r) => p.write_unaligned(r),
                None => lost = true,
            }
        });
    }
    if lost { Err("an outside thing in a record could not be made again".into()) } else { f(&to) }
}
/// The shapes and places of the outside things inside
fn ids(t: &Type, w: &World, p: *const u8, f: &mut dyn FnMut(usize, *mut i64)) {
    unsafe {
        match t {
            Type::List(e) => {
                let x = p.cast::<List>().read_unaligned();
                (0..x.len as usize).for_each(|i| ids(e, w, x.ptr.add(i * size(e, &w.shapes)), f));
            }
            Type::Map(..) => if has_opaque(t, w) { ids(&Type::List(Box::new(t.pair())), w, p, f) },
            Type::Array(e, n) => (0..*n).for_each(|i| ids(e, w, p.add(i * size(e, &w.shapes)), f)),
            Type::Opt(e) => if p.read() != 0 { ids(e, w, p.add(4), f) },
            Type::Tuple(v) => {
                let mut at = 0;
                for e in v {
                    ids(e, w, p.add(at), f);
                    at += size(e, &w.shapes);
                }
            }
            Type::Shape(i) if opaque(*i, w) => f(*i, p.cast_mut().cast()),
            Type::Shape(i) => {
                let mut at = 0;
                for (_, e) in &w.shapes[*i].fields {
                    ids(e, w, p.add(at), f);
                    at += size(e, &w.shapes);
                }
            }
            _ => {}
        }
    }
}
