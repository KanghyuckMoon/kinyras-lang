//! `for par` while running without a build: free cores take the next item. The answers are put together in order, so they do not depend on the cores.
//!
//! What an item uses besides its answer is given back as soon as the item is done.
//! When an item fails, the items before it are still finished and the first failure in order is the one reported, as on one core.
use crate::memo::{self, Frame};
use crate::rt::{self, Arena, Failure, List};
use crate::tir::Type;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

/// One `for par` in the source
pub struct Site {
    /// The type of the list it makes
    pub list: Type,
    /// The time one item took lately, in ns. 0 means not known yet
    each: AtomicU64,
}
impl Site {
    pub fn new(list: Type) -> Site {
        Site { list, each: AtomicU64::new(0) }
    }
}
/// Machine code of one item: the values from outside the loop, the number, the list to push to
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy)]
struct Item(extern "C" fn(*const u8, i64, *mut List));
#[cfg(target_family = "wasm")]
#[derive(Clone, Copy)]
struct Item(*const u8);
impl Item {
    fn run(self, env: *const u8, i: i64, list: &mut List) {
        #[cfg(not(target_family = "wasm"))]
        (self.0)(env, i, list);
        #[cfg(target_family = "wasm")]
        unsafe { crate::wasm::item(self.0, env, i, list) }
    }
}
/// Less work than this in all (ns) is not worth starting a thread
const WORTH: u64 = 200_000;
/// Light items are taken several at a time, about this much work (ns)
const BATCH: u64 = 50_000;

struct Job {
    item: Item,
    env: *const u8,
    site: &'static Site,
    next: AtomicI64,
    to: i64,
    /// Items from here on are not started. A failure lowers it
    end: AtomicI64,
    state: Mutex<State>,
    wake: Condvar,
}
// `env` is on the stack of the thread that started the job, and it waits until every helper has let go of the job or parked for good
unsafe impl Send for Job {}
unsafe impl Sync for Job {}
#[derive(Default)]
struct State {
    /// Helpers still working
    live: usize,
    parts: Vec<Part>,
    failed: Option<(i64, Failure)>,
}
/// What one thread made
struct Part {
    /// The first item of a batch, and what the batch gave
    items: Vec<(i64, List, Frame)>,
    /// Holds the answers. The working memory of the thread is given back after each item
    memory: Arena,
    used: usize,
}
unsafe impl Send for Part {}

/// The batch this thread is making
struct Now {
    job: Arc<Job>,
    /// Its first item
    item: i64,
    owner: bool,
    /// How many values this thread was making before the item
    before: [usize; 2],
}
thread_local! {
    static NOW: RefCell<Vec<Now>> = const { RefCell::new(Vec::new()) };
    static COUNTED: Cell<bool> = const { Cell::new(false) };
}

