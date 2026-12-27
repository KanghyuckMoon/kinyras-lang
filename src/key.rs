//! Code keys: a number that tells whether the code computing a value is unchanged. Moving lines or renaming locals does not change it.
//!
//! A step (`steps`) is a value whose answer is kept in the store. Its key covers its own body and the bodies of every value it calls that is not a step.
//! A call to another step adds only that step's name: if its code changes but its answer does not, the caller is unchanged.
use crate::check::Program;
use crate::tir::{E, From, K, S, Small, Type};
use std::collections::{BTreeMap, HashMap};
use serde_json::Value as J;
use xxhash_rust::xxh3::{xxh3_64, xxh3_128};

pub struct Keys {
    /// Whether the value keeps its answer in the store
    pub step: Vec<bool>,
    /// The name, parameter types and result type. Links calls recorded by another version to today's values
    pub id: Vec<u128>,
    /// The code key. For a value that is not a step, its share in the callers' keys
    pub code: Vec<u128>,
    pub forms: Forms,
    /// For each parameter, the fields that are really read
    pub uses: Vec<Vec<Use>>,
}

/// Visits every call and tells whether it is inside a loop
fn calls(e: &E, hot: bool, f: &mut impl FnMut(usize, bool)) {
    fn st(s: &S, hot: bool, f: &mut impl FnMut(usize, bool)) {
        match s {
            S::Range(_, a, b, v) => {
                calls(a, hot, f);
                calls(b, hot, f);
                v.iter().for_each(|s| st(s, true, f));
            }
            S::While(a, v) => {
                calls(a, true, f);
                v.iter().for_each(|s| st(s, true, f));
            }
            S::Let(_, e) | S::Expr(e) => calls(e, hot, f),
            S::Set(a, b) => {
                calls(a, hot, f);
                calls(b, hot, f);
            }
            S::Return(e) | S::Leave(_, e) => e.iter().for_each(|e| calls(e, hot, f)),
            // the values shown on failure were already called in the condition
            S::Must(e, ..) => calls(e, hot, f),
            S::Break | S::Continue | S::Line(_) => {}
        }
    }
    match &e.k {
        K::Block(_, v, l) => {
            v.iter().for_each(|s| st(s, hot, f));
            l.iter().for_each(|e| calls(e, hot, f));
        }
        k => {
            if let K::Call(k, _) = k {
                f(*k, hot);
            }
            parts(e, &mut |x| calls(x, hot, f));
        }
    }
}
/// The expressions directly below (not those inside lines)
pub fn parts<'a>(e: &'a E, f: &mut impl FnMut(&'a E)) {
    match &e.k {
        K::F(_) | K::D(_) | K::I(_) | K::B(_) | K::S(_) | K::Local(_) | K::None | K::Block(..) => {}
        K::Field(a, _) | K::Comp(a, _) | K::Neg(a) | K::Not(a) | K::Mut(a) | K::Some(a) | K::IsSome(a) | K::Unwrap(a, _) | K::Len(a) | K::Reverse(a) | K::Copy(a) | K::Rand(a) | K::Lend(a, _) | K::Deref(a) | K::Share(a) => f(a),
        K::CompAt(a, b, _) | K::At(a, b, _) | K::Key(a, b, _) | K::Bin(_, a, b, _) | K::Fill(a, b) | K::Push(a, b) | K::Append(a, b) | K::Truncate(a, b) | K::SortBy(a, b) | K::Rng(a, b) => {
            f(a);
            f(b);
        }
        K::Slice(a, i, j, _) => {
            f(a);
            i.iter().chain(j).for_each(|e| f(e));
        }
        K::Math(_, v) | K::Call(_, v) | K::Shape(v, _) | K::Tuple(v) | K::Vec(v) | K::List(v) | K::Data(_, v) | K::Text(_, v) | K::Format(_, v) | K::Map(_, v) => v.iter().for_each(f),
        K::If(a, b, c) => {
            f(a);
            f(b);
            f(c);
        }
    }
}

