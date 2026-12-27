//! What strings, files and the clock can do, and `format!`.
//!
//! Every line of `OPS` is a Rust function. Machine code calls it, and exported Rust gets its source, so both give the same answers.
#[cfg(not(target_family = "wasm"))]
use crate::files as kin_files;
#[cfg(target_family = "wasm")]
use crate::page as kin_files;
use crate::rt::{self, List, World, size};
use crate::tir::{Small, Type};
use std::fmt::{self, Write};

pub struct Op {
    pub name: &'static str,
    /// Types as Kinyras writes them
    pub takes: &'static [&'static str],
    pub gives: &'static str,
    /// The answer is a part of the first argument, not a string of its own
    pub part: bool,
    /// It looks at or changes something outside the program: only an `act` may use it
    pub act: bool,
    /// What exported Rust gets
    pub source: fn() -> String,
    /// The places of the arguments, and the place of the answer
    pub run: unsafe fn(*const *const u8, *mut u8),
}

/// An argument out of memory. Lists are copied first, because Rust lays their items out in another way
trait Take<'a> {
    const KIN: &'static str;
    type Held;
    unsafe fn hold(p: *const u8) -> Self::Held;
    fn give(x: &'a Self::Held) -> Self;
}
impl<'a> Take<'a> for &'a str {
    const KIN: &'static str = "str";
    type Held = &'a str;
    unsafe fn hold(p: *const u8) -> &'a str {
        unsafe { rt::text(p) }
    }
    fn give(x: &'a &'a str) -> &'a str {
        x
    }
}
impl Take<'_> for i64 {
    const KIN: &'static str = "int";
    type Held = i64;
    unsafe fn hold(p: *const u8) -> i64 {
        unsafe { p.cast::<i64>().read_unaligned() }
    }
    fn give(x: &i64) -> i64 {
        *x
    }
}
impl Take<'_> for f64 {
    const KIN: &'static str = "f64";
    type Held = f64;
    unsafe fn hold(p: *const u8) -> f64 {
        unsafe { p.cast::<f64>().read_unaligned() }
    }
    fn give(x: &f64) -> f64 {
        *x
    }
}
impl<'a> Take<'a> for &'a [String] {
    const KIN: &'static str = "[str]";
    type Held = Vec<String>;
    unsafe fn hold(p: *const u8) -> Vec<String> {
        unsafe {
            let x = p.cast::<List>().read_unaligned();
            (0..x.len as usize).map(|i| rt::text(x.ptr.add(i * rt::LIST)).to_string()).collect()
        }
    }
    fn give(x: &'a Vec<String>) -> &'a [String] {
        x
    }
}
impl<'a> Take<'a> for &'a [u8] {
    const KIN: &'static str = "[u8]";
    type Held = Vec<u8>;
    unsafe fn hold(p: *const u8) -> Vec<u8> {
        unsafe {
            let x = p.cast::<List>().read_unaligned();
            (0..x.len as usize).map(|i| x.ptr.add(i * 4).read()).collect()
        }
    }
    fn give(x: &'a Vec<u8>) -> &'a [u8] {
        x
    }
}

