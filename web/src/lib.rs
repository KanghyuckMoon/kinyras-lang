//! What a page calls. `kinyras.js` wraps these. Text goes in and out as UTF-8 in the memory of this program.
//!
//! A run that stops (a list read past its end, a `must` that does not hold) leaves through JavaScript: see `kinyras::wasm`.
//! Then the page calls `kin_why`, and the next call works as if nothing had happened.
use kinyras::memo::Mode;
use kinyras::run::{self, Loaded, Source};
use kinyras::store::Store;
use kinyras::{rt, rust_out, slang_out, wasm};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

thread_local! {
    /// Text or colours for the page: it reads them before it calls again
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static STORE: Arc<Store> = Arc::new(Store::memory());
    static NOW: Cell<Option<&'static Loaded>> = const { Cell::new(None) };
}
/// Results of earlier runs may take this much memory
const KEEP: usize = 96 << 20;

/// Asks `pixel` for every point of some rows. The middle is `0, 0`, up is more `y`, and the picture is 1 high
const ROWS: &str = "
value kin_play_rows(w: int, h: int, from: int, to: int, by: int, time: f32) -> [u32] {
    var out: [u32] = [];
    var y = from;
    while y < to {
        for x in 0..w {
            let c = pixel((f32(x) + 0.5 - f32(w) * 0.5) / f32(h), (f32(h) * 0.5 - f32(y) - 0.5) / f32(h) TIME);
            push(&mut out, 4278190080 + u32(clamp(c.z, 0.0, 1.0) * 255.0 + 0.5) * 65536 + u32(clamp(c.y, 0.0, 1.0) * 255.0 + 0.5) * 256 + u32(clamp(c.x, 0.0, 1.0) * 255.0 + 0.5));
        }
        y += by;
    }
    out
}
";

