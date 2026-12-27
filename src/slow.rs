//! `kin slow`: which lines take the time, and what could be left out: the same thing computed again, items made one by one, rounds that skip.
//!
//! The machine code writes the line it is on into one row of memory, a deeper block or call after the one it is in. Another thread looks
//! at the row about 2000 times a second, so a line counts with everything it calls. A second run looks only at the slow calls and lines
//! and hashes what they are given, to count how many times each was given something new.
use crate::key::{self, Use};
use crate::memo::{self, Mode};
use crate::rt::{self, List, Outside, World, size};
use crate::run::{self, Loaded, Source};
use crate::store::Store;
use crate::syntax::Pos;
use crate::tir::{E, Func, Id, K, S, Type};
use serde_json::Value as J;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use xxhash_rust::xxh3::Xxh3;

const ROW: usize = 1 << 16;
/// The lines being run, from the outermost. Only one thread runs at a time
static LINES: [AtomicU32; ROW] = [const { AtomicU32::new(0) }; ROW];
/// The place of the innermost line in `LINES`
static TOP: AtomicU64 = AtomicU64::new(0);
/// The function of the runtime that is working, or 0
static DOING: AtomicU64 = AtomicU64::new(0);
static ONE: Mutex<()> = Mutex::new(());

pub fn row() -> i64 {
    LINES.as_ptr() as i64
}
pub fn end() -> i64 {
    // one call never nests this many blocks
    row() + 4 * (ROW as i64 - 4096)
}
pub fn top() -> i64 {
    TOP.as_ptr() as i64
}
pub fn doing() -> i64 {
    DOING.as_ptr() as i64
}

/// One line of one value, or the value itself
pub struct Spot {
    pub id: u32,
    func: String,
    pos: Pos,
    pub runs: AtomicU64,
    /// For a line that loops: rounds, and those that ended with `continue`
    pub rounds: AtomicU64,
    pub skips: AtomicU64,
    /// For a value that gives a bool: how often it was true
    pub yes: AtomicU64,
    asks: bool,
    par: AtomicBool,
    could: AtomicBool,
    /// Which parts of the arguments count. Set when what it is given is looked at
    uses: Option<Vec<Use>>,
    takes: OnceLock<Vec<Type>>,
    /// Whether the run it is in was given the same as an earlier one: 0 not known, 1 new, 2 the same
    state: AtomicU32,
    seen: Mutex<Seen>,
}
#[derive(Default)]
struct Seen {
    now: HashSet<u128>,
    /// Different inputs in the checks that are over
    before: u64,
    calls: u64,
    spent: Duration,
}
impl Spot {
    pub fn set(&self, par: bool, could: bool) {
        self.par.fetch_or(par, Relaxed);
        self.could.fetch_or(could, Relaxed);
    }
    pub fn watched(&self) -> bool {
        self.uses.is_some()
    }
    pub fn takes(&self, t: Vec<Type>) {
        let _ = self.takes.set(t);
    }
}

type Place = (String, Pos);
#[derive(Default)]
pub struct Watch {
    spots: Mutex<(HashMap<Place, &'static Spot>, Vec<&'static Spot>)>,
    /// The places whose inputs are looked at
    look: HashMap<Place, Vec<Use>>,
    /// The most time to spend on the inputs of one place
    most: Duration,
}
static MOST: AtomicU64 = AtomicU64::new(0);
impl Watch {
    pub fn spot(&self, f: &Func, pos: Pos) -> &'static Spot {
        let mut g = self.spots.lock().unwrap();
        let place = (f.name.clone(), pos);
        if let Some(s) = g.0.get(&place) {
            return s;
        }
        let s: &'static Spot = Box::leak(Box::new(Spot {
            id: g.1.len() as u32, func: f.name.clone(), pos, runs: 0.into(), rounds: 0.into(), skips: 0.into(), yes: 0.into(), asks: f.ret == Type::Bool && pos == f.pos, par: false.into(), could: false.into(),
            uses: self.look.get(&place).cloned(), takes: OnceLock::new(), state: 0.into(), seen: Mutex::default(),
        }));
        g.0.insert(place, s);
        g.1.push(s);
        s
    }
}