/// How many threads are computing now, in the whole program
static BUSY: AtomicUsize = AtomicUsize::new(0);
/// How many cores to use. The environment variable `KIN_CORES` sets another number
pub fn cores() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| std::env::var("KIN_CORES").ok().and_then(|x| x.parse().ok()).filter(|n| *n > 0).unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from)))
}
/// Counts this thread as computing until dropped
pub struct Core(bool);
impl Core {
    pub fn enter() -> Core {
        let new = !COUNTED.replace(true);
        BUSY.fetch_add(usize::from(new), Ordering::Relaxed);
        Core(new)
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        if self.0 {
            COUNTED.set(false);
            BUSY.fetch_sub(1, Ordering::Relaxed);
        }
    }
}
/// This thread is about to park for good
pub fn leave() {
    if COUNTED.replace(false) {
        BUSY.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Where machine code runs a `for par`. `out` gets the list
pub extern "C" fn together(site: *const Site, item: *const u8, env: *const u8, from: i64, to: i64, out: *mut List) {
    if from >= to {
        return;
    }
    let _core = Core::enter();
    // sites are never freed, and `item` is machine code of this type
    let (site, item) = unsafe { (&*site, std::mem::transmute::<*const u8, Item>(item)) };
    // light work goes on right here, until it turns out not to be light
    let each = site.each.load(Ordering::Relaxed);
    let mut head = List::new(std::ptr::null_mut(), 0, 0);
    let mut at = from;
    if each > 0 && each.saturating_mul((to - from) as u64) < WORTH {
        let start = Instant::now();
        let mut took = 0;
        while at < to && took < WORTH {
            item.run(env, at, &mut head);
            at += 1;
            took = start.elapsed().as_nanos() as u64;
        }
        site.each.store((took / (at - from) as u64).max(1), Ordering::Relaxed);
        if at == to {
            return unsafe { out.write_unaligned(head) };
        }
    }
    let job = Arc::new(Job { item, env, site, next: AtomicI64::new(at), to, end: AtomicI64::new(to), state: Mutex::default(), wake: Condvar::new() });
    let mine = work(&job, true);
    let (mut parts, failed) = finish(&job);
    if let Some((_, f)) = failed {
        rt::stop(f);
    }
    // what the steps called here noted belongs to the step around the loop. Only the time of this thread counts
    let inner = mine.items.iter().map(|x| x.2.inner).sum();
    parts.push(mine);
    let w = rt::world();
    let Type::List(elem) = &site.list else { unreachable!() };
    let size = rt::size(elem, &w.shapes);
    let mut order: Vec<(i64, List, Frame)> = parts.iter_mut().flat_map(|p| std::mem::take(&mut p.items)).collect();
    order.sort_unstable_by_key(|x| x.0);
    let len = head.len + order.iter().map(|x| x.1.len).sum::<i64>();
    let place = if len == 0 { std::ptr::null_mut() } else { rt::alloc(len * size as i64) };
    rt::copy_bytes(place, head.ptr, head.len * size as i64);
    let plain = elem.plain(&w.shapes);
    let mut done = head.len as usize;
    for (_, l, _) in &order {
        let n = l.len as usize;
        unsafe {
            let to = place.add(done * size);
            if plain {
                rt::copy_bytes(to, l.ptr, (n * size) as i64);
            } else {
                (0..n).for_each(|i| rt::deep(elem, w, l.ptr.add(i * size), to.add(i * size)));
            }
        }
        done += n;
    }
    memo::gather(order.into_iter().map(|x| x.2), inner);
    rt::arena_add(parts.iter().map(|p| p.used).sum());
    unsafe { out.write_unaligned(List::new(place, len, len)) }
}

/// Makes items until none is left
fn work(job: &Arc<Job>, owner: bool) -> Part {
    let w = rt::world();
    let mut part = Part { items: Vec::new(), memory: Arena::new(), used: 0 };
    let mut each = job.site.each.load(Ordering::Relaxed);
    let (start, used) = (Instant::now(), rt::arena_used());
    let mut done = 0;
    loop {
        // looked at before every item: cores become free while a long loop runs
        let left = job.end.load(Ordering::Relaxed) - job.next.load(Ordering::Relaxed);
        if left > 1 && (each == 0 || each.saturating_mul(left as u64) > WORTH) {
            help(job, left - 1);
        }
        let most = (left as u64 / (4 * cores() as u64)).max(1);
        let n = if each == 0 { 1 } else { (BATCH / each).clamp(1, most) as i64 };
        let i = job.next.fetch_add(n, Ordering::Relaxed);
        if i >= job.end.load(Ordering::Relaxed) {
            break;
        }
        let mut list = List::new(std::ptr::null_mut(), 0, 0);
        NOW.with_borrow_mut(|n| n.push(Now { job: job.clone(), item: i, owner, before: rt::making() }));
        let ((), frame) = rt::giving_back(|| {
            let r = memo::apart(|| (i..job.to.min(i + n)).for_each(|i| job.item.run(job.env, i, &mut list)));
            rt::in_arena(&mut part.memory, || unsafe {
                let from = list;
                rt::deep(&job.site.list, w, (&raw const from).cast(), (&raw mut list).cast());
            });
            r
        });
        NOW.with_borrow_mut(|n| { n.pop(); });
        part.items.push((i, list, frame));
        done += n as u64;
        each = (start.elapsed().as_nanos() as u64 / done).max(1);
        job.site.each.store(each, Ordering::Relaxed);
    }
    if !owner {
        part.used = rt::arena_used() - used;
    }
    part
}

/// Starts one more thread if a core is free. Never more than there are items for
fn help(job: &Arc<Job>, most: i64) {
    if BUSY.load(Ordering::Relaxed) >= cores() {
        return;
    }
    {
        let mut s = job.state.lock().unwrap();
        if s.live as i64 >= most || BUSY.try_update(Ordering::Relaxed, Ordering::Relaxed, |b| (b < cores()).then_some(b + 1)).is_err() {
            return;
        }
        s.live += 1;
    }
    let mine = job.clone();
    let made = std::thread::Builder::new().stack_size(rt::STACK).spawn(move || {
        COUNTED.set(true);
        let p = work(&mine, false);
        leave();
        let mut s = mine.state.lock().unwrap();
        s.parts.push(p);
        s.live -= 1;
        mine.wake.notify_all();
    });
    if made.is_err() {
        BUSY.fetch_sub(1, Ordering::Relaxed);
        job.state.lock().unwrap().live -= 1;
    }
}

/// Waits for the helpers. A core is free for others while waiting
fn finish(job: &Job) -> (Vec<Part>, Option<(i64, Failure)>) {
    let mut s = job.state.lock().unwrap();
    if s.live > 0 {
        BUSY.fetch_sub(1, Ordering::Relaxed);
        while s.live > 0 {
            s = job.wake.wait(s).unwrap();
        }
        BUSY.fetch_add(1, Ordering::Relaxed);
    }
    (std::mem::take(&mut s.parts), s.failed.take())
}

/// This thread failed with `f`. Inside a `for par` a helper hands it over and parks, and the thread that started the loop goes on
/// with the first failure in order. `mark` says that what this thread was making since a point has failed, so that nobody waits for it
pub fn failed(mut f: Failure, mark: impl Fn([usize; 2], &Failure)) -> Failure {
    while let Some(n) = NOW.with_borrow_mut(Vec::pop) {
        mark(n.before, &f);
        n.job.end.fetch_min(n.item, Ordering::Relaxed);
        {
            let mut s = n.job.state.lock().unwrap();
            if s.failed.as_ref().is_none_or(|x| n.item < x.0) {
                s.failed = Some((n.item, f));
            }
            if !n.owner {
                s.live -= 1;
                n.job.wake.notify_all();
            }
        }
        if !n.owner {
            leave();
            loop {
                std::thread::park();
            }
        }
        f = finish(&n.job).1.unwrap().1;
    }
    f
}
