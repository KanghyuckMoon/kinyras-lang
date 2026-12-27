//! Makes sure that a `&T` never outlives what it leads to, and that this does not change while the `&T` is used. Machine code relies
//! on it (`tir::erase`), and exported Rust passes the same check of rustc.
//!
//! Every name has the set of names that it borrows from. Only names count, not their parts: a name that borrows from one item of a list
//! holds the whole list. A name that is not used any more holds nothing.
use crate::Fail;
use crate::syntax::Pos;
use crate::tir::*;
use std::collections::{BTreeMap, HashMap, HashSet};

/// What an answer can borrow from a parameter: the parameter itself, and what the parameter borrows
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Flow {
    pub own: bool,
    pub within: bool,
}

/// The names that something borrows from, and where that was written
type Loans = BTreeMap<Id, Pos>;
/// A value that is thrown away at the end of its line
const TEMP: Id = usize::MAX;
/// What parameter `i` borrows, seen from inside
fn inner(i: Id) -> Id {
    usize::MAX / 2 + i
}

pub fn check(funcs: &[Func], shapes: &[Shape]) -> Result<Vec<Vec<Flow>>, Vec<Fail>> {
    let mut flows: Vec<Vec<Flow>> = funcs.iter().map(|f| vec![Flow { own: f.body.is_none(), within: f.body.is_none() }; f.params.len()]).collect();
    let holds = |t: &Type| t.borrows(shapes);
    let all: Vec<usize> = (0..funcs.len()).filter(|k| {
        let f = &funcs[*k];
        let mut any = f.locals.iter().any(|l| holds(&l.ty)) || holds(&f.ret);
        f.body.iter().for_each(|b| crate::check::each(b, &mut |e| any |= matches!(e.k, K::Lend(..))));
        any && f.body.is_some()
    }).collect();
    let mut bad = Vec::new();
    let std = funcs.iter().find(|f| f.name == "json_null").map(|f| f.pos.file);
    // until no answer borrows more: values can call each other
    loop {
        let mut same = true;
        bad.clear();
        for k in &all {
            let f = &funcs[*k];
            let mut w = Walk { f, shapes, flows: &flows, within: HashMap::new(), under: HashMap::new(), got: HashMap::new(), last: HashMap::new(), now: 0, dry: true, made: Vec::new(), left: HashMap::new(), gives: Loans::new(), bad: Vec::new(), told: HashSet::new(), std, here: f.pos };
            for (i, _) in &f.params {
                w.within.insert(*i, if holds(&f.locals[*i].ty) { [(inner(*i), f.pos)].into() } else { Loans::new() });
            }
            let body = f.body.as_ref().unwrap();
            let start = w.within.clone();
            w.ex(body);
            (w.now, w.dry, w.within) = (0, false, start);
            let mut out = w.ex(body);
            w.out(&out);
            out.append(&mut w.gives);
            for (i, changes) in &f.params {
                if *changes {
                    out.extend(w.within[i].iter().filter(|x| *x.0 != inner(*i)).map(|x| (*x.0, *x.1)));
                }
            }
            let new: Vec<Flow> = f.params.iter().enumerate().map(|(n, (i, _))| Flow { own: flows[*k][n].own || out.contains_key(i), within: flows[*k][n].within || out.contains_key(&inner(*i)) }).collect();
            bad.append(&mut w.bad);
            same &= new == flows[*k];
            flows[*k] = new;
        }
        if same {
            break;
        }
    }
    if bad.is_empty() { Ok(flows) } else { Err(bad) }
}

struct Walk<'a> {
    f: &'a Func,
    shapes: &'a [Shape],
    flows: &'a [Vec<Flow>],
    /// What the value of a name borrows from
    within: HashMap<Id, Loans>,
    /// The names behind a name that only stands for a place
    under: HashMap<Id, Loans>,
    /// What each expression borrows from, by its address
    got: HashMap<*const E, Loans>,
    /// When each name is used for the last time. Found by the first walk, which reports nothing
    last: HashMap<Id, usize>,
    now: usize,
    dry: bool,
    /// The names made so far
    made: Vec<Id>,
    /// What is carried out of a block by its label
    left: HashMap<usize, Loans>,
    gives: Loans,
    bad: Vec<Fail>,
    told: HashSet<(u16, u32)>,
    /// The file that is always there. A mistake is told where a program uses it
    std: Option<u16>,
    here: Pos,
}