/// What an expression reads from outside itself. None if it also changes something there
pub fn given(f: &Func, e: &E) -> Option<Vec<E>> {
    let mut own: HashSet<Id> = HashSet::new();
    let mut bad = false;
    crate::check::walk(e, &mut |s| match s {
        S::Let(i, _) => {
            bad |= f.locals[*i].alias == Some(true);
            own.insert(*i);
        }
        S::Range(i, ..) => { own.insert(*i); }
        S::Return(_) => bad = true,
        _ => {}
    });
    let outer = |e: &E| e.root().is_some_and(|i| !own.contains(&i));
    crate::check::walk(e, &mut |s| if let S::Set(a, _) = s { bad |= outer(a) });
    crate::check::each(e, &mut |e| if let Some(a) = e.changed() { bad |= outer(a) });
    if bad {
        return None;
    }
    /// A name, or a field of a field of a name
    fn path(e: &E) -> Option<(Id, Vec<usize>)> {
        match &e.k {
            K::Local(i) => Some((*i, Vec::new())),
            K::Field(a, k) if matches!(a.ty, Type::Shape(_)) => path(a).map(|mut p| { p.1.push(*k); p }),
            _ => None,
        }
    }
    fn go(e: &E, own: &HashSet<Id>, out: &mut BTreeMap<(Id, Vec<usize>), E>) {
        if let Some(p) = path(e) {
            if !own.contains(&p.0) {
                out.insert(p, e.clone());
            }
        } else if let K::Block(_, v, last) = &e.k {
            v.iter().for_each(|s| line(s, own, out));
            last.iter().for_each(|e| go(e, own, out));
        } else {
            key::parts(e, &mut |x| go(x, own, out));
        }
    }
    fn line(s: &S, own: &HashSet<Id>, out: &mut BTreeMap<(Id, Vec<usize>), E>) {
        match s {
            S::Let(_, e) | S::Expr(e) | S::Must(e, ..) => go(e, own, out),
            S::Set(a, b) => {
                go(a, own, out);
                go(b, own, out);
            }
            S::Range(_, a, b, v) => {
                go(a, own, out);
                go(b, own, out);
                v.iter().for_each(|s| line(s, own, out));
            }
            S::While(a, v) => {
                go(a, own, out);
                v.iter().for_each(|s| line(s, own, out));
            }
            S::Return(e) | S::Leave(_, e) => e.iter().for_each(|e| go(e, own, out)),
            S::Break | S::Continue | S::Line(_) => {}
        }
    }
    let mut out = BTreeMap::new();
    go(e, &own, &mut out);
    Some(out.into_values().collect())
}