/// Picks the values to keep in the store: those that loop inside and are never called inside a loop.
/// Values without parameters and checks are all kept. The choice only affects speed, never answers.
fn steps(p: &Program) -> Vec<bool> {
    let n = p.funcs.len();
    let mut out: Vec<Vec<(usize, bool)>> = vec![Vec::new(); n];
    let mut loops = vec![false; n];
    for (k, f) in p.funcs.iter().enumerate() {
        if let Some(b) = &f.body {
            calls(b, false, &mut |c, hot| out[k].push((c, hot)));
            crate::check::walk(b, &mut |s| loops[k] |= matches!(s, S::Range(..) | S::While(..)));
        }
    }
    let none = |k: usize| p.funcs[k].params.is_empty();
    let mut hot = vec![false; n];
    // spread to the callers. A value without parameters is computed only once, so it stops there
    let mut more = true;
    while more {
        more = false;
        for k in 0..n {
            for &(c, h) in &out[k] {
                if (h || hot[k]) && !hot[c] && !none(c) {
                    hot[c] = true;
                    more = true;
                }
                if loops[c] && !loops[k] {
                    loops[k] = true;
                    more = true;
                }
            }
        }
    }
    (0..n).map(|k| !p.funcs[k].act && (none(k) || p.funcs[k].body.is_some() && (p.funcs[k].kept || loops[k] && !hot[k]))).collect()
}

/// The fields read from the parameters, including those read by the values called
#[derive(Clone, Debug, PartialEq)]
pub enum Use {
    All,
    Some(BTreeMap<usize, Use>),
}
impl Use {
    fn none() -> Use {
        Use::Some(BTreeMap::new())
    }
    /// Reads `what` at the end of this path
    fn add(&mut self, path: &[usize], what: &Use) {
        let Use::Some(m) = self else { return };
        match (path, what) {
            ([k, rest @ ..], _) => m.entry(*k).or_insert_with(Use::none).add(rest, what),
            ([], Use::All) => *self = Use::All,
            ([], Use::Some(v)) => v.iter().for_each(|(k, u)| m.entry(*k).or_insert_with(Use::none).add(&[], u)),
        }
    }
}
/// Names that refer to a parameter, or to a path inside it
type Alias = HashMap<usize, (usize, Vec<usize>)>;
/// For each value and each parameter, the fields that are read
pub fn uses(p: &Program) -> Vec<Vec<Use>> {
    struct G<'a> {
        p: &'a Program,
        got: Vec<Option<Vec<Use>>>,
        busy: Vec<bool>,
    }
    impl G<'_> {
        fn of(&mut self, k: usize) -> Vec<Use> {
            let f = &self.p.funcs[k];
            if let Some(u) = &self.got[k] {
                return u.clone();
            }
            // an outside value reads everything. A value that calls itself is treated the same way
            if self.busy[k] || f.body.is_none() {
                return vec![Use::All; f.params.len()];
            }
            self.busy[k] = true;
            // something that can be changed is also a result
            let mut u: Vec<Use> = f.params.iter().map(|x| if x.1 { Use::All } else { Use::none() }).collect();
            let mut names: Alias = f.params.iter().enumerate().map(|(i, x)| (x.0, (i, Vec::new()))).collect();
            self.e(f.body.as_ref().unwrap(), k, &mut names, &mut u);
            self.busy[k] = false;
            self.got[k] = Some(u.clone());
            u
        }
        fn path(e: &E, names: &Alias) -> Option<(usize, Vec<usize>)> {
            match &e.k {
                K::Local(i) => names.get(i).cloned(),
                K::Field(a, k) if matches!(a.ty, Type::Shape(_)) => {
                    let mut p = Self::path(a, names)?;
                    p.1.push(*k);
                    Some(p)
                }
                _ => None,
            }
        }
        fn e(&mut self, e: &E, k: usize, names: &mut Alias, u: &mut Vec<Use>) {
            if let Some((i, path)) = Self::path(e, names) {
                return u[i].add(&path, &Use::All);
            }
            match &e.k {
                K::Call(c, v) => {
                    let inner = self.of(*c);
                    for (a, w) in v.iter().zip(&inner) {
                        match Self::path(a, names) {
                            Some((i, path)) => u[i].add(&path, w),
                            None => self.e(a, k, names, u),
                        }
                    }
                }
                K::Block(_, v, last) => {
                    v.iter().for_each(|s| self.s(s, k, names, u));
                    last.iter().for_each(|e| self.e(e, k, names, u));
                }
                _ => parts(e, &mut |x| self.e(x, k, names, u)),
            }
        }
        fn s(&mut self, s: &S, k: usize, names: &mut Alias, u: &mut Vec<Use>) {
            match s {
                S::Let(i, e) => {
                    // another name that cannot be changed is the same path
                    if let (Some(p), Some(false)) = (Self::path(e, names), self.p.funcs[k].locals[*i].alias) {
                        names.insert(*i, p);
                    } else {
                        self.e(e, k, names, u);
                    }
                }
                S::Expr(e) => self.e(e, k, names, u),
                S::Set(a, b) => {
                    self.e(a, k, names, u);
                    self.e(b, k, names, u);
                }
                S::Range(_, a, b, v) => {
                    self.e(a, k, names, u);
                    self.e(b, k, names, u);
                    v.iter().for_each(|s| self.s(s, k, names, u));
                }
                S::While(a, v) => {
                    self.e(a, k, names, u);
                    v.iter().for_each(|s| self.s(s, k, names, u));
                }
                S::Return(e) | S::Leave(_, e) => e.iter().for_each(|e| self.e(e, k, names, u)),
                // values to show are only used in failure messages. Failures are not kept in the store
                S::Must(e, ..) => self.e(e, k, names, u),
                S::Break | S::Continue | S::Line(_) => {}
            }
        }
    }
    let n = p.funcs.len();
    let mut g = G { p, got: vec![None; n], busy: vec![false; n] };
    (0..n).map(|k| g.of(k)).collect()
}

