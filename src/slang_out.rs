//! Writes values as Slang source, so that a shader runs the same formulas as the CPU.
//!
//! Only what a shader can do: numbers, vectors, shapes, choices, tuples, arrays, values that may be missing, loops. Lists, strings, `f64`,
//! `u8`, `u16` and random numbers are refused (K050). An outside value is a function of the same name that the shader has already declared, and a shape with the
//! single field `outside` is a struct of the shader's own.
//!
//! In a shader `int` has 32 bits. `sin`, `exp` and their like round as the GPU does, so answers agree closely, not to the bit.
use crate::check::{Program, each, each_in, walk};
use crate::syntax::Op;
use crate::tir::*;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

const HEAD: &str = r#"// Written by Kinyras. Edit the .kin source, not this file.
#ifndef KIN_HEAD
#define KIN_HEAD
struct Kin_opt<T> { bool some; T v; };
struct Kin_2<A, B> { A a0; B a1; };
struct Kin_3<A, B, C> { A a0; B a1; C a2; };
struct Kin_4<A, B, C, D> { A a0; B a1; C a2; D a3; };
float kin_signum(float x) { return asfloat((asuint(x) & 0x80000000u) | 0x3f800000u); }
float kin_round(float x) { return trunc(x + (x < 0.0 ? -0.5 : 0.5)); }
float kin_powf(float x, float y) { return y == 0.0 ? 1.0 : pow(x, y); }
float kin_powi<let N : int>(float x)
{
    float r = 1.0;
    [ForceUnroll]
    for (int i = 0; i < N; i++)
        r *= x;
    return r;
}
#endif
"#;

struct Out<'a> {
    p: &'a Program,
    /// put before every name, so that the shader's own names stay free
    prefix: &'a str,
    s: String,
    deep: usize,
    temps: usize,
    f: usize,
    /// names that stand for a place: what to write instead
    alias: HashMap<Id, String>,
    /// names that change after they are made
    changed: BTreeSet<Id>,
    /// around the line being written: loops (`Some`: its number and whether its name is used) and blocks left by a label
    around: Vec<(char, usize)>,
    named: BTreeSet<(char, usize)>,
    fail: Option<String>,
}

/// The values named in `want`, and all they need, as one Slang file. Every name gets `prefix` in front.
pub fn export(p: &Program, want: &[&str], prefix: &str) -> Result<String, String> {
    let mut todo = Vec::new();
    for n in want {
        todo.push(*p.index.get(*n).ok_or(format!("there is no value named `{n}`"))?);
    }
    let mut all = BTreeSet::new();
    while let Some(k) = todo.pop() {
        if all.insert(k) {
            if let Some(b) = &p.funcs[k].body {
                each(b, &mut |e| if let K::Call(k, _) = &e.k { todo.push(*k) });
            }
        }
    }
    let mut o = Out { p, prefix, s: String::new(), deep: 0, temps: 0, f: 0, alias: HashMap::new(), changed: BTreeSet::new(), around: Vec::new(), named: BTreeSet::new(), fail: None };
    // shapes in the order in which they need each other
    let mut shapes = Vec::new();
    for &k in &all {
        let f = &p.funcs[k];
        for l in &f.locals {
            shapes_in(p, &l.ty, &mut shapes);
        }
        shapes_in(p, &f.ret, &mut shapes);
        if let Some(b) = &f.body {
            each(b, &mut |e| shapes_in(p, &e.ty, &mut shapes));
        }
    }
    for i in shapes {
        let s = &p.shapes[i];
        let fields: Vec<String> = s.fields.iter().map(|(n, t)| format!("    {} {};\n", o.ty(t), word(n))).collect();
        let _ = write!(o.s, "\nstruct {prefix}{}\n{{\n{}}};\n", s.name, fields.concat());
    }
    let (inside, outside): (Vec<usize>, Vec<usize>) = all.into_iter().partition(|k| p.funcs[*k].body.is_some());
    // Slang finds functions wherever they stand; the outside ones are the shader's
    if !outside.is_empty() {
        o.s += "\n// The shader has these:\n";
    }
    for k in outside {
        let h = o.head(k);
        let _ = writeln!(o.s, "// {h};");
    }
    for k in inside {
        o.func(k);
        if let Some(why) = o.fail.take() {
            return Err(format!("K050 `{}` cannot run in a shader: {why}", p.funcs[k].name));
        }
    }
    Ok(format!("{HEAD}{}", o.s))
}

