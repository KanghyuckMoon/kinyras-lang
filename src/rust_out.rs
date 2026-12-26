//! Writes the typed tree back out as Rust source, so that a product can use a program without Kinyras.
//!
//! An outside value is called as a function of the same name in `super::outside`.
use crate::check::{Program, each};
use crate::syntax::Op;
use crate::tir::*;
use std::collections::BTreeSet;
use std::fmt::Write;

const HEAD: &str = r#"// Written by Kinyras. Edit the .kin source, not this file.
#![allow(unused_mut, unused_variables, unused_parens, unused_braces, unused_labels, unused_imports, unused_assignments, unreachable_code, dead_code, non_snake_case, clippy::all)]
use std::sync::OnceLock;

/// Named so that serde does not take it for a borrowed string
pub type Word = &'static str;
fn vadd<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] + b[k]) }
fn vsub<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] - b[k]) }
fn vmul<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] * b[k]) }
fn vdiv<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] { std::array::from_fn(|k| a[k] / b[k]) }
fn vscale<const N: usize>(a: [f32; N], b: f32) -> [f32; N] { a.map(|x| x * b) }
fn vover<const N: usize>(a: [f32; N], b: f32) -> [f32; N] { a.map(|x| x / b) }
fn vneg<const N: usize>(a: [f32; N]) -> [f32; N] { a.map(|x| -x) }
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

struct Out<'a> {
    p: &'a Program,
    names: Vec<String>,
    s: String,
    deep: usize,
    loops: Vec<usize>,
    count: usize,
    f: usize,
}

fn word(n: &str) -> String {
    let n = n.replace('.', "__");
    if ["type", "move", "box", "ref", "where", "dyn", "use", "mod", "pub", "match", "impl", "trait", "enum", "loop", "static", "const", "crate", "super", "final", "macro", "yield", "try"].contains(&n.as_str()) { format!("{n}_") } else { n }
}

/// Every value that can be called (and the checks, if `tests`) as one file.
/// Strings that are read stay until the program ends: strings in exported source are `&'static str`.
const WORDS: &str = r#"
fn some_word<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<&'static str>, D::Error> {
    Ok(<Option<String> as serde::Deserialize>::deserialize(d)?.map(|s| &*s.leak()))
}
fn word<'de, D: serde::Deserializer<'de>>(d: D) -> Result<&'static str, D::Error> {
    Ok(<String as serde::Deserialize>::deserialize(d)?.leak())
}
"#;

