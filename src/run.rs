//! Loads files, calls values and runs checks.
use crate::Fail;
use crate::check::{self, Program};
use crate::jit::{self, Image, Stop, Why};
use crate::memo::{self, Memo, Mode};
use crate::store::{self, Store};
use crate::rt::{self, Failure, Outside};
use crate::syntax::{self, Pos};
use crate::{data, key, par, tir::Type};
use serde_json::Value as J;
use std::sync::Arc;
use std::sync::atomic::Ordering;
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc::channel;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Always read along with the program.
pub const STD: &str = include_str!("std.kin");

pub struct Source {
    pub name: String,
    pub text: String,
}
pub struct Loaded {
    pub files: Vec<Source>,
    pub program: &'static Program,
    pub image: &'static Image,
    pub memo: &'static Memo,
    /// Time to read and resolve types, time to compute code keys and read the store
    pub took: [Duration; 2],
}

pub struct Outcome {
    pub name: String,
    pub bad: Option<String>,
    pub took: Duration,
    pub used: usize,
}

pub fn sources(paths: &[String]) -> Result<Vec<Source>, String> {
    let mut v = vec![Source { name: "std.kin".into(), text: STD.into() }];
    for p in paths {
        v.push(Source { name: p.clone(), text: std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))? });
    }
    Ok(v)
}

/// The line and column of a place, and the text of that line
pub(crate) fn at(files: &[Source], p: Pos) -> (String, String, usize) {
    let f = &files[p.file as usize];
    let i = (p.at as usize).min(f.text.len());
    let start = f.text[..i].rfind('\n').map_or(0, |k| k + 1);
    let line = f.text[start..].lines().next().unwrap_or("");
    (format!("{}:{}", f.name, f.text[..i].matches('\n').count() + 1), line.into(), f.text[start..i].chars().count())
}

pub fn show(files: &[Source], f: &Fail) -> String {
    let (place, line, col) = at(files, f.pos);
    let cut = line.len() - line.trim_start().len();
    format!("{} {place}\n  {}\n  {}^\n  what: {}\n  why:  {}\n  fix:  {}", f.code, line.trim(), " ".repeat(col.saturating_sub(cut)), f.what, f.why, f.fix)
}

pub fn parse(files: &[Source]) -> Result<Program, String> {
    parse_with(files, false, false)
}
/// For `rust_out::export_plain`
pub fn parse_plain(files: &[Source]) -> Result<Program, String> {
    parse(files)?;
    parse_with(files, true, true)
}
fn parse_with(files: &[Source], lines: bool, plain: bool) -> Result<Program, String> {
    let mut all = Vec::new();
    for (i, f) in files.iter().enumerate() {
        all.push((i as u16, syntax::read(i as u16, &f.text).map_err(|e| show(files, &e))?));
    }
    check::program(&all, lines, plain).map_err(|v| v.iter().map(|e| show(files, e)).collect::<Vec<_>>().join("\n"))
}

/// Where the store is. The environment variable `KIN_STORE` is a folder or `off`. Without it, the user's cache folder
fn place() -> Option<PathBuf> {
    match std::env::var("KIN_STORE") {
        Ok(s) if s == "off" => None,
        Ok(s) if !s.is_empty() => Some(s.into()),
        _ => {
            let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
            Some(var("XDG_CACHE_HOME").or(var("LOCALAPPDATA")).or(var("HOME").map(|h| h.join(".cache")))?.join("kinyras"))
        }
    }
}
/// The version of the outside values and of this compiler: the contents of the running executable, and a few results of this machine's maths functions
pub fn version() -> u128 {
    let mut o = std::env::current_exe().and_then(std::fs::read).map_or(Vec::new(), |b| store::hash(&b).to_le_bytes().to_vec());
    for i in 1..200 {
        let x = std::hint::black_box(i as f32 * 0.37 - 20.0);
        for y in [x.sin(), x.cos(), x.tan(), x.exp(), x.abs().ln(), x.atan2(1.3), x.abs().powf(1.7), x.hypot(2.1), (x / 60.0).acos(), (x / 60.0).asin(), x.atan(), x.powi(7)] {
            o.extend(y.to_bits().to_le_bytes());
        }
    }
    store::hash(&o)
}
/// One folder per version. Versions not used for long are removed
fn open(dir: PathBuf, version: u128) -> std::io::Result<Store> {
    let own = dir.join(format!("{version:032x}"));
    let s = Store::open(&own)?;
    let mut old: Vec<_> = std::fs::read_dir(&dir)?.flatten().filter(|f| f.path() != own && f.file_name().to_str().is_some_and(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()))).filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    old.sort();
    for (_, p) in old.iter().rev().skip(5) {
        let _ = std::fs::remove_dir_all(p);
    }
    Ok(s)
}

