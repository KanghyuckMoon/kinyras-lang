//! Which copies the exported Rust can do without. In Kinyras every value is a value, so a `let` that takes a part of a list copies it.
//! Rust can read it in place when nothing changes the list while the name is used, and can hand over a list that nobody reads afterwards.
use crate::check::{each, walk};
use crate::key::parts;
use crate::syntax::Op;
use crate::tir::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Lean {
    /// Names that only read a place of something else
    pub reads: HashSet<Id>,
    /// Names of an answer that a table of answers also holds
    pub shared: HashSet<Id>,
    /// Copies (by their address in the tree) that hand over the thing itself, because this is the last use of its name
    pub moves: HashSet<*const E>,
    /// Lists of a few numbers whose length is written in the source and which are only read item by item: they need no memory of their
    /// own. The name and the list being gathered for it, with the length
    pub few: HashMap<Id, i64>,
    /// The answer is such a list, of this length
    pub gives: Option<i64>,
    /// What each name that only refers to something refers to
    under: HashMap<Id, Option<Id>>,
}

impl Lean {
    /// The name of the thing itself behind a name
    pub fn bottom(&self, i: Id) -> Id {
        bottom(&self.under, i)
    }
}
fn bottom(under: &HashMap<Id, Option<Id>>, mut i: Id) -> Id {
    while let Some(Some(k)) = under.get(&i) {
        i = *k;
    }
    i
}

/// The name at the bottom of a place. `Err`: not a place
fn base(e: &E) -> Result<Option<Id>, ()> {
    match &e.k {
        K::Slice(a, ..) | K::Copy(a) => base(a),
        _ if e.place() => Ok(e.root()),
        _ => Err(()),
    }
}

/// A `let` with everything in its block that comes after it
struct Named<'a> {
    id: Id,
    e: &'a E,
    rest: Vec<&'a S>,
    last: Option<&'a E>,
}

impl<'a> Named<'a> {
    fn each(&self, f: &mut impl FnMut(&'a E)) {
        self.rest.iter().for_each(|s| of(s, f));
        self.last.iter().for_each(|e| each(e, f));
    }
}

/// The list `acc` is filled by the loop `next` with exactly one item per round: where the loop starts and ends, if that is cheap to
/// tell before it. Then the list is made in its full size at once
pub fn rounds<'a>(acc: Id, next: &'a S, f: &Func) -> Option<(&'a E, &'a E)> {
    fn cheap(e: &E) -> bool {
        match &e.k {
            K::I(_) | K::Local(_) => true,
            K::Len(a) => matches!(&a.k, K::Local(_)) || matches!(&a.k, K::Field(b, _) if matches!(b.k, K::Local(_))),
            K::Bin(Op::Add | Op::Sub | Op::Mul, a, b, _) => cheap(a) && cheap(b),
            K::Math(Math::IntMin | Math::IntMax, v) => v.iter().all(cheap),
            _ => false,
        }
    }
    let S::Range(i, a, b, v) = next else { return None };
    let fills = |s: &S| matches!(s, S::Expr(E { k: K::Push(a, _), .. }) if matches!(a.k, K::Local(k) if k == acc));
    let mut skips = false;
    v.iter().for_each(|s| lines(s, &mut |s| skips |= matches!(s, S::Break | S::Continue | S::Return(_))));
    let fits = v.last().is_some_and(fills) && !skips && !f.pars.iter().any(|p| p.0 == *i) && cheap(a) && cheap(b);
    fits.then_some((a, b))
}

/// `let xs = [for i in 0..8 { .. }];`: the list being gathered and its length, if it is short and known, one item per round
fn few(e: &E, f: &Func) -> Option<(Id, i64)> {
    let (Type::List(t), K::Block(None, v, Some(last))) = (&e.ty, &e.k) else { return None };
    let K::Local(acc) = last.k else { return None };
    let mut v = v.iter().filter(|s| !matches!(s, S::Line(_)));
    let (Some(S::Let(a, E { k: K::List(x), .. })), Some(r), None) = (v.next(), v.next(), v.next()) else { return None };
    let (E { k: K::I(0), .. }, E { k: K::I(n), .. }) = rounds(acc, r, f)? else { return None };
    let mut uses = 0;
    of(r, &mut |e| uses += usize::from(matches!(e.k, K::Local(k) if k == acc)));
    let number = matches!(**t, Type::F32 | Type::F64 | Type::Int | Type::Small(_) | Type::Bool);
    (*a == acc && x.is_empty() && uses == 1 && number && (1..=64).contains(n)).then_some((acc, *n))
}