/// An answer into memory
trait Give {
    const KIN: &'static str;
    const PART: bool = false;
    const SIZE: usize;
    unsafe fn give(self, p: *mut u8);
}
impl Give for &str {
    const KIN: &'static str = "str";
    const PART: bool = true;
    const SIZE: usize = rt::LIST;
    unsafe fn give(self, p: *mut u8) {
        unsafe { rt::put_part(self, p) }
    }
}
impl Give for String {
    const KIN: &'static str = "str";
    const SIZE: usize = rt::LIST;
    unsafe fn give(self, p: *mut u8) {
        unsafe { rt::put_text(&self, p) }
    }
}
impl Give for () {
    const KIN: &'static str = "()";
    const SIZE: usize = 0;
    unsafe fn give(self, _: *mut u8) {}
}
macro_rules! numbers {
    ($($t:ty, $kin:literal, $as:ty;)*) => { $(impl Give for $t {
        const KIN: &'static str = $kin;
        const SIZE: usize = size_of::<$as>();
        unsafe fn give(self, p: *mut u8) {
            unsafe { p.cast::<$as>().write_unaligned(self as $as) }
        }
    })* };
}
numbers! { i64, "int", i64; f32, "f32", f32; f64, "f64", f64; bool, "bool", u32; u8, "u8", u32; u16, "u16", u32; u32, "u32", u32; i32, "i32", i32; }
macro_rules! lists {
    ($($t:ty, $kin:literal;)*) => { $(impl Give for Vec<$t> {
        const KIN: &'static str = $kin;
        const SIZE: usize = rt::LIST;
        unsafe fn give(self, p: *mut u8) {
            let (n, s) = (self.len(), <$t>::SIZE);
            let q = rt::alloc((n * s) as i64);
            self.into_iter().enumerate().for_each(|(i, x)| unsafe { x.give(q.add(i * s)) });
            unsafe { p.cast::<List>().write_unaligned(List::new(q, n as i64, n as i64)) }
        }
    })* };
}
lists! { String, "[str]"; u8, "[u8]"; }
macro_rules! options {
    ($($t:ty, $kin:literal;)*) => { $(impl Give for Option<$t> {
        const KIN: &'static str = $kin;
        const SIZE: usize = 4 + <$t>::SIZE;
        unsafe fn give(self, p: *mut u8) {
            unsafe {
                p.cast::<u32>().write_unaligned(u32::from(self.is_some()));
                if let Some(x) = self { x.give(p.add(4)) }
            }
        }
    })* };
}
options! { i64, "int?"; String, "str?"; (String, String), "(str, str)?"; }
impl Give for (String, String) {
    const KIN: &'static str = "(str, str)";
    const SIZE: usize = 2 * rt::LIST;
    unsafe fn give(self, p: *mut u8) {
        unsafe {
            self.0.give(p);
            self.1.give(p.add(rt::LIST));
        }
    }
}
macro_rules! tries {
    ($($t:ty, $kin:literal;)*) => { $(
        /// The choice `T!`: its number, the answer, the reason
        impl Give for Result<$t, String> {
            const KIN: &'static str = $kin;
            const SIZE: usize = 8 + <$t>::SIZE + rt::LIST;
            unsafe fn give(self, p: *mut u8) {
                unsafe {
                    std::ptr::write_bytes(p, 0, Self::SIZE);
                    match self {
                        Ok(x) => x.give(p.add(8)),
                        Err(e) => {
                            p.cast::<i64>().write_unaligned(1);
                            e.give(p.add(8 + <$t>::SIZE));
                        }
                    }
                }
            }
        }
    )* };
}
tries! { String, "str!"; i64, "int!"; f32, "f32!"; f64, "f64!"; bool, "bool!"; u8, "u8!"; u16, "u16!"; u32, "u32!"; i32, "i32!"; (), "()!"; Vec<u8>, "[u8]!"; Vec<String>, "[str]!"; Option<String>, "str?!"; }