struct W<'a> {
    o: Vec<u8>,
    f: &'a Forms,
}
impl W<'_> {
    fn n(&mut self, x: usize) {
        self.o.extend((x as u64).to_le_bytes());
    }
    fn s(&mut self, x: &str) {
        self.n(x.len());
        self.o.extend(x.as_bytes());
    }
    fn ty(&mut self, t: &Type) {
        ty(t, &self.f.shape, &mut self.o);
    }
    fn each(&mut self, tag: u8, v: &[E], k: &mut dyn FnMut(&mut Self, usize)) {
        self.o.push(tag);
        self.n(v.len());
        v.iter().for_each(|e| self.e(e, k));
    }
    fn maybe(&mut self, e: Option<&E>, k: &mut dyn FnMut(&mut Self, usize)) {
        self.o.push(u8::from(e.is_some()));
        if let Some(e) = e {
            self.e(e, k);
        }
    }
    fn many(&mut self, tag: u8, v: &[&E], k: &mut dyn FnMut(&mut Self, usize)) {
        self.o.push(tag);
        v.iter().for_each(|e| self.e(e, k));
    }
    /// Fields copied from the base and fields left at their default are not written: the code does the same as before it knew of that field
    fn shape(&mut self, t: &Type, v: &[E], how: &[From], k: &mut dyn FnMut(&mut Self, usize)) {
        let Type::Shape(s) = *t else { unreachable!() };
        self.o.push(18);
        let mut base = false;
        for (i, (e, h)) in v.iter().zip(how).enumerate() {
            match h {
                From::Default if self.f.default[s][i].is_some() => {}
                From::Base => {
                    let mut b = e;
                    while let K::Copy(x) = &b.k {
                        b = x;
                    }
                    let K::Field(b, _) = &b.k else { unreachable!("a field of the base: {:?}", b.k) };
                    if !base {
                        self.o.push(2);
                        self.e(b, k);
                    }
                    base = true;
                }
                _ => {
                    self.o.push(1);
                    self.o.extend(self.f.field[s][i].to_le_bytes());
                    self.e(e, k);
                }
            }
        }
        self.o.push(0);
    }
    /// Writes everything except places (`Pos`). The rest is not lumped together, so that adding a new expression stops the build here
    fn e(&mut self, e: &E, k: &mut dyn FnMut(&mut Self, usize)) {
        self.ty(&e.ty);
        match &e.k {
            K::F(x) => { self.o.push(1); self.o.extend(x.to_bits().to_le_bytes()); }
            K::D(x) => { self.o.push(2); self.o.extend(x.to_bits().to_le_bytes()); }
            K::I(x) => { self.o.push(3); self.o.extend(x.to_le_bytes()); }
            K::B(x) => { self.o.push(4); self.o.push(u8::from(*x)); }
            K::S(x) => { self.o.push(5); self.s(x); }
            K::Local(i) => { self.o.push(6); self.n(*i); }
            K::Field(a, i) => {
                self.many(7, &[a], k);
                match a.ty {
                    Type::Shape(s) => self.o.extend(self.f.field[s][*i].to_le_bytes()),
                    _ => self.n(*i),
                }
            }
            K::Comp(a, i) => { self.many(8, &[a], k); self.n(*i); }
            K::CompAt(a, b, _) => self.many(9, &[a, b], k),
            K::At(a, b, _) => self.many(10, &[a, b], k),
            K::Slice(a, i, j, _) => { self.many(11, &[a], k); self.maybe(i.as_deref(), k); self.maybe(j.as_deref(), k); }
            K::Bin(op, a, b, _) => {
                self.o.push(12);
                self.o.push(*op as u8);
                self.e(a, k);
                self.e(b, k);
                // equality also looks at fields that were not written
                ty(&a.ty, &self.f.full, &mut self.o);
            }
            K::Neg(a) => self.many(13, &[a], k),
            K::Not(a) => self.many(14, &[a], k),
            K::Math(m, v) => { self.o.push(*m as u8); self.each(15, v, k); }
            K::Call(c, v) => { self.each(16, v, k); k(self, *c); }
            K::Mut(a) => self.many(17, &[a], k),
            K::Shape(v, how) => self.shape(&e.ty, v, how, k),
            K::Tuple(v) => self.each(19, v, k),
            K::Vec(v) => self.each(20, v, k),
            K::List(v) => self.each(21, v, k),
            K::Fill(a, b) => self.many(22, &[a, b], k),
            K::None => self.o.push(23),
            K::Some(a) => self.many(24, &[a], k),
            K::IsSome(a) => self.many(25, &[a], k),
            K::Unwrap(a, _) => self.many(26, &[a], k),
            K::If(a, b, c) => self.many(27, &[a, b, c], k),
            K::Block(l, v, last) => {
                self.o.push(28);
                self.n(l.map_or(0, |l| l + 1));
                self.stmts(v, k);
                self.maybe(last.as_deref(), k);
            }
            K::Len(a) => self.many(29, &[a], k),
            K::Push(a, b) => self.many(30, &[a, b], k),
            K::Append(a, b) => self.many(31, &[a, b], k),
            K::Truncate(a, b) => self.many(32, &[a, b], k),
            K::Reverse(a) => self.many(33, &[a], k),
            K::SortBy(a, b) => self.many(34, &[a, b], k),
            K::Copy(a) => self.many(35, &[a], k),
            K::Rng(a, b) => self.many(36, &[a, b], k),
            K::Rand(a) => self.many(37, &[a], k),
            // by name: the numbers change when a new one is added
            K::Text(n, v) => { self.o.extend(crate::text::OPS[*n].name.as_bytes()); self.each(39, v, k); }
            K::Format(s, v) => {
                self.o.extend(s.as_bytes());
                self.each(40, v, k);
                v.iter().for_each(|a| ty(&a.ty, &self.f.full, &mut self.o));
            }
            K::Key(a, b, _) => self.many(41, &[a, b], k),
            K::Map(m, v) => { self.o.push(*m as u8); self.each(42, v, k); }
            K::Lend(a, _) => self.many(43, &[a], k),
            K::Deref(a) => self.many(44, &[a], k),
            K::Share(a) => self.many(45, &[a], k),
            K::Data(d, v) => {
                self.o.push(*d as u8);
                self.each(38, v, k);
                // files hold every field, under the names of `as data`
                ty(&e.ty, &self.f.full, &mut self.o);
                ty(&v[0].ty, &self.f.full, &mut self.o);
            }
        }
    }
    fn stmts(&mut self, v: &[S], k: &mut dyn FnMut(&mut Self, usize)) {
        self.n(v.len());
        for s in v {
            match s {
                S::Let(i, e) => { self.many(1, &[e], k); self.n(*i); }
                S::Set(a, b) => self.many(2, &[a, b], k),
                S::Range(i, a, b, v) => { self.many(3, &[a, b], k); self.n(*i); self.stmts(v, k); }
                S::While(a, v) => { self.many(4, &[a], k); self.stmts(v, k); }
                S::Break => self.o.push(5),
                S::Continue => self.o.push(6),
                S::Line(_) => {}
                S::Return(e) => { self.o.push(7); self.maybe(e.as_ref(), k); }
                S::Leave(l, e) => { self.o.push(8); self.n(*l); self.maybe(e.as_ref(), k); }
                S::Expr(e) => self.many(9, &[e], k),
                // the values and words shown on failure do not affect a passing answer. Failures are not kept in the store
                S::Must(e, ..) => self.many(10, &[e], k),
            }
        }
    }
}