impl<'a> Walk<'a> {
    fn fail(&mut self, pos: Pos, what: String, why: &str, fix: String) {
        let pos = if Some(pos.file) == self.std || pos == Pos::default() { self.here } else { pos };
        if !self.dry && self.told.insert((pos.file, pos.at)) {
            self.bad.push(Fail::new(pos, "K056", what, why, fix));
        }
    }
    fn name(&self, i: Id) -> String {
        self.f.locals[i].name.clone()
    }
    /// The names that a place is a part of
    fn at(&self, e: &E) -> Loans {
        match &e.k {
            K::Local(i) => self.under.get(i).cloned().unwrap_or_else(|| [(*i, Pos::default())].into()),
            K::Field(a, _) | K::Comp(a, _) | K::At(a, ..) | K::CompAt(a, ..) | K::Unwrap(a, _) | K::Key(a, ..) | K::Slice(a, ..) => self.at(a),
            K::Deref(a) if matches!(a.ty, Type::Arc(_)) => self.at(a),
            K::Deref(a) => self.got.get(&std::ptr::from_ref(&**a)).cloned().unwrap_or_default(),
            // text written in the program, and values computed once, stay
            K::S(_) => Loans::new(),
            K::Call(_, v) if v.is_empty() => Loans::new(),
            K::Text(n, v) if crate::text::OPS[*n].part => v.iter().filter(|a| a.ty == Type::Str).flat_map(|a| self.at(a)).collect(),
            _ => [(TEMP, Pos::default())].into(),
        }
    }
    fn inside(&self, i: Id) -> Loans {
        self.under.get(&i).map_or_else(|| self.within.get(&i).cloned().unwrap_or_default(), |u| u.keys().filter_map(|k| self.within.get(k)).flatten().map(|x| (*x.0, *x.1)).collect())
    }
    /// Something that ends up in a name or an answer
    fn keep(&mut self, v: &Loans) {
        if let Some(pos) = v.get(&TEMP) {
            self.fail(*pos, "this borrows from a value that nothing holds".into(), "it is gone at the end of the line", "give the value a name first: let x = ..;".into());
        }
    }
    /// Something that leaves the value
    fn out(&mut self, v: &Loans) {
        self.keep(v);
        for (i, pos) in v.iter().filter(|x| *x.0 < self.f.locals.len()) {
            let n = self.name(*i);
            match self.f.params.iter().find(|p| p.0 == *i) {
                None => self.fail(*pos, format!("the answer borrows from `{n}`, which ends here"), "a `&T` only leads to something that lies elsewhere", "give the value itself: clone(x), and a type without &. If it was looked up, `&get(..)` leads to the value where `get(..)` copies it".into()),
                Some((_, true)) => self.fail(*pos, format!("the answer borrows from `{n}`, which this value changes"), "the caller could not change it any more", "give a copy: clone(x)".into()),
                _ => {}
            }
        }
    }
    /// `names` are gone. Nothing that is used later may borrow from them
    fn end(&mut self, names: &[Id], v: &Loans) {
        let mut lost: Vec<(Id, Pos)> = v.iter().filter(|x| names.contains(x.0)).map(|x| (*x.0, *x.1)).collect();
        for (h, w) in &self.within {
            if !names.contains(h) && self.last.get(h).is_some_and(|t| *t > self.now) {
                lost.extend(w.iter().filter(|x| names.contains(x.0)).map(|x| (*x.0, *x.1)));
            }
        }
        for (i, pos) in lost {
            let n = self.name(i);
            self.fail(pos, format!("`{n}` ends before what borrows from it"), "it is made inside this block", format!("make `{n}` before the block, or copy: clone(x)"));
        }
    }
    /// Something in `to` changes
    fn change(&mut self, to: &Loans) {
        let hit = self.within.iter().filter(|(h, _)| self.last.get(h).is_some_and(|t| *t > self.now)).find_map(|(h, w)| w.iter().find(|x| to.contains_key(x.0)).map(|x| (*h, *x.0, *x.1)));
        if let Some((h, i, pos)) = hit {
            let (h, i) = (self.name(h), self.name(i));
            self.fail(pos, format!("`{i}` changes while `{h}` still borrows from it"), "what was borrowed may be gone after the change", format!("use `{h}` before the change, or copy: clone(x)"));
        }
    }
    /// One line changes something and borrows from it
    fn clash(&mut self, to: &Loans, v: &Loans) {
        if let Some((i, pos)) = v.iter().find(|x| to.contains_key(x.0)) {
            let n = self.name(*i);
            self.fail(*pos, format!("this borrows from `{n}`, which the same line changes"), "what was borrowed may be gone after the change", "copy it first: let y = clone(x);".into());
        }
    }
    fn put(&mut self, to: &Loans, v: &Loans) {
        self.keep(v);
        self.clash(to, v);
        for i in to.keys().filter(|i| **i < self.f.locals.len()) {
            self.within.entry(*i).or_default().extend(v.iter().map(|x| (*x.0, *x.1)));
        }
    }
    /// Everything that happens in `e`, in order, and what its value borrows from
    fn ex(&mut self, e: &'a E) -> Loans {
        self.now += 1;
        if let K::Lend(_, p) | K::At(_, _, p) | K::Key(_, _, p) | K::Slice(_, _, _, p) | K::Bin(_, _, _, p) | K::Unwrap(_, p) = &e.k {
            if Some(p.file) != self.std && p.file != u16::MAX { self.here = *p; }
        }
        let all = |w: &mut Self, v: &mut dyn Iterator<Item = &'a E>| {
            let mut o = Loans::new();
            v.for_each(|e| o.append(&mut w.ex(e)));
            o
        };
        let v = match &e.k {
            K::Local(i) => {
                if self.dry {
                    self.last.insert(*i, self.now);
                    self.under.get(i).into_iter().flat_map(|u| u.keys()).for_each(|k| { self.last.insert(*k, self.now); });
                }
                self.inside(*i)
            }
            K::Lend(a, pos) => {
                let mut v = self.ex(a);
                if *pos == crate::check::NOWHERE { return v; }
                v.extend(self.at(a).into_keys().map(|k| (k, *pos)));
                v
            }
            K::Call(k, args) => {
                let got: Vec<Loans> = args.iter().map(|a| if let K::Mut(p) = &a.k { self.ex(p) } else { self.ex(a) }).collect();
                let mut out = Loans::new();
                for ((a, v), f) in args.iter().zip(&got).zip(&self.flows[*k]) {
                    if f.within { out.extend(v.iter().map(|x| (*x.0, *x.1))); }
                    if f.own && !matches!(a.k, K::Mut(_)) && !a.ty.flat() { out.append(&mut self.at(a)); }
                }
                // `at` knows no place in the text: the call's own is good enough
                let pos = self.here;
                out.values_mut().filter(|p| **p == Pos::default()).for_each(|p| *p = pos);
                for a in args {
                    if let K::Mut(p) = &a.k {
                        let to = self.at(p);
                        self.change(&to);
                        for (b, v) in args.iter().zip(&got) {
                            if !std::ptr::eq(a, b) { self.clash(&to, v); }
                        }
                        if p.ty.borrows(self.shapes) { self.put(&to, &out); }
                    }
                }
                out
            }
            K::If(c, a, b) => {
                self.ex(c);
                let mut v = self.ex(a);
                v.append(&mut self.ex(b));
                v
            }
            K::Block(l, lines, last) => {
                let made = self.made.len();
                lines.iter().for_each(|s| self.st(s));
                let mut v = last.as_ref().map_or(Loans::new(), |e| self.ex(e));
                if let Some(x) = l.and_then(|l| self.left.remove(&l)) { v.extend(x); }
                if !v.is_empty() { self.keep(&v); }
                let gone = self.made.split_off(made);
                self.end(&gone, &v);
                v
            }
            K::Push(a, x) | K::Append(a, x) => {
                let v = self.ex(x);
                self.ex(a);
                let to = self.at(a);
                self.change(&to);
                self.put(&to, &v);
                Loans::new()
            }
            K::Map(Keyed::Insert | Keyed::OrInsert | Keyed::Remove, x) => {
                let mut v = all(self, &mut x[1..].iter());
                let old = self.ex(&x[0]);
                let to = self.at(&x[0]);
                self.change(&to);
                self.put(&to, &v);
                v.extend(old);
                v
            }
            K::Map(Keyed::Get, x) => {
                let mut v = self.ex(&x[0]);
                self.ex(&x[1]);
                if matches!(&e.ty, Type::Opt(t) if matches!(**t, Type::Ref(_))) && !matches!(&x[0].ty, Type::Map(_, v) if matches!(**v, Type::Ref(_))) { v.extend(self.at(&x[0]).into_keys().map(|k| (k, self.here))); }
                v
            }
            _ => {
                let mut v = Loans::new();
                crate::key::parts(e, &mut |x| v.append(&mut self.ex(x)));
                if let Some(p) = e.changed() {
                    let to = self.at(p);
                    self.change(&to);
                }
                v
            }
        };
        // the type says whether anything borrowed is left
        let v = if matches!(e.k, K::Lend(..) | K::Deref(_)) || e.ty.borrows(self.shapes) { v } else { Loans::new() };
        self.got.insert(std::ptr::from_ref(e), v.clone());
        if let K::Deref(_) = e.k {
            // `got` of the way itself leads to the thing. What the thing borrows is among it
            return if e.ty.borrows(self.shapes) { v } else { Loans::new() };
        }
        v
    }
    fn st(&mut self, s: &'a S) {
        match s {
            S::Let(i, e) => {
                let v = self.ex(e);
                self.made.push(*i);
                if let K::Map(Keyed::Items, m) = &e.k {
                    // the items of a map in a loop are those of the map itself
                    let at = self.at(&m[0]);
                    self.under.insert(*i, at);
                } else if self.f.locals[*i].alias.is_some() {
                    let at = self.at(e);
                    self.under.insert(*i, at);
                } else {
                    self.keep(&v);
                    self.within.insert(*i, v);
                }
            }
            S::Set(a, e) => {
                let v = self.ex(e);
                self.ex(a);
                let to = self.at(a);
                self.change(&to);
                self.put(&to, &v);
            }
            S::Range(i, a, b, v) => {
                self.ex(a);
                self.ex(b);
                self.made.push(*i);
                self.round(None, v);
            }
            S::While(c, v) => self.round(Some(c), v),
            S::Return(e) => if let Some(e) = e {
                let v = self.ex(e);
                self.out(&v);
                self.gives.extend(v);
            },
            S::Leave(l, e) => if let Some(e) = e {
                let v = self.ex(e);
                self.left.entry(*l).or_default().extend(v);
            },
            S::Expr(e) => { self.ex(e); }
            S::Must(e, v, ..) => {
                self.ex(e);
                v.iter().for_each(|x| { self.ex(&x.1); });
            }
            S::Break | S::Continue | S::Line(_) => {}
        }
    }
    fn round(&mut self, c: Option<&'a E>, v: &'a [S]) {
        let (from, before) = (self.now, self.made.len());
        let outside: HashSet<Id> = if self.dry { self.within.keys().chain(self.under.keys()).copied().collect() } else { HashSet::new() };
        // what the first round borrows is still there in the second
        for _ in 0..if self.dry { 1 } else { 2 } {
            self.now = from;
            c.into_iter().for_each(|c| { self.ex(c); });
            v.iter().for_each(|s| self.st(s));
            let gone = self.made.split_off(before);
            // the next round reads what comes before
            let now = std::mem::replace(&mut self.now, from);
            self.end(&gone, &Loans::new());
            self.now = now;
        }
        if self.dry {
            // a name from outside that is used in here is used until the loop ends
            for (_, t) in self.last.iter_mut().filter(|x| outside.contains(x.0) && *x.1 > from) {
                *t = self.now + 1;
            }
        }
        self.now += 1;
    }
}