fn shapes_in(p: &Program, t: &Type, out: &mut Vec<usize>) {
    match t {
        Type::List(t) | Type::Opt(t) | Type::Array(t, _) => shapes_in(p, t, out),
        Type::Tuple(v) => v.iter().for_each(|t| shapes_in(p, t, out)),
        Type::Shape(i) if !out.contains(i) && !p.shapes[*i].opaque() => {
            p.shapes[*i].fields.iter().for_each(|f| shapes_in(p, &f.1, out));
            out.push(*i);
        }
        _ => {}
    }
}

/// Words of Slang that a name in a program may be
fn word(n: &str) -> String {
    // the number of the alternative, which is named after all of them
    if n.contains(' ') {
        return "which".into();
    }
    let n = n.replace('.', "__");
    const TAKEN: &[&str] = &[
        "in", "out", "inout", "float", "half", "double", "uint", "vector", "matrix", "point", "line", "triangle", "sample", "linear", "centroid", "precise", "shared", "register", "packoffset", "return", "struct", "class", "interface",
        "extension", "import", "module", "this", "This", "none", "true", "false", "switch", "case", "default", "do", "for", "while", "if", "else", "static", "const", "uniform", "groupshared", "typedef", "namespace", "using", "enum", "func",
        "property", "get", "set", "public", "private", "internal", "discard", "defer", "try", "catch", "throw", "throws", "where", "is", "as", "each", "expand", "no_diff", "optional", "void", "bool", "int", "string", "volatile", "extern", "export",
        "row_major", "column_major", "snorm", "unorm", "payload", "continue", "break", "new", "delete", "template", "operator", "sizeof", "lineadj", "triangleadj", "vertices", "indices", "primitives", "nointerpolation", "noperspective", "globallycoherent",
    ];
    if TAKEN.contains(&n.as_str()) { format!("{n}_") } else { n }
}

/// A value given without any line before it, however often it is written: worth no name
fn plain(e: &E) -> bool {
    matches!(&e.k, K::F(_) | K::I(_) | K::B(_))
}
fn bare(e: &E) -> &E {
    match &e.k {
        K::Block(None, v, Some(x)) if v.iter().all(|s| matches!(s, S::Line(_))) => bare(x),
        _ => e,
    }
}

/// `if x < lo { lo } else if x > hi { hi } else { x }`, which a GPU does in one step where an `if` can become a jump
fn clamped(e: &E) -> Option<(&E, &E, &E)> {
    fn same(a: &E, b: &E) -> bool {
        match (&bare(a).k, &bare(b).k) {
            (K::Copy(a), _) => same(a, b),
            (_, K::Copy(b)) => same(a, b),
            (K::Local(a), K::Local(b)) => a == b,
            (K::F(a), K::F(b)) => a.to_bits() == b.to_bits(),
            (K::I(a), K::I(b)) => a == b,
            (K::Field(a, i), K::Field(b, k)) | (K::Comp(a, i), K::Comp(b, k)) => i == k && same(a, b),
            _ => false,
        }
    }
    if !matches!(e.ty, Type::F32 | Type::Int | Type::Small(_)) { return None; }
    let K::If(below, low, rest) = &e.k else { return None };
    let K::If(above, high, x) = &bare(rest).k else { return None };
    let (K::Bin(Op::Lt, x1, lo, _), K::Bin(Op::Gt, x2, hi, _)) = (&bare(below).k, &bare(above).k) else { return None };
    (same(x1, x) && same(x2, x) && same(lo, low) && same(hi, high)).then_some((x1, lo, hi))
}