macro_rules! ops {
    ($($(#[$act:ident])? $name:ident($($a:ident: $t:ty),*) -> $r:ty = $e:expr;)*) => {
        pub const OPS: &[Op] = &[$({
            fn $name($($a: $t),*) -> $r { $e }
            #[allow(unused_assignments, unused_mut, unused_variables)]
            unsafe fn run(args: *const *const u8, out: *mut u8) {
                let mut n = 0;
                $(
                    let $a = unsafe { <$t as Take>::hold(args.add(n).read()) };
                    n += 1;
                )*
                unsafe { $name($(<$t as Take>::give(&$a)),*).give(out) }
            }
            Op {
                name: stringify!($name),
                takes: &[$(<$t as Take>::KIN),*],
                gives: <$r as Give>::KIN,
                part: <$r as Give>::PART,
                act: { const ACT: &[&str] = &[$(stringify!($act)),*]; !ACT.is_empty() },
                source: || format!("fn kin_{}({}) -> {} {{ {} }}", stringify!($name), <[String]>::join(&[$(format!("{}: {}", stringify!($a), stringify!($t))),*], ", "), stringify!($r), stringify!($e)),
                run,
            }
        }),*];
    };
}
ops! {
    trim(s: &str) -> &str = s.trim();
    trim_start(s: &str) -> &str = s.trim_start();
    trim_end(s: &str) -> &str = s.trim_end();
    starts_with(s: &str, part: &str) -> bool = s.starts_with(part);
    ends_with(s: &str, part: &str) -> bool = s.ends_with(part);
    contains(s: &str, part: &str) -> bool = s.contains(part);
    find(s: &str, part: &str) -> Option<i64> = s.find(part).map(|i| i as i64);
    rfind(s: &str, part: &str) -> Option<i64> = s.rfind(part).map(|i| i as i64);
    split(s: &str, by: &str) -> Vec<String> = s.split(by).map(str::to_string).collect();
    split_whitespace(s: &str) -> Vec<String> = s.split_whitespace().map(str::to_string).collect();
    lines(s: &str) -> Vec<String> = s.lines().map(str::to_string).collect();
    chars(s: &str) -> Vec<String> = s.chars().map(String::from).collect();
    bytes(s: &str) -> Vec<u8> = s.as_bytes().to_vec();
    split_once(s: &str, by: &str) -> Option<(String, String)> = s.split_once(by).map(|(a, b)| (a.to_string(), b.to_string()));
    rsplit_once(s: &str, by: &str) -> Option<(String, String)> = s.rsplit_once(by).map(|(a, b)| (a.to_string(), b.to_string()));
    strip_prefix(s: &str, part: &str) -> Option<String> = s.strip_prefix(part).map(str::to_string);
    strip_suffix(s: &str, part: &str) -> Option<String> = s.strip_suffix(part).map(str::to_string);
    replace(s: &str, from: &str, to: &str) -> String = s.replace(from, to);
    repeat(s: &str, n: i64) -> String = s.repeat(n.max(0) as usize);
    join(v: &[String], by: &str) -> String = v.join(by);
    to_lowercase(s: &str) -> String = s.to_lowercase();
    to_uppercase(s: &str) -> String = s.to_uppercase();
    to_ascii_lowercase(s: &str) -> String = s.to_ascii_lowercase();
    to_ascii_uppercase(s: &str) -> String = s.to_ascii_uppercase();
    from_utf8(b: &[u8]) -> Result<String, String> = String::from_utf8(b.to_vec()).map_err(|e| e.to_string());
    code(s: &str) -> i64 = s.chars().next().map_or(0, |c| c as i64);
    char(code: i64) -> String = u32::try_from(code).ok().and_then(char::from_u32).unwrap_or(char::REPLACEMENT_CHARACTER).to_string();
    is_alphabetic(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_alphabetic());
    is_numeric(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_numeric());
    is_alphanumeric(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_alphanumeric());
    is_whitespace(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_whitespace());
    is_uppercase(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_uppercase());
    is_lowercase(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_lowercase());
    is_ascii_alphabetic(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic());
    is_ascii_alphanumeric(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric());
    is_ascii_digit(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    is_ascii_hexdigit(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit());
    is_ascii_uppercase(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_ascii_uppercase());
    is_ascii_lowercase(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase());
    is_ascii_punctuation(s: &str) -> bool = !s.is_empty() && s.chars().all(|c| c.is_ascii_punctuation());
    parse_int(s: &str) -> Result<i64, String> = s.parse::<i64>().map_err(|e| e.to_string());
    parse_f32(s: &str) -> Result<f32, String> = s.parse::<f32>().map_err(|e| e.to_string());
    parse_f64(s: &str) -> Result<f64, String> = s.parse::<f64>().map_err(|e| e.to_string());
    parse_bool(s: &str) -> Result<bool, String> = s.parse::<bool>().map_err(|e| e.to_string());
    parse_u8(s: &str) -> Result<u8, String> = s.parse::<u8>().map_err(|e| e.to_string());
    parse_u16(s: &str) -> Result<u16, String> = s.parse::<u16>().map_err(|e| e.to_string());
    parse_u32(s: &str) -> Result<u32, String> = s.parse::<u32>().map_err(|e| e.to_string());
    parse_i32(s: &str) -> Result<i32, String> = s.parse::<i32>().map_err(|e| e.to_string());
    path_join(folder: &str, name: &str) -> String = kin_files::path_join(folder, name);
    path_folder(path: &str) -> String = kin_files::path_folder(path);
    path_name(path: &str) -> String = kin_files::path_name(path);
    path_stem(path: &str) -> String = kin_files::path_stem(path);
    path_ending(path: &str) -> String = kin_files::path_ending(path);
    #[act] read_text(path: &str) -> Result<String, String> = kin_files::read_text(path);
    #[act] find_text(path: &str) -> Result<Option<String>, String> = kin_files::find_text(path);
    #[act] read_bytes(path: &str) -> Result<Vec<u8>, String> = kin_files::read_bytes(path);
    #[act] write_text(path: &str, s: &str) -> Result<(), String> = kin_files::write_bytes(path, s.as_bytes());
    #[act] write_bytes(path: &str, b: &[u8]) -> Result<(), String> = kin_files::write_bytes(path, b);
    #[act] append_text(path: &str, s: &str) -> Result<(), String> = kin_files::append_text(path, s);
    #[act] create_text(path: &str, s: &str) -> Result<bool, String> = kin_files::create_text(path, s);
    #[act] save_text(path: &str, s: &str) -> Result<(), String> = kin_files::save_bytes(path, s.as_bytes());
    #[act] save_bytes(path: &str, b: &[u8]) -> Result<(), String> = kin_files::save_bytes(path, b);
    #[act] is_file(path: &str) -> bool = std::path::Path::new(path).is_file();
    #[act] is_folder(path: &str) -> bool = std::path::Path::new(path).is_dir();
    #[act] list_folder(path: &str) -> Result<Vec<String>, String> = kin_files::list_folder(path);
    #[act] make_folder(path: &str) -> Result<(), String> = kin_files::make_folder(path);
    #[act] remove_file(path: &str) -> Result<bool, String> = kin_files::remove_file(path);
    #[act] remove_folder(path: &str) -> Result<bool, String> = kin_files::remove_folder(path);
    #[act] move_file(from: &str, to: &str) -> Result<(), String> = kin_files::move_file(from, to);
    #[act] copy_file(from: &str, to: &str) -> Result<(), String> = kin_files::copy_file(from, to);
    #[act] file_size(path: &str) -> Result<i64, String> = kin_files::file_size(path);
    #[act] file_time(path: &str) -> Result<i64, String> = kin_files::file_time(path);
    #[act] temp_folder() -> String = kin_files::temp_folder();
    #[act] clock() -> f64 = kin_files::clock();
    #[act] unix_nanos() -> i64 = kin_files::unix_nanos();
    #[act] sleep(seconds: f64) -> () = kin_files::sleep(seconds);
    #[act] process_id() -> i64 = kin_files::process_id();
    #[act] env_var(name: &str) -> Option<String> = std::env::var(name).ok();
}
/// What `parse` can give
pub const PARSED: [&str; 8] = ["int", "f32", "f64", "bool", "u8", "u16", "u32", "i32"];

pub fn named(n: &str) -> Option<usize> {
    OPS.iter().position(|o| o.name == n)
}

/// What stands between `{` and `}` of `format!`
#[derive(Clone, Debug, PartialEq)]
pub struct Hole {
    /// Which argument: a name, a number, or nothing for the next one
    pub what: String,
    pub fill: char,
    pub align: Option<char>,
    pub plus: bool,
    pub alt: bool,
    pub zero: bool,
    /// A number, or an argument followed by `$`
    pub width: String,
    pub digits: String,
    /// "", "?", "x", "X", "b", "o", "e" or "E"
    pub kind: String,
}
/// Text and holes of `format!`, in Rust's words. Each piece is text and the hole after it
pub fn pieces(s: &str) -> Result<Vec<(String, Option<Hole>)>, String> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '{' | '}' if c.peek() == Some(&x) => {
                c.next();
                text.push(x);
            }
            '}' => return Err("a `}` stands alone".into()),
            '{' => {
                let mut inside = String::new();
                loop {
                    match c.next() {
                        Some('}') if !inside.ends_with(':') || c.peek() != Some(&'<') && c.peek() != Some(&'>') && c.peek() != Some(&'^') => break,
                        Some(x) => inside.push(x),
                        None => return Err("a `{` is not closed".into()),
                    }
                }
                out.push((std::mem::take(&mut text), Some(hole(&inside)?)));
            }
            x => text.push(x),
        }
    }
    if !text.is_empty() || out.is_empty() {
        out.push((text, None));
    }
    Ok(out)
}
/// The same text again. Holes that take the arguments one after another need no numbers
pub fn written(v: &[(String, Option<Hole>)]) -> String {
    let plain = v.iter().filter_map(|p| p.1.as_ref()).all(|h| !h.width.ends_with('$') && !h.digits.ends_with('$'));
    v.iter().map(|(t, h)| t.replace('{', "{{").replace('}', "}}") + &h.as_ref().map_or(String::new(), |h| if plain { Hole { what: String::new(), ..h.clone() }.to_string() } else { h.to_string() })).collect()
}
fn hole(s: &str) -> Result<Hole, String> {
    let (what, how) = s.split_once(':').unwrap_or((s, ""));
    let what = what.trim().to_string();
    if !what.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("`{{{what}}}` is not a name"));
    }
    let mut h = Hole { what, fill: ' ', align: None, plus: false, alt: false, zero: false, width: String::new(), digits: String::new(), kind: String::new() };
    let c: Vec<char> = how.trim_end().chars().collect();
    let mut i = 0;
    let side = |c: Option<&char>| c.copied().filter(|c| "<^>".contains(*c));
    if let Some(a) = side(c.get(1)) {
        (h.fill, h.align, i) = (c[0], Some(a), 2);
    } else if let Some(a) = side(c.first()) {
        (h.align, i) = (Some(a), 1);
    }
    let flag = |x: char, i: &mut usize| {
        let y = c.get(*i) == Some(&x);
        *i += usize::from(y);
        y
    };
    h.plus = flag('+', &mut i);
    h.alt = flag('#', &mut i);
    // `0$` is the first argument, not the flag
    h.zero = c.get(i + 1) != Some(&'$') && flag('0', &mut i);
    let count = |i: &mut usize| {
        let from = *i;
        while c.get(*i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_') {
            *i += 1;
        }
        if c.get(*i) == Some(&'$') {
            *i += 1;
            return c[from..*i].iter().collect();
        }
        *i = from;
        while c.get(*i).is_some_and(char::is_ascii_digit) {
            *i += 1;
        }
        c[from..*i].iter().collect::<String>()
    };
    h.width = count(&mut i);
    if c.get(i) == Some(&'.') {
        i += 1;
        h.digits = count(&mut i);
        if h.digits.is_empty() {
            return Err(format!("`{how}` has no number after `.`"));
        }
    }
    h.kind = c[i..].iter().collect();
    if !["", "?", "x", "X", "b", "o", "e", "E"].contains(&h.kind.as_str()) {
        return Err(format!("`{}` is not a way to write a value", h.kind));
    }
    Ok(h)
}
impl fmt::Display for Hole {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut s = String::new();
        if let Some(a) = self.align {
            if self.fill != ' ' {
                s.push(self.fill);
            }
            s.push(a);
        }
        s.extend([(self.plus, '+'), (self.alt, '#'), (self.zero, '0')].into_iter().filter(|x| x.0).map(|x| x.1));
        s += &self.width;
        if !self.digits.is_empty() {
            let _ = write!(s, ".{}", self.digits);
        }
        s += &self.kind;
        write!(f, "{{{}{}{s}}}", self.what, if s.is_empty() { "" } else { ":" })
    }
}