pub fn load(files: Vec<Source>, outside: &[(&str, Outside)]) -> Result<Loaded, String> {
    let Some(dir) = place() else { return load_with(files, outside, Mode::Off, 0, Store::memory().into()) };
    let v = version();
    match open(dir, v) {
        Ok(s) => load_with(files, outside, Mode::On, v, s.into()),
        Err(e) => {
            println!("could not open the store ({e}). Computing everything again");
            load_with(files, outside, Mode::Off, 0, Store::memory().into())
        }
    }
}
/// `version`: the version of the outside values. If they change and the number does not, old answers come back
pub fn load_with(files: Vec<Source>, outside: &[(&str, Outside)], mode: Mode, version: u128, store: Arc<Store>) -> Result<Loaded, String> {
    load_as(files, outside, mode, version, store, None)
}
/// With `slow`, the machine code also tells where it is
pub(crate) fn load_as(files: Vec<Source>, outside: &[(&str, Outside)], mode: Mode, version: u128, store: Arc<Store>, slow: Option<&'static crate::slow::Watch>) -> Result<Loaded, String> {
    let t = Instant::now();
    let mut program = parse_with(&files, slow.is_some(), false)?;
    crate::tir::erase(&mut program.shapes, &mut program.funcs);
    let program: &'static Program = Box::leak(Box::new(program));
    let a = t.elapsed();
    let keys = key::keys(program, version);
    let step = if mode == Mode::Off { vec![false; program.funcs.len()] } else { keys.step.clone() };
    let image: &'static Image = Box::leak(Box::new(jit::build(program, step, slow)));
    let types = |f: &crate::tir::Func| f.params.iter().map(|p| f.locals[p.0].ty.clone()).collect();
    let mut world = rt::World {
        shapes: program.shapes.clone(), outside: vec![None; program.funcs.len()], params: program.funcs.iter().map(types).collect(), rets: program.funcs.iter().map(|f| f.ret.clone()).collect(),
        lent: program.funcs.iter().map(|f| (0..f.params.len()).filter(|i| f.params[*i].1).collect()).collect(),
        gives: program.funcs.iter().map(|f| f.body.is_none() && f.ret.outside(&program.shapes)).collect(),
        takes: program.funcs.iter().map(|f| (0..f.params.len()).filter(|i| f.body.is_none() && f.locals[f.params[*i].0].ty.outside(&program.shapes)).collect()).collect(), image,
    };
    for (n, f) in outside {
        if let Some(k) = program.index.get(*n) {
            world.outside[*k] = Some(f.clone());
        }
    }
    let memo = memo::set(Memo::new(mode, keys, store, &world));
    rt::set_world(world);
    if mode == Mode::Off {
        let all: Vec<usize> = (0..program.funcs.len()).collect();
        image.make(&all).map_err(|e| show(&files, &e))?;
    }
    Ok(Loaded { files, program, image, memo, took: [a, t.elapsed() - a] })
}