/// What the answer of `f` is, if it is such a list
fn few_given(f: &Func) -> Option<(Id, i64)> {
    fn last(e: &E, f: &Func) -> Option<(Id, i64)> {
        few(e, f).or_else(|| if let K::Block(None, _, Some(e)) = &e.k { last(e, f) } else { None })
    }
    let body = f.body.as_ref()?;
    let mut early = f.places.is_some() || f.params.is_empty();
    walk(body, &mut |s| lines(s, &mut |s| early |= matches!(s, S::Return(_))));
    if early { None } else { last(body, f) }
}
/// The length of the list a call gives, if it gives a short one
pub fn few_called(e: &E, all_funcs: &[Func]) -> Option<i64> {
    if let K::Call(k, _) = &e.k { few_given(&all_funcs[*k]).map(|x| x.1) } else { None }
}

/// Every expression in a line
fn of<'a>(s: &'a S, f: &mut impl FnMut(&'a E)) {
    match s {
        S::Let(_, e) | S::Expr(e) => each(e, f),
        S::Set(a, b) => [a, b].into_iter().for_each(|e| each(e, f)),
        S::Range(_, a, b, v) => {
            [a, b].into_iter().for_each(|e| each(e, f));
            v.iter().for_each(|s| of(s, f));
        }
        S::While(a, v) => {
            each(a, f);
            v.iter().for_each(|s| of(s, f));
        }
        S::Return(e) | S::Leave(_, e) => e.iter().for_each(|e| each(e, f)),
        S::Must(e, v, ..) => {
            each(e, f);
            v.iter().for_each(|x| each(&x.1, f));
        }
        S::Break | S::Continue | S::Line(_) => {}
    }
}

/// The lines in a line, at any depth, and itself
fn lines(s: &S, f: &mut impl FnMut(&S)) {
    f(s);
    match s {
        S::Range(_, _, _, v) | S::While(_, v) => v.iter().for_each(|s| lines(s, f)),
        _ => {}
    }
    // blocks inside its own expressions. Those of the lines of a loop were walked above
    let mut own = |e: &E| walk(e, f);
    match s {
        S::Let(_, e) | S::Expr(e) | S::Must(e, ..) | S::While(e, _) => own(e),
        S::Set(a, b) | S::Range(_, a, b, _) => [a, b].into_iter().for_each(own),
        S::Return(e) | S::Leave(_, e) => e.iter().for_each(own),
        S::Break | S::Continue | S::Line(_) => {}
    }
}

fn lets<'a>(v: &'a [S], last: Option<&'a E>, out: &mut Vec<Named<'a>>) {
    for (n, s) in v.iter().enumerate() {
        if let S::Let(id, e) = s {
            out.push(Named { id: *id, e, rest: v[n + 1..].iter().collect(), last });
        }
        if let S::Range(_, _, _, b) | S::While(_, b) = s {
            lets(b, None, out);
        }
    }
}

/// The copy of `i` in here, unless a loop is around it
fn copy_of(e: &E, i: Id) -> Option<*const E> {
    if matches!(&e.k, K::Copy(a) if matches!(a.k, K::Local(k) if k == i)) {
        return Some(std::ptr::from_ref(e));
    }
    let mut got = None;
    if let K::Block(_, v, l) = &e.k {
        got = v.iter().find_map(|s| copy_in(s, i)).or_else(|| l.as_ref().and_then(|e| copy_of(e, i)));
    } else {
        parts(e, &mut |x| if got.is_none() { got = copy_of(x, i) });
    }
    got
}
fn copy_in(s: &S, i: Id) -> Option<*const E> {
    match s {
        S::Let(_, e) | S::Expr(e) => copy_of(e, i),
        S::Set(a, b) => copy_of(a, i).or_else(|| copy_of(b, i)),
        S::Range(_, a, b, _) => copy_of(a, i).or_else(|| copy_of(b, i)),
        S::Return(e) | S::Leave(_, e) => e.as_ref().and_then(|e| copy_of(e, i)),
        S::While(..) | S::Must(..) | S::Break | S::Continue | S::Line(_) => None,
    }
}