/// A value as exported Rust shows it
struct Show<'a> {
    t: &'a Type,
    w: &'a World,
    p: *const u8,
}
macro_rules! number {
    ($self:ident, $x:ident => $e:expr, $f:ident => $r:expr) => {{
        #[allow(dead_code)]
        fn get<T>(p: *const u8) -> T { unsafe { p.cast::<T>().read_unaligned() } }
        match $self.t {
            Type::Int => { let $x = get::<i64>($self.p); $e }
            Type::Small(Small::I32) => { let $x = get::<i32>($self.p); $e }
            Type::Small(Small::U32) => { let $x = get::<u32>($self.p); $e }
            Type::Small(Small::U16) => { let $x = get::<u32>($self.p) as u16; $e }
            Type::Small(Small::U8) => { let $x = get::<u32>($self.p) as u8; $e }
            $f => $r,
        }
    }};
}
macro_rules! bases {
    ($($t:ident)*) => { $(impl fmt::$t for Show<'_> {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            number!(self, x => fmt::$t::fmt(&x, f), _t => Err(fmt::Error))
        }
    })* };
}
bases! { LowerHex UpperHex Binary Octal }
macro_rules! powers {
    ($($t:ident)*) => { $(impl fmt::$t for Show<'_> {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            number!(self, x => fmt::$t::fmt(&x, f), t => match t {
                Type::F64 => fmt::$t::fmt(&get::<f64>(self.p), f),
                _ => fmt::$t::fmt(&get::<f32>(self.p), f),
            })
        }
    })* };
}
powers! { LowerExp UpperExp }
impl fmt::Display for Show<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        number!(self, x => fmt::Display::fmt(&x, f), t => match t {
            Type::F32 => fmt::Display::fmt(&get::<f32>(self.p), f),
            Type::F64 => fmt::Display::fmt(&get::<f64>(self.p), f),
            Type::Bool => fmt::Display::fmt(&(unsafe { self.p.read() } != 0), f),
            _ => fmt::Display::fmt(unsafe { rt::text(self.p) }, f),
        })
    }
}
impl Show<'_> {
    fn on<'a>(&'a self, t: &'a Type, o: usize) -> Show<'a> {
        Show { t, w: self.w, p: unsafe { self.p.add(o) } }
    }
    fn row<'a>(&'a self, v: impl Iterator<Item = &'a Type>) -> Vec<Show<'a>> {
        let mut o = 0;
        v.map(|t| { let x = self.on(t, o); o += size(t, &self.w.shapes); x }).collect()
    }
}
impl fmt::Debug for Show<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let at = |o: usize| unsafe { self.p.add(o).cast::<f32>().read_unaligned() };
        number!(self, x => fmt::Debug::fmt(&x, f), t => match t {
            Type::Ref(_) | Type::Arc(_) => unreachable!("erased before machine code"),
            Type::Unit | Type::Never => f.write_str("()"),
            Type::F32 => fmt::Debug::fmt(&at(0), f),
            Type::F64 => fmt::Debug::fmt(&unsafe { self.p.cast::<f64>().read_unaligned() }, f),
            Type::Bool => fmt::Debug::fmt(&(unsafe { self.p.read() } != 0), f),
            Type::V2 => fmt::Debug::fmt(&[at(0), at(4)], f),
            Type::V3 => fmt::Debug::fmt(&[at(0), at(4), at(8)], f),
            Type::Str => fmt::Debug::fmt(unsafe { rt::text(self.p) }, f),
            Type::Array(t, n) => f.debug_list().entries(self.row(std::iter::repeat_n(&**t, *n))).finish(),
            Type::List(e) => {
                let (x, s) = (unsafe { self.p.cast::<List>().read_unaligned() }, size(e, &self.w.shapes));
                f.debug_list().entries((0..x.len as usize).map(|i| Show { t: e, w: self.w, p: unsafe { x.ptr.add(i * s) } })).finish()
            }
            Type::Map(k, v) => {
                let x = unsafe { self.p.cast::<List>().read_unaligned() };
                let (a, b) = (size(k, &self.w.shapes), size(v, &self.w.shapes));
                let at = |i: usize| unsafe { (Show { t: k, w: self.w, p: x.ptr.add(i * (a + b)) }, Show { t: v, w: self.w, p: x.ptr.add(i * (a + b) + a) }) };
                let all = (0..x.len as usize).map(at);
                if **v == Type::Unit { f.debug_set().entries(all.map(|x| x.0)).finish() } else { f.debug_map().entries(all).finish() }
            }
            Type::Opt(t) => if unsafe { self.p.read() } == 0 { f.write_str("None") } else { f.debug_tuple("Some").field(&self.on(t, 4)).finish() },
            Type::Tuple(v) => {
                let mut o = f.debug_tuple("");
                self.row(v.iter()).iter().for_each(|x| { o.field(x); });
                o.finish()
            }
            Type::Shape(i) => {
                let s = &self.w.shapes[*i];
                let all = self.row(s.fields.iter().map(|f| &f.1));
                let (name, range, tuple) = if s.choice.is_empty() { (&s.name, 0..all.len(), false) } else {
                    let a = &s.choice[unsafe { self.p.cast::<i64>().read_unaligned() } as usize];
                    (&a.name, a.fields.clone(), a.tuple)
                };
                if range.is_empty() {
                    return f.write_str(name);
                }
                if tuple {
                    let mut o = f.debug_tuple(name);
                    range.for_each(|k| { o.field(&all[k]); });
                    return o.finish();
                }
                let mut o = f.debug_struct(name);
                range.for_each(|k| { o.field(if s.choice.is_empty() { &s.fields[k].0 } else { s.short(k) }, &all[k]); });
                o.finish()
            }
            Type::Int | Type::Small(_) => unreachable!(),
        })
    }
}