impl Loaded {
    /// Gives back the memory of a program before the next one is loaded: a page loads one after every key
    /// # Safety
    /// Nothing of this program may be running or be read afterwards, except what is in the store
    #[cfg(target_family = "wasm")]
    pub unsafe fn free(self) {
        rt::arena_clear();
        memo::free();
        rt::free_world();
        unsafe {
            drop(Box::from_raw(std::ptr::from_ref(self.image).cast_mut()));
            drop(Box::from_raw(std::ptr::from_ref(self.program).cast_mut()));
        }
    }
    /// Says in words why a run stopped
    pub fn told(&self, f: &Failure) -> String {
        let num = |t: &Type, p: *const u8| unsafe { data::to_json(t, rt::world(), p) }.to_string();
        match f {
            Failure::Told(s) => s.clone(),
            Failure::At(s, a, b) => {
                let s = unsafe { &*(*s as *const Stop) };
                let (place, line, _) = at(&self.files, s.pos);
                let what = match s.why {
                    Why::Index => format!("read item {a} of a list of {b}"),
                    Why::Slice => format!("the slice ends do not fit: {a}, {b}"),
                    Why::Cut => format!("the slice {a}..{b} cuts a character in two"),
                    Why::Key => "there is no such key in the map".into(),
                    Why::Empty => "took the value out of None".into(),
                    Why::Zero => "divided by 0".into(),
                    Why::Must(..) => String::new(),
                };
                format!("{place}\n  {}\n  {what}", line.trim())
            }
            Failure::Must(s, v) => {
                let s = unsafe { &*(*s as *const Stop) };
                let (place, line, _) = at(&self.files, s.pos);
                let Why::Must(show, say) = &s.why else { return place };
                let mut out = format!("{place}\n  {}", line.trim());
                if let Some(s) = say {
                    out += &format!("\n  {s}");
                }
                let mut o = 0;
                for (n, t) in show {
                    out += &format!("\n  {n} = {}", num(t, v[o..].as_ptr()));
                    o += rt::size(t, &self.program.shapes);
                }
                out
            }
        }
    }

    /// Runs one value. In a page there is one thread, and a run that stops never comes back here
    #[cfg(target_family = "wasm")]
    pub fn call<X: Send + 'static>(&self, k: usize, mut args: Vec<J>, f: impl FnOnce(*const u8) -> X + Send + 'static) -> Result<X, String> {
        let _core = par::Core::enter();
        let (w, func) = (rt::world(), &self.program.funcs[k]);
        // an act that takes nothing
        if args.is_empty() && func.params.first().is_some_and(|p| func.locals[p.0].name == syntax::UNSEEN) {
            args.push(J::from(0));
        }
        if func.params.len() != args.len() {
            return Err(format!("`{}` takes {} argument(s)", func.name, func.params.len()));
        }
        let mut at = Vec::new();
        for (i, (t, j)) in w.params[k].iter().zip(&args).enumerate() {
            let p = rt::alloc(rt::size(t, &w.shapes) as i64 + 8);
            unsafe { data::from_json(t, w, j, p, &format!("argument {i}")) }?;
            at.push(p.cast_const());
        }
        let out = rt::alloc(rt::size(&func.ret, &w.shapes) as i64 + 8);
        memo::enter(k, out, &at);
        let x = f(out);
        rt::arena_clear();
        Ok(x)
    }
    /// Runs one value in a new thread. `f` reads the answer inside that thread
    #[cfg(not(target_family = "wasm"))]
    pub fn call<X: Send + 'static>(&self, k: usize, mut args: Vec<J>, f: impl FnOnce(*const u8) -> X + Send + 'static) -> Result<X, String> {
        if self.program.funcs[k].body.is_none() {
            return Err("an outside value cannot be called directly".into());
        }
        let func = &self.program.funcs[k];
        // an act that takes nothing
        if args.is_empty() && func.params.first().is_some_and(|p| func.locals[p.0].name == syntax::UNSEEN) {
            args.push(J::from(0));
        }
        if func.params.len() != args.len() {
            return Err(format!("`{}` takes {} argument(s)", func.name, func.params.len()));
        }
        let types: Vec<Type> = func.params.iter().map(|p| func.locals[p.0].ty.clone()).collect();
        let n = rt::size(&func.ret, &self.program.shapes);
        let (tell, hear) = channel();
        let (done, got) = channel();
        std::thread::Builder::new().stack_size(rt::STACK).spawn(move || {
            let _core = par::Core::enter();
            rt::listen(tell.clone());
            let w = rt::world();
            let mut at = Vec::new();
            for (i, (t, j)) in types.iter().zip(&args).enumerate() {
                let p = rt::alloc(rt::size(t, &w.shapes) as i64 + 8);
                if let Err(e) = unsafe { data::from_json(t, w, j, p, &format!("argument {i}")) } {
                    let _ = tell.send(Failure::Told(e));
                    return;
                }
                at.push(p.cast_const());
            }
            let out = rt::alloc(n as i64 + 8);
            memo::enter(k, out, &at);
            let _ = done.send(f(out));
        }).map_err(|e| e.to_string())?;
        loop {
            // `done` comes when it ends well, `tell` when it stops
            match got.recv_timeout(Duration::from_millis(1)) {
                Ok(x) => return Ok(x),
                Err(_) => {
                    if let Ok(f) = hear.try_recv() {
                        return Err(self.told(&f));
                    }
                }
            }
        }
    }

    /// Runs the checks spread over the cores
    pub fn checks(&self, only: &str) -> Vec<Outcome> {
        let todo: Vec<&(String, usize)> = self.program.checks.iter().filter(|c| c.0.contains(only)).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..par::cores().min(todo.len()) {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((name, k)) = todo.get(i) else { return };
                        let t = Instant::now();
                        let r = self.call(*k, Vec::new(), |_| rt::arena_used());
                        let used = *r.as_ref().unwrap_or(&0);
                        out.lock().unwrap().push((i, Outcome { name: name.clone(), bad: r.err(), took: t.elapsed(), used }));
                    }
                });
            }
        });
        let mut v = out.into_inner().unwrap();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }
}