/// Writes a type. A shape is written as a number made from its name and fields, not its index
fn ty(t: &Type, shapes: &[u128], o: &mut Vec<u8>) {
    match t {
        Type::Arc(t) => { o.push(b'^'); ty(t, shapes, o); }
        Type::Ref(t) => { o.push(b'&'); ty(t, shapes, o); }
        Type::Unit => o.push(b'u'),
        Type::Never => o.push(b'n'),
        Type::Bool => o.push(b'b'),
        Type::Int => o.push(b'i'),
        Type::Small(s) => o.push(match s { Small::U8 => b'B', Small::U16 => b'H', Small::U32 => b'U', Small::I32 => b'I' }),
        Type::F32 => o.push(b'f'),
        Type::F64 => o.push(b'd'),
        Type::V2 => o.push(b'2'),
        Type::V3 => o.push(b'3'),
        Type::Str => o.push(b's'),
        Type::List(t) => { o.push(b'['); ty(t, shapes, o); }
        Type::Array(t, n) => { o.push(b'a'); o.extend((*n as u64).to_le_bytes()); ty(t, shapes, o); }
        Type::Opt(t) => { o.push(b'?'); ty(t, shapes, o); }
        Type::Map(k, v) => { o.push(b'm'); ty(k, shapes, o); ty(v, shapes, o); }
        Type::Tuple(v) => { o.push(b'('); v.iter().for_each(|t| ty(t, shapes, o)); o.push(b')'); }
        Type::Shape(i) => { o.push(b'{'); o.extend(shapes[*i].to_le_bytes()); }
    }
}
/// A number for each shape. Fields with a default do not go into `shape`: if a new field stays at its default and
/// the code does not read it, nothing has changed. `field` goes into code that reads the field and into text that holds another value.
pub struct Forms {
    pub shape: Vec<u128>,
    /// The number with every field and default in it
    pub full: Vec<u128>,
    /// Field name, type, default
    pub field: Vec<Vec<u64>>,
    /// The default, only when it is a literal
    pub default: Vec<Vec<Option<J>>>,
}
/// Repeating as deep as the shapes are nested settles everything. A shape that holds a list of itself never ends, so it is cut at 64
fn settle(p: &Program, one: impl Fn(usize, &[u128]) -> Vec<u8>) -> Vec<u128> {
    let mut h = vec![0; p.shapes.len()];
    for _ in 0..64 {
        let new: Vec<u128> = (0..h.len()).map(|i| xxh3_128(&one(i, &h))).collect();
        if new == h {
            break;
        }
        h = new;
    }
    h
}
fn forms(p: &Program) -> Forms {
    let default: Vec<Vec<Option<J>>> = p.shapes.iter().map(|s| s.defaults.iter().map(|d| crate::data::plain(d.as_ref()?, s)).collect()).collect();
    let field = |i: usize, k: usize, h: &[u128]| {
        let (n, t) = &p.shapes[i].fields[k];
        let mut o = n.clone().into_bytes();
        o.push(0);
        ty(t, h, &mut o);
        if let Some(d) = &default[i][k] {
            o.push(1);
            o.extend(d.to_string().into_bytes());
        }
        o
    };
    let of = |all: bool| {
        let default = &default;
        settle(p, move |i, h| {
            let mut o = p.shapes[i].name.clone().into_bytes();
            if let (true, Some(f)) = (all, &p.shapes[i].form) {
                o.extend(format!("{f:?}").into_bytes());
            }
            for (k, d) in default[i].iter().enumerate() {
                if all || d.is_none() {
                    o.push(0);
                    o.extend(field(i, k, h));
                }
            }
            o
        })
    };
    let (shape, full) = (of(false), of(true));
    let ids = (0..p.shapes.len()).map(|i| (0..p.shapes[i].fields.len()).map(|k| xxh3_64(&field(i, k, &shape))).collect()).collect();
    Forms { shape, full, field: ids, default }
}