/// Machine code calls this with the places of what a watched line was given
pub extern "C" fn seen(s: *const Spot, given: *const *const u8) {
    // spots are never freed
    let s = unsafe { &*s };
    let mut g = s.seen.lock().unwrap();
    if g.spent.as_nanos() as u64 > MOST.load(Relaxed) {
        s.state.store(0, Relaxed);
        return;
    }
    s.state.store(0, Relaxed);
    let (t, w, mut h) = (Instant::now(), rt::world(), Xxh3::new());
    let all = s.uses.as_ref().unwrap();
    for (i, t) in s.takes.get().unwrap().iter().enumerate() {
        unsafe { feed(&mut h, t, w, *given.add(i), all.get(i).unwrap_or(&Use::All)) };
    }
    s.state.store(if g.now.insert(h.digest128()) { 1 } else { 2 }, Relaxed);
    g.calls += 1;
    g.spent += t.elapsed();
}
unsafe fn feed(h: &mut Xxh3, t: &Type, w: &World, p: *const u8, u: &Use) {
    unsafe {
        match t {
            Type::Str => {
                let s = rt::text(p);
                h.update(&s.len().to_le_bytes());
                h.update(s.as_bytes());
            }
            Type::Map(..) => feed(h, &Type::List(Box::new(t.pair())), w, p, u),
            Type::List(e) => {
                let x = p.cast::<List>().read_unaligned();
                let (n, s) = (x.len as usize, size(e, &w.shapes));
                h.update(&n.to_le_bytes());
                if n > 0 && memo::solid(e, w) {
                    h.update(std::slice::from_raw_parts(x.ptr, n * s));
                } else {
                    (0..n).for_each(|i| feed(h, e, w, x.ptr.add(i * s), &Use::All));
                }
            }
            Type::Array(e, n) => {
                let s = size(e, &w.shapes);
                (0..*n).for_each(|i| feed(h, e, w, p.add(i * s), &Use::All));
            }
            Type::Opt(e) => {
                h.update(&[p.read()]);
                if p.read() != 0 {
                    feed(h, e, w, p.add(4), &Use::All);
                }
            }
            Type::Tuple(v) => {
                let mut o = 0;
                for e in v {
                    feed(h, e, w, p.add(o), &Use::All);
                    o += size(e, &w.shapes);
                }
            }
            Type::Shape(i) => {
                let mut o = 0;
                for (k, (_, e)) in w.shapes[*i].fields.iter().enumerate() {
                    let u = match u { Use::All => Some(&Use::All), Use::Some(m) => m.get(&k) };
                    if let Some(u) = u {
                        feed(h, e, w, p.add(o), u);
                    }
                    o += size(e, &w.shapes);
                }
            }
            Type::Bool => h.update(&[p.read()]),
            _ => h.update(std::slice::from_raw_parts(p, size(t, &w.shapes))),
        }
    }
}

/// Seconds for each row of lines, with what the runtime was doing
type Looks = HashMap<(Vec<u32>, u64), f64>;
/// Also the seconds of each watched place in runs given something new, and in runs given the same again
fn look(stop: &AtomicBool, w: &Watch) -> (Looks, HashMap<u32, [f64; 2]>) {
    let (mut all, mut twice) = (Looks::new(), HashMap::<u32, [f64; 2]>::new());
    let mut last = Instant::now();
    while !stop.load(Relaxed) {
        std::thread::sleep(Duration::from_micros(400));
        let top = TOP.load(Relaxed);
        let n = (top as i64 - row()) as usize / 4;
        let v: Vec<u32> = LINES[1..=n.min(ROW - 1)].iter().map(|x| x.load(Relaxed)).collect();
        let d = DOING.load(Relaxed);
        let took = last.elapsed().as_secs_f64();
        last = Instant::now();
        // a row that changed while it was read is left out, and its time with it
        if n > 0 && TOP.load(Relaxed) == top {
            if !w.look.is_empty() {
                let g = w.spots.lock().unwrap();
                for i in v.iter().collect::<HashSet<_>>() {
                    if let Some(k @ 1..) = g.1.get(*i as usize).map(|s| s.state.load(Relaxed)) {
                        twice.entry(*i).or_default()[k as usize - 1] += took;
                    }
                }
            }
            *all.entry((v, d)).or_default() += took;
        }
    }
    (all, twice)
}