/// Whether the first thing `v` does with an array of `n` places is to write all of them, in one loop. Then what it was made with is
/// never read, and a GPU would still store it
fn written_first(v: &[S], names: &mut BTreeSet<usize>, n: usize) -> Option<bool> {
    fn told(s: &S, names: &BTreeSet<usize>) -> bool {
        let mut yes = false;
        each_in(s, &mut |e| yes |= matches!(&e.k, K::Local(i) if names.contains(i)));
        yes
    }
    for s in v {
        if !told(s, names) { continue; }
        return match s {
            S::Let(i, e) if matches!(&e.changed().unwrap_or(e).k, K::Local(_)) => {
                // another name for it, or a copy that reads it
                if !matches!(e.k, K::Mut(_)) { return Some(false); }
                names.insert(*i);
                continue;
            }
            S::Expr(E { k: K::Block(None, v, last), .. }) => match written_first(v, names, n) {
                None if last.is_some() => Some(false),
                None => continue,
                x => x,
            },
            S::Range(i, a, b, v) if matches!((&a.k, &b.k), (K::I(0), K::I(k)) if *k == n as i64) => {
                let whole = |s: &S| matches!(s, S::Set(E { k: K::At(a, at, _), .. }, x)
                    if matches!(&a.k, K::Local(k) if names.contains(k)) && matches!(&bare(at).k, K::Local(k) if k == i)
                        && !told(&S::Expr(x.clone()), names));
                let mut v = v;
                while let [S::Expr(E { k: K::Block(None, inner, None), .. })] = v.as_slice() { v = inner; }
                let mut stops = false;
                walk(&E::new(Type::Unit, K::Block(None, v.clone(), None)), &mut |s| stops |= matches!(s, S::Break | S::Continue | S::Leave(..) | S::Return(_)));
                Some(!stops && v.iter().filter(|s| told(s, names)).count() == 1 && v.iter().any(whole))
            }
            _ => Some(false),
        };
    }
    None
}