/// `all_funcs` are those of the program of `f`
pub fn lean(f: &Func, all_funcs: &[Func]) -> Lean {
    let mut l = Lean::default();
    let Some(body) = &f.body else { return l };
    let mut all = Vec::new();
    each(body, &mut |e| if let K::Block(_, v, last) = &e.k { lets(v, last.as_deref(), &mut all) });
    let mut times: HashMap<Id, usize> = HashMap::new();
    each(body, &mut |e| if let K::Local(i) = &e.k { *times.entry(*i).or_default() += 1 });
    // what each reading name reads
    let mut under: HashMap<Id, Option<Id>> = HashMap::new();
    for n in &all {
        if f.locals[n.id].alias.is_some() {
            under.insert(n.id, base(n.e).unwrap_or(None));
        }
    }
    for n in &all {
        let (acc, long) = match (few(n.e, f), few_called(n.e, all_funcs)) { (Some(x), _) => x, (_, Some(long)) => (n.id, long), _ => continue };
        let mut items = 0;
        each(body, &mut |e| if let K::At(a, ..) | K::Len(a) = &e.k { items += usize::from(matches!(a.k, K::Local(k) if k == n.id)) });
        if times.get(&n.id).copied().unwrap_or(0) == items {
            l.few.extend([(n.id, long), (acc, long)]);
        }
    }
    if let Some((acc, long)) = few_given(f) {
        l.few.insert(acc, long);
        l.gives = Some(long);
    }
    let listed = |i: Id| f.locals[i].alias.is_none() && !f.locals[i].ty.flat();
    // a name can only be judged when all its uses come after it in its own block
    let count = |n: &Named, i: Id| {
        let mut c = 0;
        n.each(&mut |e| c += usize::from(matches!(e.k, K::Local(k) if k == i)));
        c
    };
    for n in all.iter().filter(|n| listed(n.id) && times.get(&n.id).is_some_and(|t| *t == count(n, n.id))) {
        let has = |e: &E| { let mut c = 0; each(e, &mut |e| c += usize::from(matches!(e.k, K::Local(k) if k == n.id))); c };
        let at = if let Some(e) = n.last.filter(|e| has(e) > 0) {
            if has(e) == 1 { copy_of(e, n.id) } else { None }
        } else {
            n.rest.iter().rev().find_map(|s| {
                let mut c = 0;
                of(s, &mut |e| c += usize::from(matches!(e.k, K::Local(k) if k == n.id)));
                (c > 0).then(|| if c == 1 { copy_in(s, n.id) } else { None })
            }).flatten()
        };
        l.moves.extend(at);
    }
    let shared = |e: &E| matches!(&e.k, K::Call(k, _) if all_funcs[*k].places.is_some()) && !e.ty.flat();
    // names read in place: first those that are made first, so that a part of a part is found too
    for n in all.iter().filter(|n| listed(n.id) && (shared(n.e) || matches!(n.e.k, K::Slice(..) | K::Copy(_))) && !l.moves.contains(&std::ptr::from_ref(n.e))) {
        let Ok(from) = (if shared(n.e) { Ok(None) } else { base(n.e) }) else { continue };
        if times.get(&n.id).copied().unwrap_or(0) != count(n, n.id) {
            continue;
        }
        let from = from.map(|i| bottom(&under, i));
        let mut fine = true;
        let mut change = |e: &E| if let Some(i) = e.root() {
            fine &= i != n.id && Some(bottom(&under, i)) != from;
        };
        n.each(&mut |e| e.changed().into_iter().for_each(&mut change));
        let mut line = |s: &S| match s {
            S::Set(a, _) => change(a),
            S::Let(i, e) if f.locals[*i].alias == Some(true) => change(e),
            _ => {}
        };
        n.rest.iter().for_each(|s| lines(s, &mut line));
        n.last.iter().for_each(|e| walk(e, &mut line));
        if fine {
            if shared(n.e) { l.shared.insert(n.id) } else { l.reads.insert(n.id) };
            under.insert(n.id, from);
        }
    }
    // a thing cannot be handed over while a name still reads it, nor by a name that only reads it
    for n in all.iter().filter(|n| under.contains_key(&n.id)) {
        let from = bottom(&under, n.id);
        n.each(&mut |e| if matches!(&e.k, K::Copy(a) if matches!(a.k, K::Local(k) if k == from || k == n.id)) {
            l.moves.remove(&std::ptr::from_ref(e));
        });
    }
    // nor while something borrows from it
    let mut lent = HashSet::new();
    each(body, &mut |e| if let K::Lend(a, _) = &e.k { each(a, &mut |x| if let K::Local(i) = &x.k { lent.insert(bottom(&under, *i)); }) });
    if !lent.is_empty() {
        each(body, &mut |e| if matches!(&e.k, K::Copy(a) if matches!(a.k, K::Local(k) if lent.contains(&bottom(&under, k)))) {
            l.moves.remove(&std::ptr::from_ref(e));
        });
    }
    l.under = under;
    l
}