struct Ran {
    l: Loaded,
    spots: Vec<&'static Spot>,
    looks: Looks,
    twice: HashMap<u32, [f64; 2]>,
    took: f64,
    what: String,
}
fn go(files: &[Source], outside: &[(&str, Outside)], name: &str, args: &[J], w: Watch) -> Result<Ran, String> {
    MOST.store(w.most.as_nanos() as u64, Relaxed);
    let w: &'static Watch = Box::leak(Box::new(w));
    let files = files.iter().map(|f| Source { name: f.name.clone(), text: f.text.clone() }).collect();
    let l = run::load_as(files, outside, Mode::Off, 0, Store::memory().into(), Some(w))?;
    let value = l.program.index.get(name).filter(|k| l.program.funcs[**k].body.is_some()).copied();
    let todo: Vec<usize> = match value {
        Some(k) => vec![k],
        None => l.program.checks.iter().filter(|c| c.0.contains(name)).map(|c| c.1).collect(),
    };
    if todo.is_empty() {
        return Err(format!("there is no value named `{name}`, and no check with it in its name"));
    }
    let what = if value.is_some() { format!("`{name}`") } else { format!("{} check{}", todo.len(), if todo.len() == 1 { "" } else { "s" }) };
    let stop = AtomicBool::new(false);
    let t = Instant::now();
    let mut took = 0.0;
    let (looks, twice) = std::thread::scope(|s| {
        TOP.store(row() as u64, Relaxed);
        let eye = s.spawn(|| look(&stop, w));
        let r = todo.iter().try_for_each(|k| {
            let r = l.call(*k, args.to_vec(), |_| ()).map_err(|e| format!("{} stopped: {e}", l.program.funcs[*k].name));
            TOP.store(row() as u64, Relaxed);
            for s in &w.spots.lock().unwrap().1 {
                let mut g = s.seen.lock().unwrap();
                g.before += g.now.len() as u64;
                g.now.clear();
                s.state.store(0, Relaxed);
            }
            r
        });
        took = t.elapsed().as_secs_f64();
        stop.store(true, Relaxed);
        let looks = eye.join().unwrap();
        r.map(|()| looks)
    })?;
    let spots = w.spots.lock().unwrap().1.clone();
    Ok(Ran { l, spots, looks, twice, took, what })
}

/// One thing to try, with the share of the time that could go
struct Hint {
    share: f64,
    /// Which looks it covers, to leave out a hint that only repeats a bigger one
    of: Vec<bool>,
    text: String,
}