/// What machine code hands over with the places of the arguments
pub struct Format {
    pub pieces: Vec<(String, Option<Hole>)>,
    pub types: Vec<Type>,
}
impl Format {
    pub fn new(s: &str, types: Vec<Type>) -> Format {
        let mut pieces = pieces(s).expect("looked at by the compiler");
        // holes without a number take the arguments one after another
        pieces.iter_mut().filter_map(|p| p.1.as_mut()).enumerate().for_each(|(i, h)| if h.what.is_empty() { h.what = i.to_string() });
        Format { pieces, types }
    }
}
pub extern "C" fn format(f: *const Format, args: *const *const u8, out: *mut u8) {
    // leaked by the compiler
    let (f, w) = (unsafe { &*f }, rt::world());
    let mut s = String::new();
    for (text, h) in &f.pieces {
        s += text;
        let Some(h) = h else { continue };
        let at = |n: &str| n.parse::<usize>().unwrap();
        let count = |n: &str| match n.strip_suffix('$') {
            Some(n) => Some(unsafe { args.add(at(n)).read().cast::<i64>().read_unaligned() } as usize),
            None => n.parse().ok(),
        };
        let k = at(&h.what);
        let (t, digits, mut width) = (&f.types[k], count(&h.digits), count(&h.width).unwrap_or(0));
        let x = Show { t, w, p: unsafe { args.add(k).read() } };
        let number = !matches!(t, Type::Str | Type::Bool);
        // Rust writes a string in quotes without looking at the width
        if h.kind == "?" && *t == Type::Str {
            width = 0;
        }
        let zero = if h.zero && number { std::mem::take(&mut width) } else { 0 };
        let one = way(h, &x, zero, digits);
        let room = width.saturating_sub(one.chars().count());
        let left = match h.align.unwrap_or(if number { '>' } else { '<' }) { '<' => 0, '^' => room / 2, _ => room };
        s.extend(std::iter::repeat_n(h.fill, left));
        s += &one;
        s.extend(std::iter::repeat_n(h.fill, room - left));
    }
    unsafe { rt::put_text(&s, out) }
}
/// Rust reads how to write a value from the source, so every way is written here. `w` is the width of a number filled up with zeros
fn way(h: &Hole, x: &Show, w: usize, digits: Option<usize>) -> String {
    macro_rules! ways {
        ($($kind:literal)*) => { match (h.kind.as_str(), h.plus, h.alt, digits) {
            $(
                ($kind, false, false, None) => format!(concat!("{:0w$", $kind, "}"), x, w = w),
                ($kind, true, false, None) => format!(concat!("{:+0w$", $kind, "}"), x, w = w),
                ($kind, false, true, None) => format!(concat!("{:#0w$", $kind, "}"), x, w = w),
                ($kind, true, true, None) => format!(concat!("{:+#0w$", $kind, "}"), x, w = w),
                ($kind, false, false, Some(d)) => format!(concat!("{:0w$.d$", $kind, "}"), x, w = w, d = d),
                ($kind, true, false, Some(d)) => format!(concat!("{:+0w$.d$", $kind, "}"), x, w = w, d = d),
                ($kind, false, true, Some(d)) => format!(concat!("{:#0w$.d$", $kind, "}"), x, w = w, d = d),
                ($kind, true, true, Some(d)) => format!(concat!("{:+#0w$.d$", $kind, "}"), x, w = w, d = d),
            )*
            _ => unreachable!("the parser knows every way"),
        } };
    }
    ways!("" "?" "x" "X" "b" "o" "e" "E")
}
pub extern "C" fn run(op: i64, args: *const *const u8, out: *mut u8) {
    unsafe { (OPS[op as usize].run)(args, out) }
}