/// `json`: lets serde read and write the shapes.
pub fn export(p: &Program, tests: bool, json: bool) -> String {
    let mut names = vec![String::new(); p.funcs.len()];
    for (n, k) in &p.index {
        names[*k] = word(n);
    }
    for (n, k) in &p.checks {
        names[*k] = word(n);
    }
    let mut want: Vec<usize> = p.index.iter().filter(|(n, k)| !n.contains('.') && p.funcs[**k].body.is_some()).map(|x| *x.1).collect();
    if tests {
        want.extend(p.checks.iter().map(|c| c.1));
    }
    let mut all: BTreeSet<usize> = BTreeSet::new();
    while let Some(k) = want.pop() {
        if all.insert(k) {
            if let Some(b) = &p.funcs[k].body {
                each(b, &mut |e| if let K::Call(k, _) = &e.k { want.push(*k) });
            }
        }
    }
    let mut head = String::from(HEAD);
    if all.iter().any(|k| p.funcs[*k].body.is_none()) {
        head = head.replacen("use std::sync", "use super::outside::*;\nuse std::sync", 1);
    }
    let mut o = Out { p, names, s: head, deep: 0, loops: Vec::new(), count: 0, f: 0 };
    if json {
        o.s += WORDS;
    }
    for s in &p.shapes {
        let copy = s.fields.iter().all(|f| f.1.flat());
        let _ = write!(o.s, "\n#[derive(Clone, Debug, PartialEq{}{})]\npub struct {} {{\n", if copy { ", Copy" } else { "" }, if json { ", serde::Serialize, serde::Deserialize" } else { "" }, s.name);
        for (n, t) in &s.fields {
            match t {
                Type::Str if json => o.s += "    #[serde(deserialize_with = \"word\")]\n",
                Type::Opt(e) if json && **e == Type::Str => o.s += "    #[serde(deserialize_with = \"some_word\")]\n",
                _ => {}
            }
            let _ = writeln!(o.s, "    pub {}: {},", word(n), o.ty(t));
        }
        o.s += "}\n";
    }
    for k in all {
        o.func(k);
    }
    o.s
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
    fn ty(&self, t: &Type) -> String {
        match t {
            Type::Unit | Type::Never => "()".into(),
            Type::Bool => "bool".into(),
            Type::Int => "i64".into(),
            Type::F32 => "f32".into(),
            Type::F64 => "f64".into(),
            Type::V2 => "[f32; 2]".into(),
            Type::V3 => "[f32; 3]".into(),
            Type::Str => "Word".into(),
            Type::List(t) => format!("Vec<{}>", self.ty(t)),
            Type::Opt(t) => format!("Option<{}>", self.ty(t)),
            Type::Tuple(v) => format!("({},)", v.iter().map(|t| self.ty(t)).collect::<Vec<_>>().join(", ")),
            Type::Shape(i) => self.p.shapes[*i].name.clone(),
        }
    }
    fn local(&self, i: Id) -> String {
        let n = &self.p.funcs[self.f].locals[i].name;
        format!("{}_{i}", if n == "_" { "u" } else { n })
    }
    fn line(&mut self, s: &str) {
        self.s.extend(std::iter::repeat_n("    ", self.deep));
        self.s += s;
        self.s.push('\n');
    }
    fn func(&mut self, k: usize) {
        let f = &self.p.funcs[k];
        let Some(body) = &f.body else { return };
        self.f = k;
        let name = self.names[k].clone();
        self.s.push('\n');
        if self.p.checks.iter().any(|c| c.1 == k) {
            self.line("#[test]");
            self.line(&format!("fn {name}() {{"));
        } else if f.params.is_empty() {
            let t = self.ty(&f.ret);
            self.line(&format!("pub fn {name}() -> &'static {t} {{"));
            self.line(&format!("    static V: OnceLock<{t}> = OnceLock::new();"));
            self.line("    V.get_or_init(|| {");
        } else {
            let ps: Vec<String> = f.params.iter().map(|(i, inout)| {
                let t = &f.locals[*i].ty;
                let say = match (t, inout) {
                    (_, true) => format!("&mut {}", self.ty(t)),
                    (Type::List(e), _) => format!("&[{}]", self.ty(e)),
                    _ if t.flat() => format!("mut {}", self.ty(t)),
                    _ => format!("&{}", self.ty(t)),
                };
                match say.strip_prefix("mut ") {
                    Some(t) => format!("{}: {t}", self.local(*i)),
                    None => format!("{}: {say}", self.local(*i)),
                }
            }).collect();
            let ret = if f.ret == Type::Unit { String::new() } else { format!(" -> {}", self.ty(&f.ret)) };
            self.line(&format!("pub fn {name}({}){ret} {{", ps.join(", ")));
        }
        let once = f.params.is_empty() && !self.p.checks.iter().any(|c| c.1 == k);
        self.deep = 1 + usize::from(once);
        self.inside(body);
        self.deep = 0;
        if once {
            self.line("    })");
        }
        self.line("}");
    }
    /// The lines of a body and its last value
    fn inside(&mut self, e: &E) {
        match &e.k {
            K::Block(None, v, last) => self.rows(v, last.as_deref()),
            _ => {
                let v = self.val(e);
                self.line(&v);
            }
        }
    }
    /// Lines and a last value. If the last value is a name made here, it is moved out, not copied
    fn rows(&mut self, v: &[S], last: Option<&E>) {
        v.iter().for_each(|s| self.stmt(s));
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
        self.deep += 1;
        f(self);
        self.deep -= 1;
        let s = std::mem::replace(&mut self.s, old);
        format!("{{\n{s}{}}}", "    ".repeat(self.deep))
    }
    /// This name is a reference, so it is read with `*`
    fn points(&self, i: Id) -> bool {
        let f = &self.p.funcs[self.f];
        let l = &f.locals[i];
        l.alias.is_some() || f.params.iter().any(|p| p.0 == i && (p.1 || !l.ty.flat()))
    }
    fn stmt(&mut self, s: &S) {
        match s {
            S::Let(id, e) => {
                let l = &self.p.funcs[self.f].locals[*id];
                let (n, alias) = (self.local(*id), l.alias);
                let t = self.ty(&l.ty);
                let line = match alias {
                    Some(m) => format!("let {n} = &{}{};", if m { "mut " } else { "" }, self.place(e, m)),
                    None => format!("let mut {n}: {t} = {};", self.val(e)),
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
                let head = format!("for {n} in {a}..{b}");
                self.looped(&head, v);
            }
            S::While(c, v) => {
                let head = if matches!(c.k, K::B(true)) { "loop".into() } else { format!("while {}", self.val(c)) };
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
                    v.iter().for_each(|s| self.stmt(s));
                } else {
                    let v = self.val(e);
                    self.line(&format!("{v};"));
                }
            }
            S::Must(c, show, _, say) => {
                let c = self.val(c);
                let mut args = String::new();
                let mut text = say.clone().unwrap_or_default().replace('{', "{{").replace('}', "}}");
                for (n, e) in show.iter().take(6) {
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
        let b = self.body(|o| v.iter().for_each(|s| o.stmt(s)));
        self.loops.pop();
        self.line(&format!("'w{n}: {head} {b}"));
    }
    /// Text used as a place
    fn place(&mut self, e: &E, change: bool) -> String {
        match &e.k {
            K::Local(i) => if self.points(*i) { format!("(*{})", self.local(*i)) } else { self.local(*i) },
            K::Field(a, k) => {
                let p = self.place(a, change);
                match &a.ty {
                    Type::Shape(i) => format!("{p}.{}", word(&self.p.shapes[*i].fields[*k].0)),
                    _ => format!("{p}.{k}"),
                }
            }
            K::Comp(a, k) => format!("{}[{k}]", self.place(a, change)),
            K::CompAt(a, i, _) | K::At(a, i, _) => {
                let i = self.val(i);
                format!("{}[({i}) as usize]", self.place(a, change))
            }
            K::Unwrap(a, _) => format!("(*{}.{}().unwrap())", self.place(a, change), if change { "as_mut" } else { "as_ref" }),
            K::Call(k, v) if v.is_empty() && e.place() => format!("(*{}())", self.names[*k]),
            K::Slice(a, i, j, _) => {
                let a = self.place(a, change);
                let end = |o: &mut Self, e: &Option<Box<E>>| e.as_ref().map_or(String::new(), |e| format!("({}) as usize", o.val(e)));
                let (i, j) = (end(self, i), end(self, j));
                format!("{a}[{i}..{j}]")
            }
            _ => format!("({})", self.val(e)),
        }
    }
    fn many(&mut self, v: &[E]) -> String {
        v.iter().map(|e| self.val(e)).collect::<Vec<_>>().join(", ")
    }
    /// Text used as a value
    fn val(&mut self, e: &E) -> String {
        if e.place() {
            let p = self.place(e, false);
            return if e.ty.flat() { p } else { format!("{p}.clone()") };
        }
        match &e.k {
            K::F(x) if x.is_finite() => format!("{}{x:?}f32{}", if *x < 0.0 { "(" } else { "" }, if *x < 0.0 { ")" } else { "" }),
            K::F(x) => if *x > 0.0 { "f32::INFINITY".into() } else if *x < 0.0 { "f32::NEG_INFINITY".into() } else { "f32::NAN".into() },
            K::D(x) => format!("({x:?}f64)"),
            K::I(x) => if *x < 0 { format!("({x}i64)") } else { format!("{x}i64") },
            K::B(x) => x.to_string(),
            K::S(x) => format!("{x:?}"),
            K::Field(..) | K::Comp(..) | K::At(..) | K::CompAt(..) | K::Unwrap(..) => {
                let p = self.place(e, false);
                if e.ty.flat() { p } else { format!("{p}.clone()") }
            }
            K::Slice(..) => format!("{}.to_vec()", self.place(e, false)),
            K::Copy(a) => {
                let p = self.place(a, false);
                if matches!(a.ty, Type::List(_)) { format!("{p}.to_vec()") } else { format!("{p}.clone()") }
            }
            K::Bin(op, a, b, _) => {
                let (x, y) = if a.ty.flat() { (self.val(a), self.val(b)) } else { (self.place(a, false), self.place(b, false)) };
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
                if let (Type::Int, Some(n)) = (&a.ty, match op { Op::Add => Some("add"), Op::Sub => Some("sub"), Op::Mul => Some("mul"), _ => None }) {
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
                if a.ty == Type::Int { format!("({v}).wrapping_neg()") } else if matches!(a.ty, Type::V2 | Type::V3) { format!("vneg({v})") } else { format!("(-{v})") }
            }
            K::Not(a) => format!("(!{})", self.val(a)),
            K::Math(m, v) => self.math(*m, v),
            K::Call(k, v) => {
                let a: Vec<String> = v.iter().map(|a| match &a.k {
                    K::Mut(p) => format!("&mut {}", self.place(p, true)),
                    _ if a.ty.flat() => self.val(a),
                    _ => format!("&{}", self.place(a, false)),
                }).collect();
                format!("{}({})", self.names[*k], a.join(", "))
            }
            K::Mut(_) => unreachable!("the caller writes the place to pass"),
            K::Shape(v, _) => {
                let Type::Shape(i) = e.ty else { unreachable!() };
                let f: Vec<String> = v.iter().enumerate().map(|(k, e)| format!("{}: {}", word(&self.p.shapes[i].fields[k].0), self.val(e))).collect();
                format!("{} {{ {} }}", self.p.shapes[i].name, f.join(", "))
            }
            K::Tuple(v) => format!("({},)", self.many(v)),
            K::Vec(v) => format!("[{}]", self.many(v)),
            K::List(v) => format!("vec![{}]", self.many(v)),
            K::Fill(a, n) => format!("vec![{}; ({}) as usize]", self.val(a), self.val(n)),
            K::None => "None".into(),
            K::Some(a) => format!("Some({})", self.val(a)),
            K::IsSome(a) => format!("{}.is_some()", self.place(a, false)),
            K::If(c, a, b) => {
                let c = self.val(c);
                let a = self.body(|o| o.inside(a));
                if matches!(&b.k, K::Block(None, v, None) if v.is_empty()) {
                    return format!("if {c} {a}");
                }
                let b = self.body(|o| o.inside(b));
                format!("(if {c} {a} else {b})")
            }
            K::Block(l, v, last) => {
                let b = self.body(|o| o.rows(v, last.as_deref()));
                l.map_or(format!("({b})"), |l| format!("('b{l}: {b})"))
            }
            K::Len(a) => format!("({}.len() as i64)", self.place(a, false)),
            K::Push(a, x) => {
                let x = self.val(x);
                format!("{{ let v = {x}; {}.push(v); }}", self.place(a, true))
            }
            K::Append(a, x) => {
                let x = self.val(x);
                format!("{{ let v = {x}; {}.extend(v); }}", self.place(a, true))
            }
            K::Truncate(a, n) => {
                let n = self.val(n);
                format!("{{ let n = ({n}).max(0) as usize; {}.truncate(n); }}", self.place(a, true))
            }
            K::Reverse(a) => format!("{}.reverse()", self.place(a, true)),
            K::SortBy(a, k) => {
                let cmp = match &k.ty { Type::List(t) if **t == Type::Int => "i64::cmp", Type::List(t) if **t == Type::F64 => "f64::total_cmp", _ => "f32::total_cmp" };
                let k = self.val(k);
                format!("{{ let k = {k}; sort_keys(&mut {}, k, {cmp}); }}", self.place(a, true))
            }
            K::Rng(a, b) => format!("rng_new({}, {})", self.val(a), self.val(b)),
            K::Rand(a) => format!("rng_rand(&mut {})", self.place(a, true)),
            K::Local(_) => unreachable!(),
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
            Math::RemEuclid | Math::IntRemEuclid => f("rem_euclid"),
            Math::Min | Math::IntMin => f("min"),
            Math::Max | Math::IntMax => f("max"),
            Math::Finite => f("is_finite"),
            Math::F32 => format!("({a} as f32)"),
            Math::F64 => format!("({a} as f64)"),
            Math::Int => format!("({a} as i64)"),
            Math::FloatBits => format!("({a}.to_bits() as i64)"),
            Math::BitAnd => format!("({a} & {b})"),
            Math::BitOr => format!("({a} | {b})"),
            Math::BitXor => format!("({a} ^ {b})"),
            Math::Shl => format!("({a}).wrapping_shl(({b}) as u32)"),
            Math::Shr => format!("((({a}) as u64).wrapping_shr(({b}) as u32) as i64)"),
            Math::TrailingZeros => format!("(({a}).trailing_zeros() as i64)"),
            Math::ReverseBits => format!("({a}).reverse_bits()"),
        }
    }
}