/// Runs a value or the checks with `name` in their name, and tells where the time goes
pub fn find(files: &[String], outside: &[(&str, Outside)], name: &str, args: Vec<J>) -> Result<String, String> {
    report(&run::sources(files)?, outside, name, &args)
}
pub fn report(files: &[Source], outside: &[(&str, Outside)], name: &str, args: &[J]) -> Result<String, String> {
    // the row of lines is shared by the whole program
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let r = go(files, outside, name, args, Watch::default())?;
    let cores = std::thread::available_parallelism().map_or(4, usize::from) as f64;
    let n = |x: &AtomicU64| x.load(Relaxed) as f64;
    // a loop marked `for par` takes its share of the time only
    let looks: Vec<(&Vec<u32>, u64, f64, bool)> = r.looks.iter().map(|((v, d), s)| {
        let by = v[..v.len() - 1].iter().map(|i| r.spots[*i as usize]).find(|s| s.par.load(Relaxed)).map(|s| cores.min(n(&s.rounds) / n(&s.runs).max(1.0)).max(1.0));
        (v, *d, s / by.unwrap_or(1.0), by.is_some())
    }).collect();
    let all: f64 = looks.iter().map(|x| x.2).sum();
    if all < 0.005 {
        return Ok(format!("{} ran in {:.1} ms: too short to tell. Give it more to do\n", r.what, r.took * 1e3));
    }
    let share = |of: &[bool]| looks.iter().zip(of).filter(|x| *x.1).map(|x| x.0.2).sum::<f64>() / all;
    let under = |s: &Spot| -> Vec<bool> { looks.iter().map(|x| x.0.contains(&s.id)).collect() };
    let mut out = String::new();
    let _ = writeln!(out, "{}: {:.2} s, one item at a time. Shares count `for par` as spread over {cores} cores", r.what, r.took);

    // the second run looks at what the slow calls and lines were given
    let mut slow: Vec<(f64, &Spot)> = r.spots.iter().filter(|s| n(&s.runs) >= 2.0).map(|s| (share(&under(s)), *s)).filter(|(x, s)| *x > 0.03 && looks.iter().filter(|l| l.0.contains(&s.id)).map(|l| r.looks[&(l.0.clone(), l.1)]).sum::<f64>() / n(&s.runs) > 1e-6).collect();
    slow.sort_by(|a, b| b.0.total_cmp(&a.0));
    slow.truncate(40);
    let uses = key::uses(r.l.program);
    let look = slow.iter().map(|(_, s)| {
        let k = r.l.program.funcs.iter().position(|f| f.name == s.func && f.pos == s.pos);
        ((s.func.clone(), s.pos), k.map_or(Vec::new(), |k| uses[k].clone()))
    }).collect();
    let again = go(files, outside, name, args, Watch { look, most: Duration::from_secs_f64(0.2 + 0.1 * r.took), ..Watch::default() })?;

    let kind = |d: u64| match d as *const () {
        d if d == rt::deep_copy as *const () || d == rt::copy_bytes as *const () => "copying",
        d if d == rt::grow as *const () => "growing a list",
        d if d == rt::alloc as *const () => "taking memory",
        d if d == rt::same as *const () => "comparing",
        d if d == rt::sort_by as *const () => "sorting",
        d if d == rt::call_outside as *const () => "outside",
        d if d.is_null() || d == rt::made as *const () => "",
        _ => "maths functions",
    };
    let mut hints = Vec::new();
    let at = |s: &Spot| {
        let (place, text, _) = run::at(&r.l.files, s.pos);
        (place.rsplit(['/', '\\']).next().unwrap().to_string(), short(text.trim()))
    };
    for (_, s) in &slow {
        let Some(b) = again.spots.iter().find(|b| b.func == s.func && b.pos == s.pos) else { continue };
        let g = b.seen.lock().unwrap();
        if g.calls < 2 || g.before == g.calls {
            continue;
        }
        // the runs given something new may be the slow ones
        let [new, same] = again.twice.get(&b.id).copied().unwrap_or_default();
        let same = same / (new + same).max(1e-9);
        let of = under(s);
        let (place, text) = at(s);
        let first = if g.calls < b.runs.load(Relaxed) { "the first " } else { "" };
        hints.push(Hint { share: share(&of) * same, of, text: format!("same again   {place}  {text}\n        {first}{} runs were given only {} different inputs. Compute each once, outside the loop or into a list to look up", big(g.calls as f64), big(g.before as f64)) });
    }
    for s in &r.spots {
        let (runs, rounds, skips) = (n(&s.runs).max(1.0), n(&s.rounds), n(&s.skips));
        if rounds < 2.0 {
            continue;
        }
        let (place, text) = at(s);
        // time that is not split yet
        let of: Vec<bool> = looks.iter().map(|x| !x.3 && x.0[..x.0.len() - 1].contains(&s.id)).collect();
        let time = share(&of) * all;
        let (each, by) = (time / runs, cores.min(rounds / runs));
        if s.could.load(Relaxed) && !s.par.load(Relaxed) && each > 0.002 && by > 1.5 {
            hints.push(Hint { share: time / all * (1.0 - 1.0 / by), of, text: format!("one by one   {place}  {text}\n        {} items in {} each time, and none needs another. Mark it [for par ..]", big(rounds / runs), secs(each)) });
        }
        if skips / rounds > 0.8 {
            // only the time spent in this loop itself, not in what it calls or loops over
            let of: Vec<bool> = looks.iter().map(|x| x.0.len() > 1 && x.0[x.0.len() - 2] == s.id).collect();
            hints.push(Hint { share: share(&of) * skips / rounds, of, text: format!("skipped      {place}  {text}\n        {:.0}% of {} rounds end in `continue`. Sort or group the items first, so that these are never visited", 100.0 * skips / rounds, big(rounds)) });
        }
    }
    for s in r.spots.iter().filter(|s| s.asks && n(&s.runs) > 1000.0 && n(&s.yes) < 0.02 * n(&s.runs)) {
        let of = under(s);
        let (place, text) = at(s);
        hints.push(Hint { share: share(&of), of, text: format!("mostly no    {place}  {text}\n        true only {} of {} times. After a no, work out the nearest place that could be a yes, and jump there", big(n(&s.yes)), big(n(&s.runs))) });
    }
    for s in &r.spots {
        // lists made or copied at this line itself, many times
        let of: Vec<bool> = looks.iter().map(|x| x.0.last() == Some(&s.id) && matches!(kind(x.1), "copying" | "taking memory" | "growing a list")).collect();
        if n(&s.runs) > 100.0 {
            let (place, text) = at(s);
            hints.push(Hint { share: share(&of), of, text: format!("memory       {place}  {text}\n        makes or copies a list {} times. Make it once before the loop, or read the parts it needs without a list", big(n(&s.runs))) });
        }
    }
    hints.retain(|h| h.share > 0.03);
    hints.sort_by(|a, b| b.share.total_cmp(&a.share));
    let mut kept: Vec<Hint> = Vec::new();
    for h in hints {
        let word = |h: &Hint| h.text.split("  ").next().unwrap().to_string();
        let inside = kept.iter().any(|k| word(k) == word(&h) && share(&h.of.iter().zip(&k.of).map(|(a, b)| *a && *b).collect::<Vec<_>>()) > 0.8 * share(&h.of));
        if !inside {
            kept.push(h);
        }
    }
    if kept.is_empty() {
        out += "nothing is computed again, skipped or made one by one for more than 3% of the time\n";
    } else {
        out += "to try, with the most that could go:\n";
        kept.iter().take(6).for_each(|h| { let _ = writeln!(out, "{:4.0}%  {}", 100.0 * h.share, h.text); });
    }

    // lines by the time spent on the line itself
    let mut by: BTreeMap<(u16, usize), (f64, f64, f64, &Spot, BTreeMap<&str, f64>)> = BTreeMap::new();
    let line = |s: &Spot| (s.pos.file, r.l.files[s.pos.file as usize].text[..s.pos.at as usize].matches('\n').count());
    for (v, d, s, _) in &looks {
        let last = r.spots[*v.last().unwrap() as usize];
        for i in v.iter().map(|i| r.spots[*i as usize]).collect::<Vec<_>>().iter().enumerate().filter(|(i, s)| !v[..*i].iter().any(|b| line(r.spots[*b as usize]) == line(s))).map(|x| x.1) {
            let e = by.entry(line(i)).or_insert((0.0, 0.0, 0.0, i, BTreeMap::new()));
            e.1 += s;
            e.2 = e.2.max(n(&i.runs));
        }
        let e = by.get_mut(&line(last)).unwrap();
        e.0 += s;
        *e.4.entry(kind(*d)).or_default() += s;
    }
    let mut by: Vec<_> = by.into_values().collect();
    by.sort_by(|a, b| b.0.total_cmp(&a.0));
    out += "lines by their own time (with what they call, times run):\n";
    for (own, whole, runs, s, does) in by.iter().take(10).filter(|x| x.0 > 0.02 * all) {
        let (place, text) = at(s);
        let mostly = does.iter().filter(|(k, x)| !k.is_empty() && **x > 0.3 * own).map(|(k, x)| format!("  {:.0}% of it {k}", 100.0 * x / own)).collect::<String>();
        let _ = writeln!(out, "{:4.0}%  ({:.0}%, {})  {place}  {text}{mostly}", 100.0 * own / all, 100.0 * whole / all, big(*runs));
    }
    Ok(out)
}
fn short(s: &str) -> String {
    if s.chars().count() > 90 { s.chars().take(87).collect::<String>() + "..." } else { s.into() }
}
fn big(x: f64) -> String {
    match x {
        x if x >= 1e9 => format!("{:.1} billion", x / 1e9),
        x if x >= 1e6 => format!("{:.1} million", x / 1e6),
        x if x >= 1e4 => format!("{:.0} thousand", x / 1e3),
        x => format!("{x:.0}"),
    }
}
fn secs(x: f64) -> String {
    if x >= 1.0 { format!("{x:.1} s") } else { format!("{:.0} ms", x * 1e3) }
}