/// The key of the name and types of every value
fn ids(p: &Program, forms: &Forms) -> Vec<u128> {
    let names: HashMap<usize, &String> = p.index.iter().map(|(n, k)| (*k, n)).collect();
    p.funcs.iter().enumerate().map(|(k, f)| {
        // `x.truth` and `x` share a function name, so the lookup name is written. A check may have the same name as a value
        // an outside value sees the whole shape
        let shapes = if f.body.is_none() { &forms.full } else { &forms.shape };
        let mut o = names.get(&k).map_or(format!("check {}", f.name), |n| n.to_string()).into_bytes();
        o.push(0);
        for (l, m) in &f.params {
            o.push(u8::from(*m));
            ty(&f.locals[*l].ty, shapes, &mut o);
        }
        o.push(b'>');
        ty(&f.ret, shapes, &mut o);
        xxh3_128(&o)
    }).collect()
}
/// The key of the body of every value alone, and the values it calls
fn bodies(p: &Program, forms: &Forms, id: &[u128]) -> (Vec<u128>, Vec<Vec<usize>>) {
    let mut calls = Vec::new();
    let own: Vec<u128> = p.funcs.iter().enumerate().map(|(k, f)| {
        let mut w = W { o: Vec::with_capacity(4096), f: forms };
        w.o.extend(id[k].to_le_bytes());
        for l in &f.locals {
            w.ty(&l.ty);
            w.o.push(l.alias.map_or(0, |m| 1 + u8::from(m)));
        }
        f.params.iter().for_each(|x| w.n(x.0));
        let mut seen = Vec::new();
        if let Some(b) = &f.body {
            w.e(b, &mut |w, c| {
                w.o.extend(id[c].to_le_bytes());
                if !seen.contains(&c) {
                    seen.push(c);
                }
            });
        }
        calls.push(seen);
        xxh3_128(&w.o)
    }).collect();
    (own, calls)
}