impl Out<'_> {
    fn no(&mut self, why: impl Into<String>) -> String {
        self.fail.get_or_insert(why.into());
        "0".into()
    }
    fn ty(&mut self, t: &Type) -> String {
        match t {
            Type::Ref(_) => self.no("it borrows"),
            Type::Unit | Type::Never => "void".into(),
            Type::Bool => "bool".into(),
            Type::Int | Type::Small(Small::I32) => "int".into(),
            Type::Small(Small::U32) => "uint".into(),
            Type::Array(t, 4) if **t == Type::F32 => "float4".into(),
            Type::Array(t, n) => format!("Array<{}, {n}>", self.ty(t)),
            Type::F32 => "float".into(),
            Type::V2 => "float2".into(),
            Type::V3 => "float3".into(),
            Type::Opt(t) => format!("Kin_opt<{}>", self.ty(t)),
            Type::Tuple(v) if (2..=4).contains(&v.len()) => format!("Kin_{}<{}>", v.len(), v.iter().map(|t| self.ty(t)).collect::<Vec<_>>().join(", ")),
            Type::Shape(i) => format!("{}{}", self.prefix, self.p.shapes[*i].name),
            Type::Small(_) | Type::F64 | Type::Str | Type::Map(..) | Type::List(_) | Type::Tuple(_) => {
                let t = t.say(&self.p.shapes);
                self.no(format!("it has a `{t}`"))
            }
        }
    }
    fn name(&self, k: usize) -> String {
        word(&format!("{}{}", self.prefix, self.p.funcs[k].name))
    }
    fn head(&mut self, k: usize) -> String {
        let f = &self.p.funcs[k];
        self.f = k;
        let ps: Vec<String> = f.params.iter().map(|(i, inout)| format!("{}{} {}", if *inout { "inout " } else { "" }, self.ty(&f.locals[*i].ty), self.local(*i))).collect();
        format!("{} {}({})", self.ty(&f.ret), self.name(k), ps.join(", "))
    }
    fn local(&self, i: Id) -> String {
        let n = &self.p.funcs[self.f].locals[i].name;
        // a name may hold any letter, Slang's may not
        let n: String = n.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        format!("{}_{i}", n.trim_matches('_'))
    }
    fn line(&mut self, s: &str) {
        self.s.extend(std::iter::repeat_n("    ", self.deep));
        self.s += s;
        self.s.push('\n');
    }
    fn temp(&mut self) -> String {
        self.temps += 1;
        format!("tmp{}", self.temps)
    }

    fn func(&mut self, k: usize) {
        let f = &self.p.funcs[k];
        let body = f.body.as_ref().unwrap();
        self.f = k;
        self.s.push('\n');
        if let (true, K::F(_) | K::I(_) | K::B(_)) = (f.params.is_empty(), &bare(body).k) {
            let (t, v) = (self.ty(&f.ret), self.val(bare(body)));
            let n = self.name(k);
            return self.line(&format!("static const {t} {n} = {v};"));
        }
        self.temps = 0;
        self.alias.clear();
        self.named.clear();
        self.changed.clear();
        // parameters are the shader's own copies, but a place that changes must be read when its turn comes
        let mut changed = BTreeSet::new();
        walk(body, &mut |s| match s {
            S::Set(a, _) => changed.extend(a.root()),
            S::Range(i, ..) => { changed.insert(*i); }
            S::Let(i, e) if f.locals[*i].alias == Some(true) => changed.extend(e.root()),
            _ => {}
        });
        each(body, &mut |e| if let K::Mut(a) = &e.k { changed.extend(a.root()) });
        // what a changing name lends changes with it
        walk(body, &mut |s| if let S::Let(i, e) = s {
            if f.locals[*i].alias.is_some() && e.root().is_some_and(|r| changed.contains(&r)) { changed.insert(*i); }
        });
        self.changed = changed;
        let h = self.head(k);
        self.line(&h);
        self.line("{");
        self.deep = 1;
        self.end(body);
        self.deep = 0;
        self.line("}");
    }
    /// The body of a value: its last expression is returned
    fn end(&mut self, e: &E) {
        match &e.k {
            K::Block(None, v, last) => {
                self.stmts(v);
                if let Some(e) = last { self.end(e); }
            }
            K::If(c, a, b) if e.ty != Type::Unit && clamped(e).is_none() => {
                let c = self.val(c);
                self.line(&format!("if ({c})"));
                self.body(|o| o.end(a));
                self.end(b);
            }
            _ if e.ty == Type::Unit || e.ty == Type::Never => self.run(e),
            _ => {
                let v = self.val(e);
                self.line(&format!("return {v};"));
            }
        }
    }
    fn body(&mut self, f: impl FnOnce(&mut Self)) {
        self.line("{");
        self.deep += 1;
        f(self);
        self.deep -= 1;
        self.line("}");
    }
    /// What `f` writes, apart
    fn apart<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (String, T) {
        let old = std::mem::take(&mut self.s);
        let v = f(self);
        (std::mem::replace(&mut self.s, old), v)
    }
    /// An expression whose value nobody takes
    fn run(&mut self, e: &E) {
        match &e.k {
            K::Block(None, v, last) => {
                self.stmts(v);
                if let Some(e) = last { self.run(e); }
            }
            K::Block(Some(_), ..) | K::If(..) => self.into(None, e),
            _ => {
                let v = self.val(e);
                self.line(&format!("{v};"));
            }
        }
    }
    /// Lines that give `e` to the place `to`
    fn into(&mut self, to: Option<&str>, e: &E) {
        match &e.k {
            K::Block(None, v, last) => {
                self.stmts(v);
                if let Some(e) = last { self.into(to, e); }
            }
            K::Block(Some(l), v, last) => {
                let to = to.map(String::from);
                self.around.push(('b', *l));
                let old = self.leave_to(*l, to.clone());
                let (text, ()) = self.apart(|o| o.body(|o| {
                    o.stmts(v);
                    if let Some(e) = last { o.into(to.as_deref(), e); }
                }));
                self.leaves_back(*l, old);
                self.around.pop();
                let mark = if self.named.contains(&('b', *l)) { format!("b_{l}: ") } else { String::new() };
                self.line(&format!("{mark}do"));
                self.s += &text;
                self.line("while (false);");
            }
            K::If(c, a, b) if clamped(e).is_none() => {
                let c = self.val(c);
                let empty = |t: &str| t.lines().count() == 2;
                let (yes, ()) = self.apart(|o| o.body(|o| o.into(to, a)));
                let (no, ()) = self.apart(|o| o.body(|o| o.into(to, b)));
                if empty(&yes) && !empty(&no) {
                    self.line(&format!("if (!{c})"));
                    self.s += &no;
                    return;
                }
                self.line(&format!("if ({c})"));
                self.s += &yes;
                if !empty(&no) {
                    self.line("else");
                    self.s += &no;
                }
            }
            _ if e.ty == Type::Unit || e.ty == Type::Never => self.run(e),
            _ => {
                let v = self.val(e);
                match to {
                    Some(to) => self.line(&format!("{to} = {v};")),
                    None => self.line(&format!("{v};")),
                }
            }
        }
    }
    /// Where the value of a labelled block goes
    fn leave_to(&mut self, l: usize, to: Option<String>) -> Option<String> {
        let key = usize::MAX - l;
        let old = self.alias.remove(&key);
        if let Some(t) = to { self.alias.insert(key, t); }
        old
    }
    fn leaves_back(&mut self, l: usize, old: Option<String>) {
        self.leave_to(l, old);
    }

    fn stmts(&mut self, v: &[S]) {
        for (k, s) in v.iter().enumerate() {
            if let S::Let(id, E { ty: Type::Array(_, n), k: K::Fill(..), .. }) = s {
                if written_first(&v[k + 1..], &mut BTreeSet::from([*id]), *n as usize) == Some(true) {
                    let t = self.ty(&self.p.funcs[self.f].locals[*id].ty);
                    let n = self.local(*id);
                    self.line(&format!("{t} {n};"));
                    continue;
                }
            }
            self.stmt(s);
        }
    }
    fn stmt(&mut self, s: &S) {
        match s {
            S::Let(id, e) => {
                let l = &self.p.funcs[self.f].locals[*id];
                if l.alias.is_some() && e.place() {
                    let p = self.place(e);
                    self.alias.insert(*id, p);
                    return;
                }
                let (n, t) = (self.local(*id), self.ty(&l.ty));
                match &e.k {
                    K::If(..) | K::Block(..) if !self.short(e) => {
                        self.line(&format!("{t} {n};"));
                        self.into(Some(&n), e);
                    }
                    _ => {
                        let v = self.val(e);
                        self.line(&format!("{t} {n} = {v};"));
                    }
                }
            }
            S::Set(a, e) => {
                // the value may read the place, so it is whole before the place is written
                let v = self.val(e);
                let a = self.place(a);
                self.line(&format!("{a} = {v};"));
            }
            S::Range(i, a, b, v) => {
                let (a, b, n) = (self.val(a), self.val(b), self.local(*i));
                // the end is computed once
                let b = if b.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { b } else {
                    let t = self.temp();
                    self.line(&format!("int {t} = {b};"));
                    t
                };
                if self.p.funcs[self.f].unroll.contains(i) {
                    self.line("[unroll]");
                }
                self.looped(&format!("for (int {n} = {a}; {n} < {b}; {n}++)"), None, v);
            }
            S::While(c, v) => self.looped("while (true)", (!matches!(c.k, K::B(true))).then_some(c), v),
            S::Break => self.out('w'),
            S::Continue => {
                if self.around.last().is_some_and(|x| x.0 != 'w') {
                    self.no("`continue` stands inside a |x| expression with a `return`");
                }
                self.line("continue;");
            }
            S::Return(None) => self.line("return;"),
            S::Return(Some(e)) => {
                let v = self.val(e);
                self.line(&format!("return {v};"));
            }
            S::Leave(l, e) => {
                if let Some(e) = e {
                    let to = self.alias.get(&(usize::MAX - l)).cloned();
                    self.into(to.as_deref(), e);
                }
                let at = self.around.iter().rposition(|x| *x == ('b', *l)).unwrap_or(0);
                if at + 1 == self.around.len() {
                    self.line("break;");
                } else {
                    self.named.insert(('b', *l));
                    self.line(&format!("break b_{l};"));
                }
            }
            S::Expr(e) => self.run(e),
            S::Line(_) => {}
            S::Must(..) => { self.no("it has a `must`"); }
        }
    }
    /// `break` out of the nearest loop, past the blocks left by a label (they are loops in Slang)
    fn out(&mut self, _: char) {
        let at = self.around.iter().rposition(|x| x.0 == 'w').unwrap_or(0);
        if at + 1 == self.around.len() {
            return self.line("break;");
        }
        let w = self.around[at];
        self.named.insert(w);
        self.line(&format!("break w_{};", w.1));
    }
    fn looped(&mut self, head: &str, while_: Option<&E>, v: &[S]) {
        self.temps += 1;
        let w = ('w', self.temps);
        self.around.push(w);
        let (text, ()) = self.apart(|o| o.body(|o| {
            if let Some(c) = while_ {
                let c = o.val(c);
                o.line(&format!("if (!({c}))"));
                o.line("    break;");
            }
            o.stmts(v);
        }));
        self.around.pop();
        let mark = if self.named.contains(&w) { format!("w_{}: ", w.1) } else { String::new() };
        self.line(&format!("{mark}{head}"));
        self.s += &text;
    }

    fn place(&mut self, e: &E) -> String {
        match &e.k {
            K::Local(i) => self.alias.get(i).cloned().unwrap_or_else(|| self.local(*i)),
            K::Field(a, k) => {
                let p = self.place(a);
                match &a.ty {
                    Type::Shape(i) => format!("{p}.{}", word(&self.p.shapes[*i].fields[*k].0)),
                    _ => format!("{p}.a{k}"),
                }
            }
            K::Comp(a, k) => format!("{}.{}", self.place(a), ["x", "y", "z"][*k]),
            K::CompAt(a, i, _) | K::At(a, i, _) if !matches!(a.ty, Type::List(_)) => {
                let i = self.val(i);
                format!("{}[{i}]", self.place(a))
            }
            K::Unwrap(a, _) => format!("{}.v", self.place(a)),
            _ => {
                let v = self.val(e);
                // a part of a value that is not a name
                if matches!(&e.k, K::Call(..)) { v } else { self.held(&e.ty, v) }
            }
        }
    }
    fn held(&mut self, t: &Type, v: String) -> String {
        let (t, n) = (self.ty(t), self.temp());
        self.line(&format!("{t} {n} = {v};"));
        n
    }
    /// Whether it gives the same wherever it is computed among its neighbours
    fn still(&self, e: &E) -> bool {
        let mut ok = true;
        each(e, &mut |e| match &e.k {
            K::Local(i) => ok &= !self.changed.contains(i),
            K::Call(_, v) => ok &= !v.iter().any(|a| matches!(a.k, K::Mut(_))),
            K::Mut(_) => ok = false,
            _ => {}
        });
        ok
    }
    /// Values side by side. Where a later one needs lines of its own, the earlier ones that could notice get names first
    fn many(&mut self, v: &[&E]) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for (n, e) in v.iter().enumerate() {
            let (text, x) = self.apart(|o| o.val(e));
            if !text.is_empty() {
                for k in 0..n {
                    if !plain(v[k]) && !self.still(v[k]) && !matches!(v[k].k, K::Mut(_)) {
                        let old = std::mem::take(&mut all[k]);
                        all[k] = self.held(&v[k].ty, old);
                    }
                }
                self.s += &text;
            }
            all.push(x);
        }
        all
    }
    /// An `if` cheap enough to compute both sides: no calls, no lines
    fn short(&mut self, e: &E) -> bool {
        match &e.k {
            K::If(..) if clamped(e).is_some() => true,
            K::If(_, a, b) => {
                if !matches!(e.ty, Type::F32 | Type::Int | Type::Small(_) | Type::Bool | Type::V2 | Type::V3) { return false; }
                let mut calls = false;
                for x in [a, b] {
                    each(x, &mut |e| calls |= match &e.k {
                        K::Call(_, v) => !v.is_empty(),
                        K::Math(m, _) => !matches!(m, Math::Min | Math::Max | Math::Abs | Math::F32 | Math::Int | Math::U32 | Math::I32 | Math::IntMin | Math::IntMax),
                        _ => false,
                    });
                }
                let (temps, fail) = (self.temps, self.fail.clone());
                let (text, _) = self.apart(|o| (o.val(a), o.val(b)));
                (self.temps, self.fail) = (temps, fail);
                !calls && text.is_empty()
            }
            K::Block(None, v, Some(x)) => v.iter().all(|s| matches!(s, S::Line(_))) && self.short(x),
            K::Block(..) => false,
            _ => true,
        }
    }
    /// Text used as a value. Lines it needs are written first
    fn val(&mut self, e: &E) -> String {
        match &e.k {
            K::F(x) if *x == f32::MAX => "3.402823466e+38".into(),
            K::F(x) if x.is_finite() => if *x < 0.0 { format!("({x:?})") } else { format!("{x:?}") },
            K::F(_) | K::D(_) => self.no("it has a number that is not finite, or an `f64`"),
            K::I(x) if e.ty == Type::Small(Small::U32) => format!("{x}u"),
            K::I(x) if i32::try_from(*x).is_err() => self.no(format!("{x} does not fit in 32 bits")),
            K::I(x) => if *x < 0 { format!("({x})") } else { x.to_string() },
            K::B(x) => x.to_string(),
            K::Local(_) | K::Field(..) | K::Comp(..) | K::CompAt(..) | K::Unwrap(..) => self.place(e),
            K::At(a, ..) if !matches!(a.ty, Type::List(_)) => self.place(e),
            K::Copy(a) => self.val(a),
            K::Bin(op @ (Op::And | Op::Or), a, b, _) => {
                let x = self.val(a);
                let (text, y) = self.apart(|o| { o.deep += 1; let y = o.val(b); o.deep -= 1; y });
                let sign = if *op == Op::And { "&&" } else { "||" };
                if text.is_empty() {
                    return format!("({x} {sign} {y})");
                }
                let t = self.held(&Type::Bool, x);
                self.line(&format!("if ({}{t})", if *op == Op::And { "" } else { "!" }));
                self.line("{");
                self.s += &text;
                self.line(&format!("    {t} = {y};"));
                self.line("}");
                t
            }
            K::Bin(op, a, b, _) => {
                let flat = |t: &Type| matches!(t, Type::F32 | Type::Int | Type::Small(_) | Type::Bool);
                if matches!(op, Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge) && !(flat(&a.ty) && flat(&b.ty)) {
                    return self.no("it compares values that are not numbers");
                }
                if (op, &a.ty) == (&Op::Rem, &Type::F32) {
                    let v = self.many(&[a, b]);
                    return format!("fmod({}, {})", v[0], v[1]);
                }
                let v = self.many(&[a, b]);
                let sign = match op {
                    Op::Add => "+", Op::Sub => "-", Op::Mul => "*", Op::Div => "/", Op::Rem => "%", Op::Lt => "<", Op::Le => "<=",
                    Op::Gt => ">", Op::Ge => ">=", Op::Eq => "==", Op::Ne => "!=", Op::And => "&&", Op::Or => "||",
                };
                format!("({} {sign} {})", v[0], v[1])
            }
            K::Neg(a) => format!("(-{})", self.val(a)),
            K::Not(a) => format!("(!{})", self.val(a)),
            K::Math(m, v) => self.math(*m, v),
            K::Call(k, v) if v.is_empty() && self.p.funcs[*k].body.as_ref().is_some_and(|b| matches!(bare(b).k, K::F(_) | K::I(_) | K::B(_))) => self.name(*k),
            K::Call(k, v) => {
                let a = self.many(&v.iter().collect::<Vec<_>>());
                format!("{}({})", self.name(*k), a.join(", "))
            }
            K::Mut(a) => self.place(a),
            K::Shape(v, _) | K::Tuple(v) => {
                let a = self.many(&v.iter().collect::<Vec<_>>());
                self.held(&e.ty, format!("{{ {} }}", a.join(", ")))
            }
            K::List(v) if matches!(e.ty, Type::Array(..)) => {
                let a = self.many(&v.iter().collect::<Vec<_>>());
                self.held(&e.ty, format!("{{ {} }}", a.join(", ")))
            }
            K::Fill(a, _) if matches!(e.ty, Type::Array(..)) => {
                let Type::Array(_, n) = e.ty else { unreachable!() };
                let v = self.val(a);
                let v = if plain(a) { v } else { self.held(&a.ty, v) };
                self.held(&e.ty, format!("{{ {} }}", vec![v; n].join(", ")))
            }
            K::Vec(v) => {
                let a = self.many(&v.iter().collect::<Vec<_>>());
                format!("float{}({})", v.len(), a.join(", "))
            }
            K::None => {
                let t = self.ty(&e.ty);
                format!("({t})0")
            }
            K::Some(a) => {
                let v = self.val(a);
                self.held(&e.ty, format!("{{ true, {v} }}"))
            }
            K::IsSome(a) => format!("{}.some", self.place(a)),
            K::If(..) if clamped(e).is_some() => {
                let (x, lo, hi) = clamped(e).unwrap();
                let v = self.many(&[x, lo, hi]);
                format!("clamp({}, {}, {})", v[0], v[1], v[2])
            }
            K::If(c, a, b) if self.short(e) => {
                let c = self.val(c);
                format!("({c} ? {} : {})", self.val(a), self.val(b))
            }
            K::Block(None, v, Some(x)) => {
                self.stmts(v);
                self.val(x)
            }
            K::If(..) | K::Block(..) => {
                let (t, n) = (self.ty(&e.ty), self.temp());
                self.line(&format!("{t} {n};"));
                self.into(Some(&n), e);
                n
            }
            K::Lend(..) | K::Deref(_) | K::S(_) | K::Text(..) | K::Format(..) | K::Key(..) | K::Map(..) | K::At(..) | K::Slice(..) | K::List(_) | K::Fill(..) | K::Len(_) | K::Push(..) | K::Append(..) | K::Truncate(..) | K::Reverse(_) | K::SortBy(..) | K::Data(..) => self.no("it uses a list or a string"),
            K::Rng(..) | K::Rand(_) => self.no("it uses `rng`; hand the random numbers in"),
        }
    }
    fn math(&mut self, m: Math, v: &[E]) -> String {
        if let (Math::Powi, K::I(n @ 0..=16)) = (m, &bare(v.get(1).unwrap_or(&v[0])).k) {
            return format!("kin_powi<{n}>({})", self.val(&v[0]));
        }
        if m == Math::Powi {
            return self.no("the second number of `powi` must be written there, from 0 to 16. For a computed one use `powf(x, f32(n))`");
        }
        let a = self.many(&v.iter().collect::<Vec<_>>());
        let (x, y) = (&a[0], a.get(1).map_or("", |s| s));
        let f = |n: &str| format!("{n}({})", a.join(", "));
        match m {
            Math::Sin => f("sin"),
            Math::Cos => f("cos"),
            Math::Tan => f("tan"),
            Math::Asin => f("asin"),
            Math::Acos => f("acos"),
            Math::Atan => f("atan"),
            Math::Atan2 => f("atan2"),
            Math::Exp => f("exp"),
            Math::Exp2 => f("exp2"),
            Math::Ln => f("log"),
            Math::Log2 => f("log2"),
            Math::Sqrt => f("sqrt"),
            Math::Abs | Math::IntAbs => f("abs"),
            Math::Floor => f("floor"),
            Math::Ceil => f("ceil"),
            Math::Trunc => f("trunc"),
            Math::Round => f("kin_round"),
            Math::Signum => f("kin_signum"),
            Math::Fract => format!("fmod({x}, 1.0)"),
            Math::Powf => f("kin_powf"),
            Math::Min | Math::IntMin => f("min"),
            Math::Max | Math::IntMax => f("max"),
            Math::Finite => f("isfinite"),
            Math::F32 => format!("float({x})"),
            Math::Int => format!("int({x})"),
            Math::U32 => format!("uint({x})"),
            Math::I32 => format!("int({x})"),
            Math::FromBits => format!("asfloat({x})"),
            // the bits of a number below 0 are a negative `int` here
            Math::FloatBits => format!("asint({x})"),
            // an `int` has other bits here than on the CPU
            Math::Shl if v[0].ty != Type::Int => format!("({x} << ({y} & 31))"),
            Math::Shr if v[0].ty == Type::Small(Small::I32) => format!("int(uint({x}) >> ({y} & 31))"),
            Math::Shr if v[0].ty != Type::Int => format!("({x} >> ({y} & 31))"),
            Math::ReverseBits if v[0].ty != Type::Int => f("reversebits"),
            Math::BitAnd => format!("({x} & {y})"),
            Math::BitOr => format!("({x} | {y})"),
            Math::BitXor => format!("({x} ^ {y})"),
            _ => self.no(format!("`{}` is not there yet", format!("{m:?}").to_lowercase())),
        }
    }
}