/// Runs the checks and prints failures and timings
pub fn report(l: &Loaded, only: &str) -> bool {
    let t = Instant::now();
    let all = l.checks(only);
    if all.is_empty() && !only.is_empty() {
        println!("no check has `{only}` in its name");
        return false;
    }
    let bad: Vec<_> = all.iter().filter(|o| o.bad.is_some()).collect();
    for o in &bad {
        println!("FAILED {} {}", o.name, o.bad.as_ref().unwrap());
    }
    if let Err(e) = l.memo.store.save() {
        println!("could not write the store: {e}");
    }
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!("{} check{}, {} passed. read {:.1} ms, prepare {:.1} ms, check {:.1} ms (of which compiling {:.1} ms, {} KB)", all.len(), if all.len() == 1 { "" } else { "s" }, all.len() - bad.len(), ms(l.took[0]), ms(l.took[1]), ms(t.elapsed()), l.image.took.load(Ordering::Relaxed) as f64 / 1e3, l.image.bytes.load(Ordering::Relaxed) / 1024);
    if l.memo.mode == Mode::On {
        println!("steps run: {}, skipped as unchanged: {}", l.memo.ran.load(Ordering::Relaxed), l.memo.kept_as_is.load(Ordering::Relaxed));
        // shows what to make lighter for the next run to be faster
        let mut by: std::collections::BTreeMap<usize, (usize, f64)> = Default::default();
        l.memo.timed.lock().unwrap().iter().for_each(|(k, s)| { let x = by.entry(*k).or_default(); *x = (x.0 + 1, x.1 + s); });
        let mut by: Vec<_> = by.into_iter().filter(|x| x.1.1 > 0.05).collect();
        by.sort_by(|a, b| b.1.1.total_cmp(&a.1.1));
        if !by.is_empty() {
            println!("slowest steps: {}", by.iter().take(6).map(|(k, (n, s))| format!("{} x{n} {:.0} ms", l.program.funcs[*k].name, s * 1e3)).collect::<Vec<_>>().join(", "));
        }
    }
    bad.is_empty()
}