/// For every value a key of its code and of all code it calls, steps too: equal keys give equal answers to equal arguments.
/// For a program that keeps answers itself while its sources change (`plug`).
pub fn whole(p: &Program) -> Vec<u128> {
    let forms = forms(p);
    let (own, calls) = bodies(p, &forms, &ids(p, &forms));
    (0..own.len()).map(|k| {
        let (mut got, mut todo) = (vec![k], vec![k]);
        while let Some(c) = todo.pop() {
            for &c in &calls[c] {
                if !got.contains(&c) {
                    got.push(c);
                    todo.push(c);
                }
            }
        }
        let mut all: Vec<u128> = got[1..].iter().map(|c| own[*c]).collect();
        all.sort_unstable();
        all.insert(0, own[k]);
        xxh3_128(&all.iter().flat_map(|h| h.to_le_bytes()).collect::<Vec<u8>>())
    }).collect()
}

/// `version` is the version of the outside values and of this executable. When it changes, everything is computed again
pub fn keys(p: &Program, version: u128) -> Keys {
    let forms = forms(p);
    let id = ids(p, &forms);
    let (own, calls) = bodies(p, &forms, &id);
    let reach = |k: usize, through: &dyn Fn(usize) -> bool| {
        let (mut got, mut todo) = (Vec::new(), calls[k].clone());
        while let Some(c) = todo.pop() {
            if through(c) && !got.contains(&c) {
                got.push(c);
                todo.extend(&calls[c]);
            }
        }
        got
    };
    let mut step = steps(p);
    for k in 0..step.len() {
        // a value that calls itself would wait for itself, so it is not kept
        step[k] = step[k] && (p.funcs[k].params.is_empty() || !reach(k, &|_| true).contains(&k));
    }
    let code = (0..own.len()).map(|k| {
        let mut o = version.to_le_bytes().to_vec();
        o.extend(own[k].to_le_bytes());
        let mut rest: Vec<u128> = reach(k, &|c| !step[c]).into_iter().map(|c| own[c]).collect();
        rest.sort_unstable();
        rest.iter().for_each(|h| o.extend(h.to_le_bytes()));
        xxh3_128(&o)
    }).collect();
    let uses = uses(p);
    Keys { step, id, code, forms, uses }
}