fn give(v: Vec<u8>) -> usize {
    OUT.with_borrow_mut(|o| {
        *o = v;
        o.as_ptr() as usize
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn kin_size() -> usize {
    OUT.with_borrow(Vec::len)
}
/// Room for text from the page
#[unsafe(no_mangle)]
pub extern "C" fn kin_room(n: usize) -> usize {
    give(vec![0; n])
}
fn sources() -> Vec<Source> {
    let text = String::from_utf8(OUT.take()).unwrap_or_default();
    vec![Source { name: "std.kin".into(), text: run::STD.into() }, Source { name: "your code".into(), text }]
}

/// Reads the text in `kin_room`. Gives JSON: `{"bad": text}`, or what the program has
#[unsafe(no_mangle)]
pub extern "C" fn kin_load() -> usize {
    if let Some(l) = NOW.take() {
        // every call into the program is over, and the page let go of its code
        unsafe { Box::from_raw(std::ptr::from_ref(l).cast_mut()).free() };
    }
    let r = load();
    give(r.unwrap_or_else(|e| json!({ "bad": e })).to_string().into_bytes())
}
fn load() -> Result<serde_json::Value, String> {
    let mut files = sources();
    // looked at alone first, so that a mistake is never shown in text the reader did not write
    let p = run::parse(&files)?;
    let mut time = false;
    let draws = if let Some(k) = p.index.get("pixel") {
        let f = &p.funcs[*k];
        let takes: Vec<_> = f.params.iter().map(|x| &f.locals[x.0].ty).collect();
        use kinyras::tir::Type;
        time = takes.len() == 3;
        if !(2..=3).contains(&takes.len()) || takes.iter().any(|t| **t != Type::F32) || f.params.iter().any(|x| x.1) || f.ret != Type::V3 {
            return Err("`pixel` makes the picture here. It has to be\n  value pixel(x: f32, y: f32) -> v3 { .. }\nor, for a picture that moves,\n  value pixel(x: f32, y: f32, time: f32) -> v3 { .. }".into());
        }
        files.push(Source { name: "page".into(), text: ROWS.replace("TIME", if time { ", time" } else { "" }) });
        true
    } else {
        false
    };
    let checks: Vec<String> = p.checks.iter().map(|c| c.0.clone()).collect();
    let store = STORE.with(Arc::clone);
    store.tidy(KEEP);
    let l = run::load_with(files, &[], Mode::On, 0, store)?;
    NOW.set(Some(Box::leak(Box::new(l))));
    Ok(json!({ "draws": draws, "moves": time, "checks": checks }))
}

/// Colours of the rows `from, from + by, ..` below `to`, 4 bytes for each point
#[unsafe(no_mangle)]
pub extern "C" fn kin_rows(w: i32, h: i32, from: i32, to: i32, by: i32, time: f32) -> usize {
    let Some(l) = NOW.get() else { return give(Vec::new()) };
    let k = l.program.index["kin_play_rows"];
    let at = [w, h, from, to, by].map(i64::from);
    let args: Vec<*const u8> = at.iter().map(|x| std::ptr::from_ref(x).cast()).chain([std::ptr::from_ref(&time).cast()]).collect();
    let mut list = rt::List::new(std::ptr::null_mut(), 0, 0);
    // not a step: pictures are large, and the page has the last one
    rt::enter(k, (&raw mut list).cast(), args.as_ptr(), args.len());
    let v = if list.len > 0 { unsafe { std::slice::from_raw_parts(list.ptr, 4 * list.len as usize) }.to_vec() } else { Vec::new() };
    rt::arena_clear();
    give(v)
}
/// Runs one check. It holds if this comes back
#[unsafe(no_mangle)]
pub extern "C" fn kin_check(n: usize) {
    if let Some(l) = NOW.get() {
        let _ = l.call(l.program.checks[n].1, Vec::new(), |_| ());
    }
}
/// `[steps run, steps skipped, microseconds of making code, bytes of code]` since the program was loaded
#[unsafe(no_mangle)]
pub extern "C" fn kin_steps() -> usize {
    let v = NOW.get().map_or([0; 4], |l| [l.memo.ran.load(Relaxed), l.memo.kept_as_is.load(Relaxed), l.image.took.load(Relaxed), l.image.bytes.load(Relaxed)]);
    give(json!(v).to_string().into_bytes())
}
/// After a run that stopped: where and why
#[unsafe(no_mangle)]
pub extern "C" fn kin_why() -> usize {
    let f = wasm::failure();
    give(match (f, NOW.get()) {
        (Some(f), Some(l)) => l.told(&f),
        _ => "the program stopped".into(),
    }.into_bytes())
}

/// A program as a shader for the page. `kin_room` holds a line with the names of values whose numbers may change without a new shader,
/// divided by spaces, and then the text. Gives JSON: `{"bad": text}`, or `{"text": the shader, "given": [[name, name in the shader, type]]}`
#[unsafe(no_mangle)]
pub extern "C" fn kin_glsl() -> usize {
    use kinyras::tir::Type;
    let mut files = sources();
    let names = match files[1].text.split_once('\n') {
        Some((n, rest)) => { let n = n.to_string(); files[1].text = rest.into(); n }
        None => String::new(),
    };
    let r = run::parse_plain(&files).and_then(|p| {
        let g = slang_out::glsl(&p, "pixel", &names.split_whitespace().collect::<Vec<_>>(), "k_")?;
        let given: Vec<_> = g.given.iter().map(|(k, n)| {
            let t = match &p.funcs[*k].ret { Type::List(_) => "list".into(), t => t.say(&p.shapes) };
            json!([p.funcs[*k].name, n, t])
        }).collect();
        Ok(json!({ "text": g.text, "given": given }))
    });
    give(r.unwrap_or_else(|e| json!({ "bad": e })).to_string().into_bytes())
}
/// The memory of a value of the loaded program without parameters, whose name is in `kin_room`. Before a list stands its length, in 4 bytes
#[unsafe(no_mangle)]
pub extern "C" fn kin_value() -> usize {
    use kinyras::tir::Type;
    let name = String::from_utf8(OUT.take()).unwrap_or_default();
    let v = NOW.get().and_then(|l| {
        let k = *l.program.index.get(&name)?;
        let (t, shapes) = (l.program.funcs[k].ret.clone(), &l.program.shapes);
        let (list, n) = match &t { Type::List(t) => (true, rt::size(t, shapes)), t => (false, rt::size(t, shapes)) };
        l.call(k, Vec::new(), move |at| unsafe {
            if !list { return std::slice::from_raw_parts(at, n).to_vec(); }
            let x = at.cast::<rt::List>().read_unaligned();
            let mut v = (x.len as u32).to_le_bytes().to_vec();
            if x.len > 0 { v.extend_from_slice(std::slice::from_raw_parts(x.ptr, n * x.len as usize)); }
            v
        }).ok()
    });
    give(v.unwrap_or_default())
}

/// The text in `kin_room` as Rust to keep and edit
#[unsafe(no_mangle)]
pub extern "C" fn kin_rust() -> usize {
    give(rust_out::export_plain(&sources(), true, false).unwrap_or_else(|e| e).into_bytes())
}
/// All values of the text in `kin_room` that a shader can hold, as Slang
#[unsafe(no_mangle)]
pub extern "C" fn kin_slang() -> usize {
    let r = run::parse(&sources()).map(|p| {
        let own = |f: &kinyras::tir::Func| f.pos.file == 1 && f.body.is_some() && !p.checks.iter().any(|c| p.funcs[c.1].name == f.name);
        let can: Vec<&str> = p.funcs.iter().filter(|f| own(f) && slang_out::export(&p, &[&f.name], "").is_ok()).map(|f| f.name.as_str()).collect();
        if can.is_empty() { String::new() } else { slang_out::export(&p, &can, "").unwrap_or_default() }
    });
    give(r.unwrap_or_default().into_bytes())
}
