//! Resolves names and types. Small functions are inlined where they are called.
use crate::Fail;
use crate::syntax::*;
use crate::tir::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

type R<X> = Result<X, Fail>;

/// Everything resolved: shapes, values, checks.
pub struct Program {
    pub shapes: Vec<Shape>,
    pub funcs: Vec<Func>,
    /// name, function number
    pub checks: Vec<(String, usize)>,
    /// Values computed outside: name and parameter types
    pub outside: HashMap<usize, String>,
    pub index: HashMap<String, usize>,
    /// For each value, what its answer can borrow from each parameter
    pub lends: Vec<Vec<crate::lend::Flow>>,
    pub traits: Vec<crate::traits::Trait>,
    /// Parameters `&mut [T]` that Rust takes as a slice: value, number (`traits::slices`)
    pub slices: std::collections::BTreeSet<(usize, usize)>,
}

#[derive(Clone)]
enum Bind {
    Local(Id, bool),
    Lambda(Rc<Lambda>),
}

struct Lambda {
    /// Where it was written, files and the clock may be used
    act: bool,
    params: Vec<Param>,
    typed: bool,
    ret: Option<Type>,
    body: Expr,
    scope: Vec<(String, Bind)>,
    /// The parameters that only go on to other values: one that takes a trait can be the shape itself
    pass: Vec<bool>,
}

struct Sig {
    act: bool,
    params: Vec<(Type, bool)>,
    ret: Type,
    inline: Option<Rc<Lambda>>,
    /// It takes a trait, so it can be made once for each shape
    open: Option<Rc<Lambda>>,
    /// `value X -> f32 { truth 0.004; }`
    constant: Option<Expr>,
}

pub struct Checker {
    shapes: Vec<Shape>,
    shape_ix: HashMap<String, usize>,
    sigs: Vec<Sig>,
    index: HashMap<String, usize>,
    zero: HashMap<usize, bool>,
    /// Writes `S::Line` before every line
    lines: bool,
    /// Calls stay calls: for Rust that people go on to edit. A value that takes `any` is made once for each set of types
    plain: bool,
    made: std::cell::RefCell<Vec<Made>>,
    /// The number of the first of them
    known: usize,
    /// Acts that take nothing, with the parameter that nobody sees
    unseen: HashSet<usize>,
    /// The shapes of each trait, by the number of the choice that it is
    traits: HashMap<usize, Vec<usize>>,
    methods: HashSet<String>,
}
/// A value that takes `any` or a trait, for certain types
struct Made {
    of: String,
    name: String,
    lambda: Rc<Lambda>,
    params: Vec<(Type, bool)>,
    ret: Type,
}

struct Fx<'a> {
    c: &'a Checker,
    /// Files and the clock may be used here: in an `act` and in a check
    act: bool,
    locals: Vec<Local>,
    pars: Vec<(Id, Id)>,
    could: Vec<Id>,
    unroll: Vec<Id>,
    scope: Vec<(String, Bind)>,
    ret: Type,
    /// Where `return` goes in an inlined function: label and type
    exits: Vec<(usize, Option<Type>)>,
    labels: usize,
    depth: usize,
    /// `&get(..)`: the way to the value is wanted, not a copy
    way: bool,
    reads: Option<Vec<String>>,
    name: String,
}

/// Whether an expression gives the same when it is computed once more, at little cost
fn pure(e: &E) -> bool {
    match &e.k {
        K::F(_) | K::D(_) | K::I(_) | K::B(_) | K::S(_) | K::Local(_) => true,
        K::Field(a, _) | K::Comp(a, _) | K::Neg(a) | K::Not(a) | K::Len(a) | K::Unwrap(a, _) | K::Lend(a, _) | K::Deref(a) | K::Share(a) => pure(a),
        K::At(a, b, _) | K::CompAt(a, b, _) | K::Bin(_, a, b, _) => pure(a) && pure(b),
        K::Math(_, v) | K::Vec(v) => v.iter().all(pure),
        _ => false,
    }
}
/// Names made by a pattern, what they stand for, and where they are written
type Names = Vec<(Pat, E, Pos)>;

const VECS: [&str; 3] = ["x", "y", "z"];

fn size(b: &Block) -> usize {
    fn ex(e: &Expr) -> usize {
        1 + match &e.kind {
            Kind::Neg(a) | Kind::Not(a) | Kind::Dot(a, _) | Kind::As(a, _) | Kind::Mut(a) | Kind::Ref(a) => ex(a),
            Kind::Bin(_, a, b) | Kind::OrElse(a, b) | Kind::At(a, b) => ex(a) + ex(b),
            Kind::Call(_, v, _) | Kind::Tuple(v) | Kind::List(v) => v.iter().map(ex).sum(),
            Kind::If(c, a, b) => (match &**c { Cond::Yes(e) => ex(e), Cond::Let(_, e) => ex(e) }) + size(a) + b.as_ref().map_or(0, size),
            Kind::Block(b) => size(b),
            Kind::Match(e, v) => ex(e) + v.iter().map(|a| 1 + a.guard.as_ref().map_or(0, ex) + size(&a.body)).sum::<usize>(),
            Kind::Is(e, _) => ex(e),
            Kind::Try(e) => 4 + ex(e),
            Kind::Format(_, v) => 4 + v.iter().map(|x| ex(&x.1)).sum::<usize>(),
            Kind::Pick(_, _, f) => match f { Fill::None => 0, Fill::Tuple(v) => v.iter().map(ex).sum(), Fill::Named(v) => v.iter().map(|x| ex(&x.1)).sum() },
            Kind::Shape(_, v, b) => v.iter().map(|x| ex(&x.1)).sum::<usize>() + b.as_ref().map_or(0, |b| ex(b)),
            Kind::Slice(..) | Kind::Gather(..) | Kind::Fill(..) | Kind::Lambda(..) => 1000,
            _ => 0,
        }
    }
    b.stmts.iter().map(|s| match &s.kind {
        Do::Let(_, _, _, e) | Do::Expr(e) => ex(e),
        Do::Set(a, _, b) => ex(a) + ex(b),
        _ => 1000,
    }).sum::<usize>() + b.last.as_ref().map_or(0, |e| ex(e))
}

/// `lines` keeps where each line came from, for `kin slow`
pub fn program(files: &[(u16, Vec<Decl>)], lines: bool, plain: bool) -> Result<Program, Vec<Fail>> {
    let crate::traits::Open { files, traits, methods } = crate::traits::open(files)?;
    let files = &files[..];
    let mut c = Checker { shapes: Vec::new(), shape_ix: HashMap::new(), sigs: Vec::new(), index: HashMap::new(), zero: HashMap::new(), lines, plain, made: Default::default(), known: 0, unseen: HashSet::new(), traits: HashMap::new(), methods };
    // every shape for files can be read, which gives `T!`. A default of such a shape is a value of its own, so that reading and writing can use it
    let text = || Ty::Name("str".into());
    let mut more: Vec<Decl> = crate::text::PARSED.iter().chain(&["str"]).chain(files.iter().flat_map(|f| &f.1).any(|d| d.name == "Json").then_some(&"Json")).map(|t| tried(Pos::default(), Ty::Name((*t).into()), text())).collect();
    more.push(tried(Pos::default(), Ty::Tuple(Vec::new()), text()));
    // what files give
    let name = |n: &str| Box::new(Ty::Name(n.into()));
    more.extend([Ty::List(name("u8")), Ty::List(name("str")), Ty::Opt(name("str"))].map(|t| tried(Pos::default(), t, text())));
    for d in files.iter().flat_map(|f| &f.1) {
        if is_tried(&d.name) {
            more.push(d.clone());
        }
        if d.data.is_none() {
            continue;
        }
        more.push(tried(d.pos, Ty::Name(d.name.clone()), text()));
        if let What::Shape(f) = &d.what {
            for (p, e) in f {
                let Some(e) = e else { continue };
                let v = Value { act: false, params: Vec::new(), ret: Some(p.ty.clone()), life: "store".into(), kept: false, places: None, reads: Vec::new(), truth: Some(Block { stmts: Vec::new(), last: Some(Box::new(e.clone())) }), same: None, same_said: true };
                more.push(Decl { pos: d.pos, name: format!("{}.{}", d.name, p.name), what: What::Value(v), data: None, rust: None });
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    more.retain(|d| !is_tried(&d.name) || seen.insert(d.name.clone()));
    // what a program names itself stands before what is always there
    let mine: HashSet<&str> = files.iter().skip(1).flat_map(|f| &f.1).filter(|d| matches!(d.what, What::Value(_))).map(|d| d.name.as_str()).collect();
    let hidden = |f: u16, d: &Decl| f == 0 && files.len() > 1 && LOOSE.contains(&d.name.as_str()) && mine.contains(d.name.as_str());
    let all: Vec<&Decl> = files.iter().flat_map(|f| f.1.iter().filter(|d| !hidden(f.0, d))).filter(|d| !is_tried(&d.name)).chain(&more).collect();
    let mut bad = Vec::new();
    for d in &all {
        if let What::Shape(_) | What::Choice(_) = &d.what {
            if c.shape_ix.insert(d.name.clone(), c.shapes.len()).is_some() {
                bad.push(Fail::new(d.pos, "K007", format!("`{}` is defined twice", d.name), "one name has one meaning", "remove one or rename it"));
            }
            c.shapes.push(Shape { name: d.name.clone(), fields: Vec::new(), defaults: Vec::new(), choice: Vec::new(), form: None, rust: d.rust.clone() });
        }
    }
    for d in &all {
        if let What::Shape(f) = &d.what {
            let i = c.shape_ix[&d.name];
            for (p, e) in f {
                match c.ty(&p.ty, d.pos) {
                    Ok(t) => {
                        c.shapes[i].fields.push((p.name.clone(), t));
                        c.shapes[i].defaults.push(e.clone());
                    }
                    Err(e) => bad.push(e),
                }
            }
        }
    }
    for d in &all {
        if let What::Choice(v) = &d.what {
            let i = c.shape_ix[&d.name];
            let names: Vec<&str> = v.iter().map(|a| a.0.as_str()).collect();
            c.shapes[i].fields.push((names.join(" | "), Type::Int));
            c.shapes[i].defaults.push(None);
            for (k, (name, tuple, fields)) in v.iter().enumerate() {
                if names[..k].contains(&name.as_str()) {
                    bad.push(Fail::new(d.pos, "K007", format!("`{}` has two alternatives named `{name}`", d.name), "one name has one meaning", "remove one or rename it"));
                }
                let from = c.shapes[i].fields.len();
                for (n, t) in fields {
                    match c.ty(t, d.pos) {
                        Ok(t) => {
                            c.shapes[i].defaults.push(Some(Expr { pos: d.pos, kind: blank(&t) }));
                            c.shapes[i].fields.push((format!("{name}.{n}"), t));
                        }
                        Err(e) => bad.push(e),
                    }
                }
                let to = c.shapes[i].fields.len();
                c.shapes[i].choice.push(Alt { name: name.clone(), tuple: *tuple, fields: from..to });
            }
        }
    }
    for d in &all {
        if let What::Shape(_) | What::Choice(_) = &d.what {
            let i = c.shape_ix[&d.name];
            if c.inside(i, i, &mut Vec::new()) {
                bad.push(Fail::new(d.pos, "K042", format!("`{}` holds itself", d.name), "a value lies in one piece, so this one would have no end", format!("hold it in a list: [{}]", d.name)));
            } else if let (true, Some(f)) = (d.data.is_some(), c.shapes[i].fields.iter().find(|f| f.1.borrows(&c.shapes) && matches!(d.what, What::Choice(_)))) {
                bad.push(Fail::new(d.pos, "K051", format!("`{}` of `{}` borrows", f.0, d.name), "a choice for files is also read, and what is read has nowhere to borrow from", "hold the value itself, or use a shape, which can be written only"));
            } else if let (What::Choice(_), Some(f)) = (&d.what, c.shapes[i].fields.iter().find(|f| f.1.outside(&c.shapes))) {
                bad.push(Fail::new(d.pos, "K039", format!("`{}` of `{}` holds an outside thing", f.0, d.name), "the other alternatives would need a number that stands for nothing", "keep the outside thing beside the choice"));
            }
        }
    }
    // now that every shape has its fields
    fn keys(t: &Type, shapes: &[Shape]) -> Option<Type> {
        match t {
            Type::Map(k, _) if !k.keyed(shapes) => Some((**k).clone()),
            Type::Map(_, t) | Type::List(t) | Type::Opt(t) | Type::Array(t, _) | Type::Ref(t) | Type::Arc(t) => keys(t, shapes),
            Type::Tuple(v) => v.iter().find_map(|t| keys(t, shapes)),
            _ => None,
        }
    }
    for d in &all {
        if let What::Shape(_) | What::Choice(_) = &d.what {
            if let Some(k) = c.shapes[c.shape_ix[&d.name]].fields.iter().find_map(|f| keys(&f.1, &c.shapes)) {
                bad.push(no_key(d.pos, &k, &c.shapes));
            }
        }
    }
    if bad.is_empty() {
        for d in all.iter().filter(|d| d.data.is_some()) {
            let i = c.shape_ix[&d.name];
            c.shapes[i].form = Some(crate::serial::form(&c.shapes[i], d.data.as_ref().unwrap()));
        }
        for d in all.iter().filter(|d| d.data.is_some()) {
            let s = &c.shapes[c.shape_ix[&d.name]];
            if let Err((what, why, fix)) = crate::serial::fits(s, &c.shapes) {
                bad.push(Fail::new(d.pos, "K051", what, why, fix));
            }
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    for t in traits.iter().filter(|t| !t.shapes.is_empty()) {
        c.traits.insert(c.shape_ix[&t.name], t.shapes.iter().map(|s| c.shape_ix[s]).collect());
    }
    let called: HashSet<&str> = all.iter().filter(|d| matches!(d.what, What::Value(_))).map(|d| d.name.as_str()).collect();
    // ways: use one that is not on trial if there is one, otherwise truth
    let mut ways: HashMap<&str, Vec<(&Decl, &Way)>> = HashMap::new();
    for d in &all {
        if let What::Way(w) = &d.what {
            ways.entry(&w.value).or_default().push((d, w));
        }
    }
    let mut bodies: Vec<(usize, &Decl, Option<&Block>, Vec<String>)> = Vec::new();
    let mut outside = HashMap::new();
    let mut checks = Vec::new();
    for d in &all {
        match &d.what {
            What::Value(v) => {
                let sig = (|| {
                    let params = v.params.iter().map(|p| Ok((if p.ty == Ty::Name("any".into()) { Type::Unit } else { c.ty(&p.ty, d.pos)? }, p.inout))).collect::<R<Vec<_>>>()?;
                    let open = v.params.iter().any(|p| p.ty == Ty::Name("any".into())) || v.ret == Some(Ty::Name("any".into()));
                    let ret = match &v.ret {
                        Some(t) if *t != Ty::Name("any".into()) => c.ty(t, d.pos)?,
                        _ => Type::Unit,
                    };
                    Ok((params, ret, open))
                })();
                let (params, ret, open) = match sig {
                    Ok(x) => x,
                    Err(e) => {
                        bad.push(e);
                        continue;
                    }
                };
                let mine = ways.remove(d.name.as_str()).unwrap_or_default();
                let mut forms: Vec<(String, Option<&Block>, bool)> = Vec::new();
                let chosen = mine.iter().find(|w| !w.1.trial);
                if let Some((_, w)) = chosen {
                    forms.push((d.name.clone(), w.body.as_ref().or(v.truth.as_ref()), w.outside));
                }
                if let Some(t) = &v.truth {
                    if chosen.is_none() {
                        forms.push((d.name.clone(), Some(t), false));
                    }
                    forms.push((format!("{}.truth", d.name), Some(t), false));
                }
                for (wd, w) in &mine {
                    forms.push((format!("{}.{}", d.name, wd.name), w.body.as_ref().or(v.truth.as_ref()), w.outside));
                }
                if forms.is_empty() {
                    bad.push(Fail::new(d.pos, "K012", format!("there is no way to compute `{}`", d.name), "with neither a truth nor a way there is no answer", format!("add truth {{ .. }}, or add way {}.first {{ }}", d.name)));
                    continue;
                }
                for (name, body, out) in forms {
                    let k = c.sigs.len();
                    if c.index.insert(name.clone(), k).is_some() {
                        bad.push(Fail::new(d.pos, "K007", format!("`{name}` is defined twice"), "one name has one meaning", "remove one or rename it"));
                    }
                    let mut constant = None;
                    if let (true, Some(b)) = (v.params.is_empty(), body) {
                        let simple = b.stmts.is_empty() && b.last.as_ref().is_some_and(|e| literal(e));
                        if simple {
                            constant = b.last.as_deref().cloned();
                        } else {
                            c.zero.insert(k, true);
                        }
                    }
                    // an act stays a call, so that exported Rust shows where files are used
                    let small = !out && (open || !v.act) && !v.kept && v.places.is_none() && !v.params.is_empty() && body.is_some_and(|b| open || !plain && size(b) < 60) && !name.contains('.');
                    let abstracted = !out && !v.kept && v.places.is_none() && params.iter().any(|p| c.of_trait(&p.0).is_some());
                    let written = (small || abstracted).then(|| {
                        let pass = if abstracted { crate::traits::passed(v, body.unwrap(), &|f| called.contains(f) || c.methods.contains(f)) } else { Vec::new() };
                        Rc::new(Lambda { pass, act: v.act, params: v.params.clone(), typed: true, ret: v.ret.as_ref().is_some_and(|t| *t != Ty::Name("any".into())).then(|| ret.clone()), body: Expr { pos: d.pos, kind: Kind::Block(body.unwrap().clone()) }, scope: Vec::new() })
                    });
                    let inline = written.clone().filter(|_| small);
                    let shaped = written.filter(|_| !small);
                    c.sigs.push(Sig { act: v.act, params: params.clone(), ret: ret.clone(), inline, open: shaped, constant });
                    if v.params.first().is_some_and(|p| p.name == crate::syntax::UNSEEN) {
                        c.unseen.insert(k);
                    }
                    if out {
                        outside.insert(k, name.clone());
                    }
                    bodies.push((k, d, if out || open { None } else { body }, v.reads.iter().map(|r| r.0.clone()).collect()));
                }
            }
            What::Check(b) => {
                let k = c.sigs.len();
                c.sigs.push(Sig { act: false, params: Vec::new(), ret: Type::Unit, inline: None, open: None, constant: None });
                checks.push((d.name.clone(), k));
                bodies.push((k, d, Some(b), Vec::new()));
            }
            _ => {}
        }
    }
    let names: Vec<String> = c.index.keys().cloned().collect();
    for w in ways.values().flatten() {
        bad.push(Fail::new(w.0.pos, "K005", format!("there is no value named `{}`", w.1.value), "a way can only be added to an existing value", near(&w.1.value, &names).map_or("write the value first".into(), |y| format!("did you mean `{y}`?"))));
    }
    let mut funcs = Vec::new();
    c.known = c.sigs.len();
    for (k, d, body, reads) in bodies {
        debug_assert_eq!(k, funcs.len());
        match c.func(k, d, body, reads) {
            Ok(f) => funcs.push(f),
            Err(e) => {
                bad.push(e);
                funcs.push(Func { name: d.name.clone(), act: false, pos: d.pos, params: Vec::new(), ret: Type::Unit, kept: false, places: None, locals: Vec::new(), pars: Vec::new(), could: Vec::new(), unroll: Vec::new(), body: None });
            }
        }
    }
    // the values made for certain types come after all others. Making one can ask for more
    let (known, mut k) = (c.known, 0);
    while bad.is_empty() && k < c.made.borrow().len() {
        let (name, of, l, params, ret) = { let m = &c.made.borrow()[k]; (m.name.clone(), m.of.clone(), m.lambda.clone(), m.params.clone(), m.ret.clone()) };
        let Kind::Block(body) = &l.body.kind else { unreachable!() };
        c.sigs.push(Sig { act: l.act, params, ret, inline: None, open: None, constant: None });
        let d = Decl { pos: l.body.pos, name: of, what: What::Value(Value { act: l.act, params: l.params.clone(), ret: None, life: "store".into(), kept: false, places: None, reads: Vec::new(), truth: None, same: None, same_said: true }), data: None, rust: None };
        match c.func(known + k, &d, Some(body), Vec::new()) {
            Ok(f) => funcs.push(f),
            Err(e) => bad.push(e),
        }
        c.index.insert(name, known + k);
        k += 1;
    }
    if !bad.is_empty() {
        // several ways from the same text should not report the same mistake again and again
        let mut seen: Vec<(Pos, &str)> = Vec::new();
        bad.retain(|b| {
            let new = !seen.contains(&(b.pos, b.code));
            seen.push((b.pos, b.code));
            new
        });
        return Err(bad);
    }
    let shapes = std::mem::take(&mut c.shapes);
    #[allow(unused_mut)]
    let mut p = Program { traits, slices: Default::default(), lends: Default::default(), shapes, funcs, checks, outside, index: c.index };
    p.lends = crate::lend::check(&p.funcs, &p.shapes).map_err(|mut v| {
        // the same text can stand in several places
        let mut seen = HashSet::new();
        v.retain(|b| seen.insert((b.pos.file, b.pos.at)));
        v
    })?;
    p.slices = crate::traits::slices(&p.traits, &p.index, &p.funcs)?;
    Ok(p)
}

/// The number of an outside thing differs on every run. If the text could see or make that number, the same text could give different answers
fn opaque(pos: Pos, name: &str) -> Fail {
    Fail::new(pos, "K039", format!("the number inside `{name}` cannot be read, made or compared"), "the number of an outside thing differs on every run, so answers could change", "pass it to an outside value and get back the number you need")
}
/// What a field of an alternative that is not chosen holds
fn blank(t: &Type) -> Kind {
    let zero = |n: usize| Kind::List(vec![Expr { pos: Pos::default(), kind: Kind::Float(0.0, 0.0) }; n]);
    match t {
        Type::Int | Type::Small(_) => Kind::Int(0),
        Type::F32 | Type::F64 => Kind::Float(0.0, 0.0),
        Type::Bool => Kind::Bool(false),
        Type::Str => Kind::Str(String::new()),
        Type::List(_) => zero(0),
        Type::V2 | Type::V3 => zero(t.parts()),
        Type::Opt(_) => Kind::None,
        _ => Kind::Zero,
    }
}
fn no_key(pos: Pos, k: &Type, shapes: &[Shape]) -> Fail {
    Fail::new(pos, "K053", format!("{} cannot be a key", k.say(shapes)), "a map is kept in the order of its keys, and equal keys must be the same. Decimal numbers and lists are neither", "use whole numbers, bool, str, or tuples and shapes of them; for a decimal number its bits(x)")
}
/// The pattern that matches everything
static ANY: Pat = Pat::Name(String::new());
fn literal(e: &Expr) -> bool {
    match &e.kind {
        Kind::Int(_) | Kind::Float(..) | Kind::Bool(_) | Kind::Str(_) => true,
        Kind::Neg(e) => literal(e),
        Kind::List(v) => !v.is_empty() && v.len() <= 3 && v.iter().all(literal),
        _ => false,
    }
}

/// A row for each side of `|` in its first pattern
fn split<'a>(r: &[&'a Pat]) -> Vec<Vec<&'a Pat>> {
    match r[0] {
        Pat::Or(v) => v.iter().flat_map(|p| split(&[p].into_iter().chain(r[1..].iter().copied()).collect::<Vec<_>>())).collect(),
        _ => vec![r.to_vec()],
    }
}

impl Checker {
    /// Whether shape `i` lies inside itself, not in a list
    fn inside(&self, i: usize, me: usize, seen: &mut Vec<usize>) -> bool {
        fn look(c: &Checker, t: &Type, me: usize, seen: &mut Vec<usize>) -> bool {
            match t {
                Type::Opt(t) | Type::Array(t, _) | Type::Ref(t) | Type::Arc(t) => look(c, t, me, seen),
                Type::Tuple(v) => v.iter().any(|t| look(c, t, me, seen)),
                // a map keeps its items in memory of its own, as a list does
                Type::Shape(i) => *i == me || c.inside(*i, me, seen),
                _ => false,
            }
        }
        if seen.contains(&i) {
            return false;
        }
        seen.push(i);
        self.shapes[i].fields.iter().any(|f| look(self, &f.1, me, seen))
    }
    /// Every form a value of a type can have, with the types inside it. None where they cannot be counted
    fn forms(&self, t: &Type) -> Option<Vec<(String, Vec<Type>)>> {
        Some(match t {
            Type::Bool => vec![("false".into(), vec![]), ("true".into(), vec![])],
            Type::Opt(t) => vec![("None".into(), vec![]), ("Some".into(), vec![(**t).clone()])],
            Type::Tuple(v) => vec![(String::new(), v.clone())],
            Type::V2 | Type::V3 => vec![(String::new(), vec![Type::F32; t.parts()])],
            Type::Shape(i) if !self.shapes[*i].choice.is_empty() => {
                let s = &self.shapes[*i];
                s.choice.iter().map(|a| (a.name.clone(), s.fields[a.fields.clone()].iter().map(|f| f.1.clone()).collect())).collect()
            }
            _ => return None,
        })
    }
    /// The row for values whose first one has form `name` with `n` values inside, if the row can match them
    fn narrow<'a>(&self, r: &[&'a Pat], t: &Type, name: &str, n: usize) -> Option<Vec<&'a Pat>> {
        let mut v: Vec<&Pat> = match r[0] {
            Pat::Name(_) => vec![&ANY; n],
            Pat::Tuple(v) => v.iter().collect(),
            Pat::None if name == "None" => vec![],
            Pat::Some(p) if name == "Some" => vec![&**p],
            Pat::Is(e) if matches!(e.kind, Kind::Bool(b) if b.to_string() == name) => vec![],
            Pat::Pick(_, _, a, f, _) if *a == name => {
                let Type::Shape(i) = t else { unreachable!() };
                let s = &self.shapes[*i];
                let a = s.choice.iter().find(|a| a.name == name).unwrap();
                a.fields.clone().map(|k| f.iter().find(|x| x.0 == s.short(k)).map_or(&ANY, |x| &x.1)).collect()
            }
            _ => return None,
        };
        v.extend(&r[1..]);
        Some(v)
    }
    /// A value that no row of patterns matches, if there is one: one text for each of the types
    fn missing(&self, rows: &[Vec<&Pat>], types: &[Type]) -> Option<Vec<String>> {
        let Some((t, rest)) = types.split_first() else {
            return rows.is_empty().then(Vec::new);
        };
        let rows: Vec<Vec<&Pat>> = rows.iter().flat_map(|r| split(r)).collect();
        let Some(forms) = self.forms(t) else {
            let any: Vec<Vec<&Pat>> = rows.iter().filter(|r| matches!(r[0], Pat::Name(_))).map(|r| r[1..].to_vec()).collect();
            return self.missing(&any, rest).map(|v| ["_".to_string()].into_iter().chain(v).collect());
        };
        for (name, inner) in forms {
            let n = inner.len();
            let fit: Vec<Vec<&Pat>> = rows.iter().filter_map(|r| self.narrow(r, t, &name, n)).collect();
            let all: Vec<Type> = inner.into_iter().chain(rest.iter().cloned()).collect();
            if let Some(v) = self.missing(&fit, &all) {
                let inside = &v[..n];
                let mut say = if let Type::Shape(i) = t.clone() && !self.shapes[i].tried() { format!("{}::{name}", self.shapes[i].name) } else { name };
                if n > 0 && matches!(t, Type::Shape(i) if !self.shapes[*i].tried()) && inside.iter().all(|x| x == "_") {
                    say += "(..)";
                } else if n > 0 {
                    say += &format!("({})", inside.join(", "));
                }
                return Some([say].into_iter().chain(v[n..].iter().cloned()).collect());
            }
        }
        None
    }
    /// Whether row `q` can match a value that no row before it matches. Numbers and words count as different unless they are the same `int`
    fn used(&self, rows: &[Vec<&Pat>], q: &[&Pat], types: &[Type]) -> bool {
        let Some((t, rest)) = types.split_first() else {
            return rows.is_empty();
        };
        let rows: Vec<Vec<&Pat>> = rows.iter().flat_map(|r| split(r)).collect();
        split(q).iter().any(|q| match self.forms(t) {
            Some(forms) => forms.into_iter().any(|(name, inner)| {
                let Some(q) = self.narrow(q, t, &name, inner.len()) else { return false };
                let fit: Vec<Vec<&Pat>> = rows.iter().filter_map(|r| self.narrow(r, t, &name, inner.len())).collect();
                self.used(&fit, &q, &inner.into_iter().chain(rest.iter().cloned()).collect::<Vec<_>>())
            }),
            None => {
                let same = |a: &Pat| matches!(a, Pat::Name(_)) || matches!((a, q[0]), (Pat::Is(a), Pat::Is(b)) if matches!((&a.kind, &b.kind), (Kind::Int(a), Kind::Int(b)) if a == b));
                let fit: Vec<Vec<&Pat>> = rows.iter().filter(|r| same(r[0])).map(|r| r[1..].to_vec()).collect();
                self.used(&fit, &q[1..], rest)
            }
        })
    }
    fn ty(&self, t: &Ty, pos: Pos) -> R<Type> {
        Ok(match t {
            Ty::List(t) => Type::List(Box::new(self.ty(t, pos)?)),
            Ty::Opt(t) => Type::Opt(Box::new(self.ty(t, pos)?)),
            Ty::Ref(t) => match self.ty(t, pos)? {
                t if t.flat() => t,
                t => Type::Ref(Box::new(t)),
            },
            Ty::Arc(t) => Type::Arc(Box::new(self.ty(t, pos)?)),
            Ty::Array(t, n) => Type::Array(Box::new(self.ty(t, pos)?), *n as usize),
            Ty::Map(k, v) => {
                let (k, v) = (self.ty(k, pos)?, v.as_ref().map_or(Ok(Type::Unit), |v| self.ty(v, pos))?);
                // a shape may not have its fields yet: `keys` looks once more
                if !matches!(k, Type::Shape(_)) && !k.keyed(&self.shapes) {
                    return Err(no_key(pos, &k, &self.shapes));
                }
                Type::Map(Box::new(k), Box::new(v))
            }
            Ty::Tuple(v) if v.is_empty() => Type::Unit,
            Ty::Tuple(v) => Type::Tuple(v.iter().map(|t| self.ty(t, pos)).collect::<R<_>>()?),
            Ty::Name(n) => match n.as_str() {
                "bool" => Type::Bool,
                "int" => Type::Int,
                "f32" => Type::F32,
                "f64" => Type::F64,
                "v2" => Type::V2,
                "v3" => Type::V3,
                "str" | "String" => Type::Str,
                _ => match (self.shape_ix.get(n), Small::named(n)) {
                    (Some(i), _) => Type::Shape(*i),
                    (_, Some(s)) => Type::Small(s),
                    _ => {
                        let mut all: Vec<String> = self.shape_ix.keys().cloned().collect();
                        all.extend(["bool", "int", "u8", "u16", "u32", "i32", "f32", "f64", "v2", "v3", "str"].map(String::from));
                        return Err(Fail::new(pos, "K005", format!("there is no type named `{n}`"), "types are bool, int, u8, u16, u32, i32, f32, f64, v2, v3, str, [T], [T; n], T?, T!, (A, B), map<K, V>, set<K> and the names of shapes", near(n, &all).map_or("write the shape first: value name { field: type }".into(), |y| format!("did you mean `{y}`?"))));
                    }
                },
            },
        })
    }
    /// The trait that this type stands for, itself or as `&T`
    fn of_trait(&self, t: &Type) -> Option<usize> {
        match t {
            Type::Shape(i) => self.traits.contains_key(i).then_some(*i),
            Type::Ref(t) => self.of_trait(t),
            _ => None,
        }
    }
    /// Which shape of the trait `want` this is: `Flat` where `Ground` or `&Ground` is wanted
    fn stands(&self, have: &Type, want: &Type) -> Option<usize> {
        let of = self.of_trait(want)?;
        let have = if let Type::Ref(t) = have { t } else { have };
        let Type::Shape(i) = have else { return None };
        self.traits[&of].iter().position(|x| x == i)
    }
    /// Whether it uses files or the clock, itself or through an act
    fn acts(&self, e: &E) -> bool {
        let mut x = false;
        each(e, &mut |e| x |= self.act(e));
        x
    }
    fn act(&self, e: &E) -> bool {
        matches!(&e.k, K::Text(n, _) if crate::text::OPS[*n].act) || matches!(&e.k, K::Call(k, _) if self.sigs.get(*k).map_or_else(|| self.made.borrow()[k - self.known].lambda.act, |s| s.act))
    }
    fn func(&self, k: usize, d: &Decl, body: Option<&Block>, reads: Vec<String>) -> R<Func> {
        let sig = &self.sigs[k];
        let mut f = Fx { c: self, act: sig.act || matches!(d.what, What::Check(_)), locals: Vec::new(), pars: Vec::new(), could: Vec::new(), unroll: Vec::new(), scope: Vec::new(), ret: sig.ret.clone(), exits: Vec::new(), labels: 0, depth: 0, way: false, reads: (!reads.is_empty()).then_some(reads), name: d.name.clone() };
        let mut params = Vec::new();
        if let What::Value(v) = &d.what {
            for (p, (t, inout)) in v.params.iter().zip(&sig.params) {
                let id = f.local(&p.name, t.clone());
                f.locals[id].addressed = *inout;
                f.scope.push((p.name.clone(), Bind::Local(id, *inout)));
                params.push((id, *inout));
            }
        }
        let body = match body {
            None => None,
            Some(b) => {
                let want = sig.ret.clone();
                let e = f.block(b, Some(&want), Vec::new())?;
                Some(if want == Type::Unit {
                    e
                } else {
                    let pos = b.last.as_ref().map_or(d.pos, |e| e.pos);
                    if b.last.is_none() && e.ty != Type::Never {
                        return Err(Fail::new(pos, "K031", format!("`{}` ends without giving a value", d.name), format!("it must give {}", want.say(&self.shapes)), "end the body with a value and no `;`"));
                    }
                    let e = f.fit(e, &want, pos)?;
                    f.own(e)
                })
            }
        };
        let (kept, places) = if let What::Value(v) = &d.what { (v.kept, v.places) } else { (false, None) };
        if sig.act && (kept || places.is_some()) {
            return Err(Fail::new(d.pos, "K041", format!("`{}` cannot remember its answers", d.name), "it is an act: files and the clock may say something else the next time", "remove `kept`, or put the computation in a value of its own and keep that"));
        }
        // a check that uses files is run every time
        let act = sig.act || body.as_ref().is_some_and(|b| self.acts(b));
        if let Some(n) = places {
            let no = |why: &str, fix: &str| Err(Fail::new(d.pos, "K041", format!("`{}` cannot remember its answers", d.name), why, fix));
            if !(1..=1 << 24).contains(&n) {
                return no("the number after `kept` is how many answers there is room for", "write a number from 1 to 16777216, for example kept 1024");
            }
            if sig.ret.borrows(&self.shapes) || sig.params.iter().any(|p| p.0.borrows(&self.shapes)) {
                return no("it is given or gives something borrowed, which may be gone when the answer is wanted again", "take and return the values themselves");
            }
            if params.is_empty() || params.iter().any(|p| p.1) || sig.ret == Type::Unit {
                return no("an answer is looked up by the arguments, and must be the only thing the value gives", "take what it needs as plain parameters and return the answer");
            }
        }
        Ok(Func { name: d.name.clone(), act, pos: d.pos, params, ret: sig.ret.clone(), kept, places, locals: f.locals, pars: f.pars, could: f.could, unroll: f.unroll, body })
    }
}

impl Fx<'_> {
    fn say(&self, t: &Type) -> String {
        t.say(&self.c.shapes)
    }
    fn local(&mut self, name: &str, ty: Type) -> Id {
        self.locals.push(Local { name: name.into(), ty, addressed: false, alias: None });
        self.locals.len() - 1
    }
    /// Anything that holds a list is copied anew: a value is always a value
    fn own(&self, e: E) -> E {
        if e.place() && !e.ty.plain(&self.c.shapes) && !matches!(e.ty, Type::Ref(_)) {
            E::new(e.ty.clone(), K::Copy(Box::new(e)))
        } else {
            e
        }
    }
    /// `e` where an `Arc` is wanted: the same one again if it lies in one already
    fn shared(&self, e: E) -> E {
        let t = Type::Arc(Box::new(e.ty.clone()));
        let within = |x: &E| matches!(&x.k, K::Deref(x) if matches!(x.ty, Type::Arc(_)));
        let e = match e.k { K::Copy(x) if within(&x) => *x, k => E::new(e.ty, k) };
        if within(&e) {
            let K::Deref(x) = e.k else { unreachable!() };
            return self.own(*x);
        }
        E::new(t, K::Share(Box::new(self.own(e))))
    }
    fn wrong<X>(&self, pos: Pos, got: &Type, want: &Type) -> R<X> {
        let fix = match (got, want) {
            (Type::Opt(t), Type::Opt(u)) if matches!(&**t, Type::Ref(t) if t == u) => "copy what it leads to: match x { Some(x) => Some(clone(x)), None => None }".into(),
            (Type::Opt(t), Type::Opt(u)) if matches!(&**u, Type::Ref(u) if t == u) => "lend what it holds: match x { Some(x) => Some(&x), None => None }".into(),
            (Type::Int, Type::F32) => "convert with f32(x)".into(),
            (Type::Int | Type::F32, Type::F64) => "convert with f64(x)".into(),
            (Type::F64, Type::F32) => "convert with f32(x) (rounds to the nearest f32)".into(),
            (Type::F32 | Type::F64, Type::Int) => "convert with int(x) (drops the fraction)".into(),
            (t, Type::Small(s)) if t.whole() => format!("convert with {0}(x) (keeps the lowest bits), or write the number where {0} is known", s.name()),
            (Type::F32 | Type::F64, Type::Small(s)) => format!("convert with {}(x) (drops the fraction)", s.name()),
            (Type::Small(_), Type::Int | Type::F32 | Type::F64) => format!("convert with {}(x)", self.say(want)),
            (Type::Array(t, _), Type::List(u)) if t == u => "a list of all items: xs[..]".into(),
            (Type::List(t), Type::Array(u, n)) if t == u => format!("an array is made where its type is known: [a, b, ..], [x; {n}] or [for i in 0..{n} {{ .. }}]"),
            (Type::Opt(_), t) if !matches!(t, Type::Opt(_)) => "x ?? fallback, or if let Some(v) = x { }".into(),
            (t, Type::Opt(u)) if t == &**u => "wrap it: Some(x)".into(),
            _ => format!("make it give {}", self.say(want)),
        };
        Err(Fail::new(pos, "K030", format!("expected {}, found {}", self.say(want), self.say(got)), "types are never converted silently", fix))
    }
    /// A shape where a trait is wanted
    fn risen(&self, e: E, want: &Type, pos: Pos) -> E {
        let Some(tag) = self.c.stands(&e.ty, want) else { return e };
        let of = self.c.of_trait(want).unwrap();
        let mut v = vec![E::new(Type::Int, K::I(tag as i64))];
        let mut e = Some(self.own(look(e)));
        v.extend(self.c.shapes[of].fields.iter().enumerate().skip(1).map(|(k, f)| if k == tag + 1 { e.take().unwrap() } else { zero(&f.1, &self.c.shapes) }));
        let how = (0..v.len()).map(|k| if k == 0 || k == tag + 1 { From::Given } else { From::Default }).collect();
        let e = E::new(Type::Shape(of), K::Shape(v, how));
        if let Type::Ref(_) = want { lent(e, pos) } else { e }
    }
    fn fit(&self, e: E, want: &Type, pos: Pos) -> R<E> {
        if e.ty == *want || e.ty == Type::Never {
            return Ok(e);
        }
        if self.c.stands(&e.ty, want).is_some() {
            return Ok(self.risen(e, want, pos));
        }
        if let Type::Arc(t) = want {
            let e = self.fit(look(e), t, pos)?;
            return Ok(self.shared(e));
        }
        if let (Type::Arc(_), true) = (&e.ty, want != &Type::Unit) {
            return self.fit(look(e), want, pos);
        }
        if let Type::Ref(t) = want {
            if e.ty == **t {
                return Ok(lent(e, pos));
            }
        }
        if matches!(&e.ty, Type::Ref(t) if **t == *want) {
            return Ok(look(e));
        }
        if let (K::I(x), Type::F32) = (&e.k, want) {
            return Ok(E::new(Type::F32, K::F(*x as f32)));
        }
        if let (K::I(x), Type::F64) = (&e.k, want) {
            return Ok(E::new(Type::F64, K::D(*x as f64)));
        }
        if let (K::I(x), Type::Int, Type::Small(s)) = (&e.k, &e.ty, want) {
            return self.whole(*x, *s, pos);
        }
        self.wrong(pos, &e.ty, want)
    }
    /// A number written in the text, as a small integer
    fn whole(&self, x: i64, s: Small, pos: Pos) -> R<E> {
        if s.wrap(x) != x {
            let (a, b) = s.ends();
            return Err(Fail::new(pos, "K046", format!("{x} does not fit in {}", s.name()), format!("{} goes from {a} to {b}", s.name()), format!("use a wider type, or {}(int({x})) to keep the lowest bits", s.name())));
        }
        Ok(E::new(Type::Small(s), K::I(x)))
    }
    fn find(&self, n: &str) -> Option<Bind> {
        self.scope.iter().rev().find(|b| b.0 == n).map(|b| b.1.clone())
    }
    fn can_change(&self, e: &E) -> bool {
        !e.through() && e.root().is_some_and(|r| self.scope.iter().any(|b| matches!(b.1, Bind::Local(i, true) if i == r)) || self.locals[r].alias == Some(true))
    }
    fn unknown<X>(&self, n: &str, pos: Pos, call: bool) -> R<X> {
        if ["now", "clock", "random", "env", "file"].contains(&n) {
            return Err(Fail::new(pos, "K021", format!("`{n}` cannot be read"), "it differs on every run, so no answer could be reused", "take the time or the seed as a parameter. For random numbers: rng(seed, stream) and rand(&mut r)"));
        }
        let mut all: Vec<String> = self.scope.iter().map(|b| b.0.clone()).collect();
        all.extend(self.c.index.keys().filter(|k| !k.contains('.')).cloned());
        all.extend(BUILTIN.iter().map(|x| (*x).into()));
        let hint = match n {
            "map" | "iter" | "collect" | "into_iter" | "iter_mut" => Some("gather with [for x in xs { expr }]".to_string()),
            "filter" => Some("[for x in xs { if !condition { continue; } x }]".into()),
            "fold" => Some("var a = ..; for x in xs { a = ..; } or min(for x in xs { expr })".into()),
            "windows" => Some("for i in 1..len(xs) { xs[i - 1], xs[i] }".into()),
            "keys" | "values" => Some(format!("only in a loop: for k in {n}(m), or a list of them: [for k in {n}(m) {{ k }}]")),
            "new" | "with_capacity" => Some("\"\" for a string, [] for a list, map() or set(), with the type written once: var m: map<str, int> = map();".into()),
            "entry" => Some("or_insert(&mut m, k, 0); m[k] += 1;".into()),
            "println" | "print" => Some("give the text back to the host program".into()),
            "position" => Some("first(for x in xs { if !condition { continue; } x })".into()),
            "size" => Some("len(xs)".into()),
            "vec" => Some("[a, b] or [x; n]".into()),
            _ => near(n, &all).map(|y| format!("did you mean `{y}`?")),
        };
        Err(Fail::new(pos, "K006", format!("unknown name `{n}`"), if call { "it is not a value that can be called, a |x| expression made here, or a built-in name" } else { "it is not a parameter, a let or a value" }, hint.unwrap_or("make it first with let or value".into())))
    }
    /// A value used several times is computed only once
    fn once(&mut self, e: E, pre: &mut Vec<S>) -> E {
        if matches!(e.k, K::Local(_) | K::F(_) | K::I(_)) || (e.place() && !e.ty.flat()) {
            return e;
        }
        let id = self.local("t", e.ty.clone());
        let l = E::local(&e.ty, id);
        pre.push(S::Let(id, e));
        l
    }
    /// The value of one field: numbers are computed at once, the rest stays where it is. With it, its place among the lines in `pre`,
    /// or none if it is there already
    fn early(&mut self, e: E, pre: &mut Vec<S>) -> (E, Option<usize>) {
        if e.ty.flat() && !e.place() {
            (self.once(e, pre), None)
        } else {
            (e, Some(pre.len()))
        }
    }
    /// If one of the fields changes something, the order can be seen in the answer: then all of them are computed in the order written
    fn in_order(&mut self, fields: Vec<(E, Option<usize>)>, pre: &mut Vec<S>) -> Vec<E> {
        let seen = pre.iter().any(|s| matches!(s, S::Let(_, e) if changes(e))) || fields.iter().any(|x| changes(&x.0));
        let mut out: Vec<E> = fields.into_iter().rev().map(|(e, at)| match at {
            Some(at) if seen => {
                let id = self.local("t", e.ty.clone());
                let l = E::local(&e.ty, id);
                pre.insert(at, S::Let(id, e));
                l
            }
            _ => e,
        }).collect();
        out.reverse();
        out
    }
    /// The value itself: what a `&T` leads to, unless a `&T` is wanted
    fn expr(&mut self, x: &Expr, want: Option<&Type>) -> R<E> {
        let e = self.held(x, want)?;
        Ok(if let Some(Type::Ref(_) | Type::Arc(_)) = want { e } else { look(e) })
    }
    /// The same, but where nothing is wanted a `&T` stays one
    fn held(&mut self, x: &Expr, want: Option<&Type>) -> R<E> {
        let e = self.kept(x, want)?;
        Ok(match want { Some(t) if !self.c.traits.is_empty() => self.risen(e, t, x.pos), _ => e })
    }
    fn kept(&mut self, x: &Expr, want: Option<&Type>) -> R<E> {
        if let Some(Type::Arc(t)) = want {
            let e = look(self.held(x, Some(t))?);
            return Ok(if e.ty == **t { self.shared(e) } else { e });
        }
        let Some(Type::Ref(t)) = want else { return self.raw(x, want) };
        let e = match &x.kind {
            // these hand the wish on
            Kind::If(..) | Kind::Match(..) | Kind::Block(_) | Kind::OrElse(..) | Kind::Try(_) => self.raw(x, want)?,
            Kind::Call(f, ..) if f == "unwrap" => self.raw(x, want)?,
            Kind::Ref(a) => self.raw(a, Some(t))?,
            _ => self.raw(x, Some(t))?,
        };
        let e = if matches!((&e.ty, &**t), (Type::Arc(a), t) if **a == *t) { look(e) } else { e };
        Ok(if e.ty == **t { lent(e, x.pos) } else { e })
    }
    fn raw(&mut self, x: &Expr, want: Option<&Type>) -> R<E> {
        let pos = x.pos;
        Ok(match &x.kind {
            Kind::Int(v) => {
                if let Some(Type::Small(s)) = want {
                    return self.whole(*v, *s, pos);
                }
                if want == Some(&Type::F32) { E::new(Type::F32, K::F(*v as f32)) } else if want == Some(&Type::F64) { E::new(Type::F64, K::D(*v as f64)) } else { E::new(Type::Int, K::I(*v)) }
            }
            Kind::Float(v, w) => if want == Some(&Type::F64) { E::new(Type::F64, K::D(*w)) } else { E::new(Type::F32, K::F(*v)) },
            Kind::Bool(v) => E::new(Type::Bool, K::B(*v)),
            Kind::Str(v) => E::new(Type::Str, K::S(v.clone())),
            Kind::None => match want {
                Some(t @ Type::Opt(_)) => E::new(t.clone(), K::None),
                _ => return Err(Fail::new(pos, "K032", "the type of this None is unknown", "nothing before it decides the type", "write the type: let x: T? = None;")),
            },
            Kind::Name(n) => return self.name(n, pos, want),
            Kind::Ref(a) => {
                self.way = matches!(&a.kind, Kind::Call(f, ..) if f == "get");
                let e = self.raw(a, want)?;
                let lies = e.place() || matches!(e.k, K::S(_) | K::Slice(..)) || matches!(e.k, K::Text(n, _) if crate::text::OPS[n].part);
                if want.is_none() && lies && !e.ty.flat() && !matches!(e.ty, Type::Ref(_)) { lent(e, pos) } else { e }
            }
            Kind::Neg(a) => {
                if let (Kind::Int(v), Some(Type::Small(s))) = (&a.kind, want) {
                    return self.whole(-v, *s, pos);
                }
                let a = self.expr(a, want)?;
                if let Type::Small(s @ (Small::U8 | Small::U16 | Small::U32)) = a.ty {
                    return Err(Fail::new(pos, "K030", format!("{} has no negative numbers", s.name()), "its smallest value is 0", format!("0 - x goes around, or convert first: -int(x), -i32(x)")));
                }
                if !matches!(a.ty, Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::V2 | Type::V3) {
                    return self.wrong(pos, &a.ty, &Type::F32);
                }
                E::new(a.ty.clone(), K::Neg(Box::new(a)))
            }
            Kind::Not(a) => {
                let a = self.expr(a, Some(&Type::Bool))?;
                let a = self.fit(a, &Type::Bool, pos)?;
                E::new(Type::Bool, K::Not(Box::new(a)))
            }
            Kind::Bin(op, a, b) => return self.bin(*op, a, b, pos, want),
            Kind::OrElse(a, b) => {
                let wa = want.map(|t| Type::Opt(Box::new(t.clone())));
                let a = self.expr(a, wa.as_ref())?;
                if matches!(&a.ty, Type::Shape(i) if crate::syntax::is_tried(&self.c.shapes[*i].name)) {
                    return Err(Fail::new(pos, "K030", format!("the left side of `??` is {}, which says why it failed", self.say(&a.ty)), "`??` is only for a value that may be missing (T?)", "ok(x) ?? other drops the reason; x? hands it on"));
                }
                let Type::Opt(mut t) = a.ty.clone() else {
                    return Err(Fail::new(pos, "K030", format!("the left side of `??` is {}, which always has a value", self.say(&a.ty)), "`??` is only for a value that may be missing (T?)", "remove `??` and what follows"));
                };
                let mut pre = Vec::new();
                let a = self.once(a, &mut pre);
                let mut got = E::new((*t).clone(), K::Unwrap(Box::new(a.clone()), pos));
                if let Some(Type::Ref(u)) = want.filter(|u| matches!(u, Type::Ref(u) if *u == t)) {
                    t = Box::new(Type::Ref(u.clone()));
                    got = lent(got, pos);
                }
                let mut b = self.expr(b, Some(&t))?;
                // what is made here has nobody to hold it, so both sides are values
                if let (Type::Ref(u), K::Lend(x, _), None) = (&*t, &b.k, want.filter(|t| matches!(t, Type::Ref(_)))) {
                    if !x.place() && !matches!(x.k, K::S(_)) {
                        let u = u.clone();
                        (got, b, t) = (look(got), look(b), u);
                    }
                }
                let b = self.fit(b, &t, pos)?;
                let got = self.own(got);
                let b = self.own(b);
                let e = E::new((*t).clone(), K::If(Box::new(E::new(Type::Bool, K::IsSome(Box::new(a)))), Box::new(got), Box::new(b)));
                wrap(pre, e)
            }
            Kind::Call(f, v, dot) => return self.call(f, v, *dot, pos, want),
            Kind::At(a, i) if self.loose(a)? => return self.json_at(a, i, pos),
            Kind::Dot(a, n) => {
                let a = self.expr(a, None)?;
                return self.dot(a, n, pos);
            }
            Kind::At(a, i) => {
                let a = self.expr(a, None)?;
                if let Type::Tuple(_) = a.ty {
                    return Err(Fail::new(pos, "K030", "a tuple cannot be indexed with [ ]", "its fields can have different types", "t.0, t.1 or let (a, b) = t"));
                }
                if let Type::Map(k, v) = a.ty.clone() {
                    if *v == Type::Unit {
                        return Err(Fail::new(pos, "K030", "a set has no values to look up", "it only knows which keys are there", "contains(s, k)"));
                    }
                    let i = self.expr(i, Some(&k))?;
                    let i = self.fit(i, &k, pos)?;
                    return Ok(E::new(*v, K::Key(Box::new(a), Box::new(i), pos)));
                }
                let i = self.expr(i, Some(&Type::Int))?;
                let i = self.fit(i, &Type::Int, pos)?;
                match a.ty.clone() {
                    Type::Str => return Err(Fail::new(pos, "K030", "a string cannot be indexed with a number", "a character may take several bytes", "s[i..j] is a part of it, chars(s) a list of its characters, bytes(s)[i] one byte")),
                    Type::Array(_, n) if matches!(i.k, K::I(k) if !(0..n as i64).contains(&k)) => return Err(Fail::new(pos, "K033", "there is no such item", format!("{} has items 0..={}", self.say(&a.ty), n - 1), "correct the number")),
                    Type::List(t) | Type::Array(t, _) => E::new(*t, K::At(Box::new(a), Box::new(i), pos)),
                    Type::V2 | Type::V3 => {
                        let n = a.ty.parts();
                        match i.k {
                            K::I(k) if (0..n as i64).contains(&k) => E::new(Type::F32, K::Comp(Box::new(a), k as usize)),
                            K::I(k) => return Err(Fail::new(pos, "K033", format!("there is no field {k}"), format!("{} has fields 0..={}", self.say(&a.ty), n - 1), "correct the number")),
                            _ => E::new(Type::F32, K::CompAt(Box::new(a), Box::new(i), pos)),
                        }
                    }
                    t => return self.wrong(pos, &t, &Type::List(Box::new(Type::F32))),
                }
            }
            Kind::Slice(a, i, j) => {
                let a = self.expr(a, None)?;
                let t = match a.ty.item() {
                    Some(t) => Type::List(Box::new(t.clone())),
                    None if a.ty == Type::Str => Type::Str,
                    None => return self.wrong(pos, &a.ty, &Type::List(Box::new(Type::F32))),
                };
                let mut end = |e: &Option<Box<Expr>>| -> R<Option<Box<E>>> {
                    let Some(e) = e else { return Ok(None) };
                    let v = self.expr(e, Some(&Type::Int))?;
                    Ok(Some(Box::new(self.fit(v, &Type::Int, e.pos)?)))
                };
                let (i, j) = (end(i)?, end(j)?);
                E::new(t, K::Slice(Box::new(a), i, j, pos))
            }
            Kind::Tuple(v) => {
                let wants: Vec<Option<Type>> = match want {
                    Some(Type::Tuple(t)) if t.len() == v.len() => t.iter().cloned().map(Some).collect(),
                    _ => vec![None; v.len()],
                };
                let mut out = Vec::new();
                for (e, w) in v.iter().zip(&wants) {
                    let a = self.held(e, w.as_ref())?;
                    let a = if let Some(w) = w { self.fit(a, w, e.pos)? } else { a };
                    out.push(self.own(a));
                }
                if out.is_empty() {
                    return Ok(E::unit());
                }
                E::new(Type::Tuple(out.iter().map(|e| e.ty.clone()).collect()), K::Tuple(out))
            }
            Kind::List(v) => {
                let elem = match want {
                    Some(Type::List(t) | Type::Array(t, _)) => Some((**t).clone()),
                    Some(Type::V2 | Type::V3) => Some(Type::F32),
                    _ => None,
                };
                if let Some(Type::Array(_, n)) = want.filter(|t| !matches!(t, Type::Array(_, n) if *n == v.len())) {
                    return Err(Fail::new(pos, "K030", format!("{} needs {n} items, found {}", self.say(want.unwrap()), v.len()), "the length is a part of the type", "match the count, or [x; n] for the same item everywhere"));
                }
                let listed = matches!(want, Some(Type::List(_)));
                let mut out = Vec::new();
                let mut elem = elem;
                if elem.is_none() && v.iter().any(|e| matches!(e.kind, Kind::Float(..))) {
                    elem = Some(Type::F32);
                }
                for e in v {
                    let a = self.held(e, elem.as_ref())?;
                    let a = match &elem {
                        Some(t) => self.fit(a, t, e.pos)?,
                        None => {
                            elem = Some(a.ty.clone());
                            a
                        }
                    };
                    out.push(self.own(a));
                }
                let Some(elem) = elem else {
                    return Err(Fail::new(pos, "K032", "the type of this empty list is unknown", "nothing before it decides what goes in", "write the type: var xs: [f32] = [];"));
                };
                if let Some(t @ Type::Array(..)) = want {
                    E::new(t.clone(), K::List(out))
                } else if !listed && elem == Type::F32 && (out.len() == 2 || out.len() == 3) {
                    E::new(if out.len() == 2 { Type::V2 } else { Type::V3 }, K::Vec(out))
                } else if matches!(want, Some(Type::V2 | Type::V3)) {
                    return Err(Fail::new(pos, "K030", format!("{} needs {} numbers", self.say(want.unwrap()), want.unwrap().parts()), "the count differs", "match the count"));
                } else {
                    E::new(Type::List(Box::new(elem)), K::List(out))
                }
            }
            Kind::Fill(a, n) => {
                let w = match want {
                    Some(Type::List(t) | Type::Array(t, _)) => Some((**t).clone()),
                    Some(Type::V2 | Type::V3) => Some(Type::F32),
                    _ => None,
                };
                let a_pos = a.pos;
                let a = self.expr(a, w.as_ref())?;
                if let Some(t @ Type::Array(item, long)) = want {
                    let k = self.expr(n, Some(&Type::Int))?;
                    if !matches!(k.k, K::I(k) if k == *long as i64) {
                        return Err(Fail::new(n.pos, "K030", format!("{} is filled with another count", self.say(t)), "the length is a part of the type", format!("write [x; {long}]")));
                    }
                    let a = self.fit(a, item, a_pos)?;
                    return Ok(E::new(t.clone(), K::Fill(Box::new(self.own(a)), Box::new(k))));
                }
                if let (Kind::Int(n @ (2 | 3)), Type::F32, false) = (&n.kind, &a.ty, matches!(want, Some(Type::List(_)))) {
                    let mut pre = Vec::new();
                    let a = self.once(a, &mut pre);
                    return Ok(wrap(pre, E::new(if *n == 2 { Type::V2 } else { Type::V3 }, K::Vec(vec![a; *n as usize]))));
                }
                let n = self.expr(n, Some(&Type::Int))?;
                let n = self.fit(n, &Type::Int, pos)?;
                let a = self.own(a);
                E::new(Type::List(Box::new(a.ty.clone())), K::Fill(Box::new(a), Box::new(n)))
            }
            Kind::Gather(g, l) => return self.gather(*g, l, pos, want),
            Kind::Match(e, arms) => return self.matched(e, arms, want, pos),
            Kind::Is(e, p) => {
                let mut pre = Vec::new();
                let e = self.subject(e, &mut pre)?;
                let (mut when, mut names) = (Vec::new(), Vec::new());
                self.test(p, e, pos, &mut when, &mut names)?;
                if let Some((Pat::Name(n), ..)) = names.first() {
                    return Err(Fail::new(pos, "K043", format!("`{n}` cannot be used outside `matches!`"), "`matches!` only says yes or no", "write _ or .., or use if let"));
                }
                wrap(pre, all_of(when, pos))
            }
            Kind::Pick(t, a, fill) => return self.pick(t, a, fill, pos),
            Kind::Try(a) => return self.handed(a, want, pos),
            Kind::Format(s, v) => return self.format(s, v, pos),
            Kind::Zero => zero(want.expect("the type of the field"), &self.c.shapes),
            Kind::Shape(n, v, base) => {
                let Some(i) = self.c.shape_ix.get(n).copied() else {
                    let all: Vec<String> = self.c.shape_ix.keys().cloned().collect();
                    return Err(Fail::new(pos, "K005", format!("there is no shape named `{n}`"), "only shapes written as value name { field: type } exist", near(n, &all).map_or("write the shape first".into(), |y| format!("did you mean `{y}`?"))));
                };
                let shape = self.c.shapes[i].clone();
                if shape.opaque() {
                    return Err(opaque(pos, n));
                }
                if let Some(a) = shape.choice.first() {
                    return Err(Fail::new(pos, "K034", format!("`{n}` is a choice"), "a value of it is one of its alternatives", format!("{n}::{}", a.name)));
                }
                let mut pre = Vec::new();
                for (f, e) in v {
                    if !shape.fields.iter().any(|x| x.0 == *f) {
                        let all: Vec<String> = shape.fields.iter().map(|x| x.0.clone()).collect();
                        return Err(Fail::new(e.pos, "K005", format!("`{n}` has no field `{f}`"), format!("its fields are: {}", all.join(", ")), near(f, &all).map_or("add the field to the shape, or remove it here".into(), |y| format!("did you mean `{y}`?"))));
                    }
                }
                // evaluated in the order written, so that the order of random numbers does not change
                let mut got = Vec::new();
                for (f, e) in v {
                    let t = &shape.fields.iter().find(|x| x.0 == *f).unwrap().1;
                    let a = self.expr(e, Some(t))?;
                    let a = self.fit(a, t, e.pos)?;
                    let a = self.own(a);
                    got.push(self.early(a, &mut pre));
                }
                let base = match base {
                    None => None,
                    Some(b) => {
                        let b = self.expr(b, Some(&Type::Shape(i)))?;
                        let b = self.fit(b, &Type::Shape(i), pos)?;
                        Some(self.once(b, &mut pre))
                    }
                };
                let got = self.in_order(got, &mut pre);
                let mut got: HashMap<&str, E> = v.iter().map(|x| x.0.as_str()).zip(got).collect();
                let (mut out, mut how) = (Vec::new(), Vec::new());
                for ((f, t), d) in shape.fields.iter().zip(&shape.defaults) {
                    how.push(if got.contains_key(f.as_str()) { From::Given } else if base.is_some() { From::Base } else { From::Default });
                    out.push(match (got.remove(f.as_str()), &base, d) {
                        (Some(e), ..) => e,
                        (None, Some(b), _) => {
                            let k = shape.fields.iter().position(|x| x.0 == *f).unwrap();
                            self.own(E::new(t.clone(), K::Field(Box::new(b.clone()), k)))
                        }
                        (None, None, Some(d)) => {
                            let e = self.expr(d, Some(t))?;
                            self.fit(e, t, d.pos)?
                        }
                        (None, None, None) => return Err(Fail::new(pos, "K034", format!("`{f}` is missing from `{n}`"), format!("`{f}` has no default"), format!("write {f}: {}", self.say(t)))),
                    });
                }
                wrap(pre, E::new(Type::Shape(i), K::Shape(out, how)))
            }
            Kind::If(c, a, b) => {
                let mark = self.scope.len();
                let mut pre = Vec::new();
                let (c, names) = self.cond(c, &mut pre)?;
                let a_pos = a.last.as_ref().map_or(pos, |e| e.pos);
                // when the left side is None, the type is known from the right
                let mut later = None;
                if let (None, Some(b), Some(Kind::None)) = (want, b, a.last.as_ref().map(|e| &e.kind)) {
                    later = Some(self.block(b, None, Vec::new())?.ty);
                }
                let want = want.or(later.as_ref());
                let ea = self.block(a, want, names)?;
                self.scope.truncate(mark);
                let Some(b) = b else {
                    // an if without a value
                    if !matches!(ea.ty, Type::Unit | Type::Never) {
                        return Err(Fail::new(a_pos, "K031", "an if without else gives a value", "there is no value to give when the condition is false", "add else { .. }, or end it with `;`"));
                    }
                    return Ok(wrap(pre, E::new(Type::Unit, K::If(Box::new(c), Box::new(ea), Box::new(E::unit())))));
                };
                let w = if matches!(ea.ty, Type::Never | Type::Unit) { want.cloned() } else if let (None, Type::Ref(t)) = (want, &ea.ty) { Some((**t).clone()) } else { Some(ea.ty.clone()) };
                let eb = self.block(b, w.as_ref(), Vec::new())?;
                let (mut ea, mut eb) = (ea, eb);
                if ea.ty == Type::Int && matches!(eb.ty, Type::F32 | Type::Small(_)) {
                    ea = self.fit(strip(ea), &eb.ty, a_pos)?;
                }
                // `&T` only when both sides are
                let (ta, tb) = (ea.ty.clone(), eb.ty.clone());
                for (x, y) in [(&ta, &mut eb), (&tb, &mut ea)] {
                    if matches!(&y.ty, Type::Ref(t) if **t == *x) {
                        *y = look(std::mem::replace(y, E::unit()));
                    }
                }
                let ty = if ea.ty == Type::Never { eb.ty.clone() } else { ea.ty.clone() };
                eb = self.fit(eb, &ty, b.last.as_ref().map_or(pos, |e| e.pos))?;
                if !matches!(ty, Type::Unit | Type::Never) {
                    (ea, eb) = (self.own(ea), self.own(eb));
                }
                wrap(pre, E::new(ty, K::If(Box::new(c), Box::new(ea), Box::new(eb))))
            }
            Kind::Block(b) => return self.block(b, want, Vec::new()),
            Kind::Mut(_) => return Err(Fail::new(pos, "K035", "`&mut` is only used in calls", "a name cannot refer to another value", "keep the value in a var and pass it with f(&mut x)")),
            Kind::Lambda(..) => return Err(Fail::new(pos, "K035", "a |x| expression cannot be used here", "name it with let f = |x| expr;, or pass it to sort_by", "let f = |x| expr;")),
            Kind::As(a, t) => {
                let t = self.c.ty(t, pos)?;
                let a = self.expr(a, None)?;
                return self.convert(a, &t, pos);
            }
        })
    }
    /// The shape of `T!` or `Result<T, E>`, if one is written somewhere. Without `E` the one with a string
    fn tried(&self, t: &Type, e: Option<&Type>) -> Option<Type> {
        self.c.shape_ix.get(&tried_name(&self.say(t), &e.map_or("str".into(), |e| self.say(e)))).map(|i| Type::Shape(*i))
    }
    /// The types of the answer and the reason, if this is a value that may have failed
    fn either(&self, t: &Type) -> Option<(Type, Type)> {
        let Type::Shape(i) = t else { return None };
        let s = &self.c.shapes[*i];
        s.tried().then(|| (s.fields[1].1.clone(), s.fields[2].1.clone()))
    }
    /// `a?`: the answer, or leaves the value with the reason
    fn handed(&mut self, a: &Expr, want: Option<&Type>, pos: Pos) -> R<E> {
        let to = self.exits.last().map_or(Some(self.ret.clone()), |x| x.1.clone());
        let why = to.as_ref().and_then(|t| self.either(t)).map(|x| x.1);
        let maybe = matches!(to, Some(Type::Opt(_)));
        if why.is_none() && !maybe {
            return Err(Fail::new(pos, "K052", "`?` has nowhere to hand a failure on to", "it leaves the value with Err(..) or None, so the value must give `T!` or `T?`", format!("write `-> T!` after `{}`, or look at both sides: match e {{ Ok(x) => .., Err(why) => .. }}", self.name)));
        }
        let x = |kind| Expr { pos, kind };
        // names that cannot be written, so that they hide nothing
        let name = |n: &str| x(Kind::Name(n.into()));
        let leave = |e: Expr| Block { stmts: vec![Stmt { pos, kind: Do::Return(Some(e)) }], last: None };
        let give = |e: Expr| Block { stmts: Vec::new(), last: Some(Box::new(e)) };
        let err = |e: Expr| Expr { pos, kind: Kind::Call("Err".into(), vec![e], false) };
        let some = |p: Pat, body| Arm { pos, pat: p, guard: None, body };
        let one = |a: &str, n: &str| Pat::Pick(pos, String::new(), a.into(), vec![("0".into(), Pat::Name(n.into()))], false);
        let mut said = (Pat::Name("why!".into()), name("why!"));
        let (mut a, mut other) = (a, None);
        if let Kind::Call(f, v, _) = &a.kind {
            let free = self.find(f).is_none() && !self.c.index.contains_key(f);
            match (f.as_str(), v.as_slice()) {
                ("ok_or", [v, e]) if free => (a, other) = (v, Some(e.clone())),
                ("ok_or_else", [v, Expr { kind: Kind::Lambda(p, e), .. }]) if free && p.is_empty() => (a, other) = (v, Some((**e).clone())),
                ("map_err", [v, Expr { kind: Kind::Lambda(p, e), .. }]) if free && p.len() == 1 => {
                    a = v;
                    said = (Pat::Name(p[0].clone()), (**e).clone());
                }
                _ => {}
            }
        }
        let into = if other.is_some() || maybe && why.is_none() { want.map(|t| Type::Opt(Box::new(t.clone()))) } else {
            want.and_then(|t| self.tried(t, why.as_ref().filter(|_| matches!(said.0, Pat::Name(ref n) if n == "why!"))).or_else(|| self.tried(t, None)))
        };
        let e = self.expr(a, into.as_ref())?;
        let missing = matches!(e.ty, Type::Opt(_));
        if self.either(&e.ty).is_none() && !missing {
            return Err(Fail::new(pos, "K030", format!("`?` cannot be used on {}", self.say(&e.ty)), "it is only for a value that may have failed (T!) or may be missing (T?)", "remove `?`"));
        }
        let no = match (missing, other, maybe) {
            (true, Some(e), false) => leave(err(e)),
            (true, None, true) => leave(x(Kind::None)),
            (false, None, false) => leave(err(said.1)),
            (true, ..) => return Err(Fail::new(pos, "K030", format!("`?` on {} needs a reason here", self.say(&e.ty)), format!("`{}` must say why there is no answer", self.name), "ok_or(x, \"why\")?")),
            _ => return Err(Fail::new(pos, "K030", format!("`?` on {} would lose the reason", self.say(&e.ty)), format!("`{}` gives {}, which has no room for it", self.name, to.map_or(String::new(), |t| self.say(&t))), "ok(x)?")),
        };
        let mut pre = Vec::new();
        let e = self.once(e, &mut pre);
        let id = if let K::Local(i) = e.k { i } else {
            let id = self.local("tried", e.ty.clone());
            self.locals[id].alias = Some(false);
            pre.push(S::Let(id, e));
            id
        };
        let mark = self.scope.len();
        self.scope.push(("tried!".into(), Bind::Local(id, false)));
        let arms = if missing {
            [some(Pat::Some(Box::new(Pat::Name("got!".into()))), give(name("got!"))), some(Pat::None, no)]
        } else {
            let mut bad = one("Err", "");
            if let Pat::Pick(_, _, _, f, _) = &mut bad {
                f[0].1 = said.0;
            }
            [some(one("Ok", "got!"), give(name("got!"))), some(bad, no)]
        };
        let e = self.matched(&name("tried!"), &arms, want, pos)?;
        self.scope.truncate(mark);
        Ok(wrap(pre, e))
    }
    /// `format!("{} {name} {:.3}", a, b)`
    fn format(&mut self, s: &str, given: &[(Option<String>, Expr)], pos: Pos) -> R<E> {
        let bad = |what: String, fix: &str| Err(Fail::new(pos, "K054", what, "format! is written as in Rust", fix));
        let mut pieces = match crate::text::pieces(s) {
            Ok(p) => p,
            Err(e) => return bad(e, "{} {name} {:.3} {:>8} {:?}, and {{ for a brace"),
        };
        let mut used = vec![false; given.len()];
        let mut v: Vec<E> = Vec::new();
        let mut next = 0;
        for h in pieces.iter_mut().filter_map(|p| p.1.as_mut()) {
            // the argument that a name, a number or nothing stands for
            let mut find = |f: &mut Self, n: &str, next: &mut usize| {
                let k = if n.is_empty() { *next += 1; Some(*next - 1) } else { n.parse().ok().or_else(|| given.iter().position(|g| g.0.as_deref() == Some(n))) };
                match k {
                    Some(k) if k < given.len() => {
                        used[k] = true;
                        f.expr(&given[k].1, None)
                    }
                    Some(_) => bad(format!("there are more `{{}}` than values ({})", given.len()), "give a value for each"),
                    None => f.name(n, pos, None).map(look),
                }
            };
            let e = find(self, &h.what, &mut next)?;
            if h.kind == "?" && e.ty.loose(&self.c.shapes) {
                return bad(format!("{h} cannot show {}", self.say(&e.ty)), "write_json(x) gives its text");
            }
            let scalar = e.ty.whole() || matches!(e.ty, Type::F32 | Type::F64 | Type::Bool | Type::Str);
            let ok = match h.kind.as_str() {
                "" => scalar,
                "?" => e.ty != Type::Unit && !e.ty.outside(&self.c.shapes) && (scalar || h.width.is_empty()),
                "e" | "E" => scalar && !matches!(e.ty, Type::Bool | Type::Str),
                _ => e.ty.whole(),
            };
            if !ok {
                return bad(format!("{h} cannot show {}", self.say(&e.ty)), "{:?} shows any value, without a width");
            }
            h.what = v.len().to_string();
            v.push(e);
            for n in [&mut h.width, &mut h.digits] {
                if let Some(a) = n.strip_suffix('$') {
                    let e = find(self, a, &mut next)?;
                    let e = self.fit(e, &Type::Int, pos)?;
                    *n = format!("{}$", v.len());
                    v.push(e);
                }
            }
        }
        if let Some(k) = used.iter().position(|u| !u) {
            return bad(format!("value {} of format! is not shown", k + 1), "add a {} for it, or remove it");
        }
        Ok(E::new(Type::Str, K::Format(crate::text::written(&pieces), v)))
    }
    fn convert(&self, a: E, t: &Type, pos: Pos) -> R<E> {
        Ok(match (&a.ty, t) {
            (x, y) if x == y => a,
            (Type::Int, Type::F32) => match a.k {
                K::I(x) => E::new(Type::F32, K::F(x as f32)),
                _ => E::new(Type::F32, K::Math(Math::F32, vec![a])),
            },
            (Type::F64, Type::F32) => E::new(Type::F32, K::Math(Math::F32, vec![a])),
            (Type::Small(_), Type::Int) => match a.k {
                K::I(x) => E::new(Type::Int, K::I(x)),
                _ => E::new(Type::Int, K::Math(Math::Int, vec![a])),
            },
            (Type::Small(_), Type::F32) => E::new(Type::F32, K::Math(Math::F32, vec![a])),
            (Type::Shape(_), Type::Small(_)) => return self.convert(self.convert(a, &Type::Int, pos)?, t, pos),
            (Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::Bool, Type::Small(s)) => match (&a.ty, &a.k) {
                (x, K::I(k)) if x.whole() => E::new(t.clone(), K::I(s.wrap(*k))),
                _ => E::new(t.clone(), K::Math(s.math(), vec![a])),
            },
            (Type::Int | Type::Small(_) | Type::F32, Type::F64) => E::new(Type::F64, K::Math(Math::F64, vec![a])),
            // the number of the alternative, counted from 0
            (Type::Shape(i), Type::Int) if !self.c.shapes[*i].choice.is_empty() && self.c.shapes[*i].fields.len() == 1 => E::new(Type::Int, K::Field(Box::new(a), 0)),
            (Type::F32 | Type::F64 | Type::Bool, Type::Int) => E::new(Type::Int, K::Math(Math::Int, vec![a])),
            _ => return self.wrong(pos, &a.ty, t),
        })
    }
    /// The condition, and the names it makes when it holds
    fn cond(&mut self, c: &Cond, pre: &mut Vec<S>) -> R<(E, Names)> {
        match c {
            Cond::Yes(e) => {
                let c = self.expr(e, Some(&Type::Bool))?;
                Ok((self.fit(c, &Type::Bool, e.pos)?, Vec::new()))
            }
            Cond::Let(p, e) => {
                let a = self.subject(e, pre)?;
                if let (Pat::Some(_), false) = (p, matches!(a.ty, Type::Opt(_))) {
                    return Err(Fail::new(e.pos, "K030", format!("{} always has a value", self.say(&a.ty)), "`if let Some(..)` is only for a value that may be missing (T?)", "use a plain let"));
                }
                let (mut when, mut names) = (Vec::new(), Vec::new());
                self.test(p, a, e.pos, &mut when, &mut names)?;
                Ok((all_of(when, e.pos), names))
            }
        }
    }
    /// What patterns look at: something that can be read many times. A tuple written in place is not put together first
    fn subject(&mut self, e: &Expr, pre: &mut Vec<S>) -> R<E> {
        if let Kind::Tuple(v) = &e.kind {
            let v = v.iter().map(|e| self.subject(e, pre)).collect::<R<Vec<E>>>()?;
            return Ok(E::new(Type::Tuple(v.iter().map(|e| e.ty.clone()).collect()), K::Tuple(v)));
        }
        let a = self.expr(e, None)?;
        Ok(self.once(a, pre))
    }
    /// Adds to `when` what must hold for `e` to match, in the order it must be looked at, and to `names` the names that the pattern makes
    fn test(&mut self, p: &Pat, e: E, pos: Pos, when: &mut Vec<E>, names: &mut Names) -> R<()> {
        let e = if let Pat::Name(_) = p { e } else { look(e) };
        let bad = |f: &Self, what: &str| Err(Fail::new(pos, "K030", format!("{what} cannot match {}", f.say(&e.ty)), "the pattern is for another type", "write a pattern of that type, or `_`"));
        let yes = |k| E::new(Type::Bool, k);
        let int = |k: i64| Box::new(E::new(Type::Int, K::I(k)));
        match p {
            Pat::Name(n) => if n != "_" {
                if names.iter().any(|x| matches!(&x.0, Pat::Name(m) if m == n)) {
                    return Err(Fail::new(pos, "K007", format!("the pattern makes `{n}` twice"), "one name has one meaning", "rename one, and compare them in a guard: if a == b"));
                }
                names.push((p.clone(), e, pos));
            },
            Pat::Tuple(v) => {
                let parts: Vec<E> = match (&e.k, &e.ty) {
                    (K::Tuple(x), _) => x.clone(),
                    (_, Type::Tuple(t)) => t.iter().enumerate().map(|(k, t)| E::new(t.clone(), K::Field(Box::new(e.clone()), k))).collect(),
                    (_, Type::V2 | Type::V3) => (0..e.ty.parts()).map(|k| E::new(Type::F32, K::Comp(Box::new(e.clone()), k))).collect(),
                    _ => return bad(self, "a tuple"),
                };
                if parts.len() != v.len() {
                    return Err(Fail::new(pos, "K030", format!("{} patterns cannot take apart {}", v.len(), self.say(&e.ty)), "there must be as many patterns as parts", "write _ for a part that does not matter"));
                }
                for (p, e) in v.iter().zip(parts) {
                    self.test(p, e, pos, when, names)?;
                }
            }
            Pat::Some(p) => {
                let Type::Opt(t) = e.ty.clone() else { return bad(self, "Some(..)") };
                when.push(yes(K::IsSome(Box::new(e.clone()))));
                self.test(p, E::new(*t, K::Unwrap(Box::new(e), pos)), pos, when, names)?;
            }
            Pat::None => {
                if !matches!(e.ty, Type::Opt(_)) {
                    return bad(self, "None");
                }
                when.push(yes(K::Not(Box::new(yes(K::IsSome(Box::new(e)))))));
            }
            Pat::Is(x) => {
                let a = self.expr(x, Some(&e.ty))?;
                let a = self.fit(a, &e.ty, x.pos)?;
                when.push(match a.k {
                    K::B(true) => e,
                    K::B(false) => yes(K::Not(Box::new(e))),
                    _ => yes(K::Bin(Op::Eq, Box::new(e), Box::new(a), pos)),
                });
            }
            Pat::Range(a, b, closed) => {
                if !matches!(e.ty, Type::Int | Type::Small(_) | Type::F32 | Type::F64) {
                    return bad(self, "a range");
                }
                for (x, op) in [(a, Op::Ge), (b, if *closed { Op::Le } else { Op::Lt })] {
                    let Some(x) = x else { continue };
                    let a = self.expr(x, Some(&e.ty))?;
                    let a = self.fit(a, &e.ty, x.pos)?;
                    when.push(yes(K::Bin(op, Box::new(e.clone()), Box::new(a), pos)));
                }
            }
            Pat::Pick(at, t, a, fields, rest) => {
                let (i, tag) = match e.ty {
                    // `Ok(x)` and `Err(x)` are written without the name of the choice
                    Type::Shape(i) if t.is_empty() && self.c.shapes[i].tried() => (i, usize::from(a == "Err")),
                    _ if t.is_empty() => return bad(self, &format!("{a}(..)")),
                    _ => self.alternative(t, a, *at)?,
                };
                if e.ty != Type::Shape(i) {
                    return bad(self, &format!("{t}::{a}"));
                }
                let s = &self.c.shapes[i];
                let alt = s.choice[tag].clone();
                let all: Vec<(String, Type)> = alt.fields.clone().map(|k| (s.short(k).to_string(), s.fields[k].1.clone())).collect();
                let list = all.iter().map(|f| f.0.clone()).collect::<Vec<_>>();
                if let Some(f) = fields.iter().find(|f| !list.contains(&f.0)) {
                    return Err(Fail::new(*at, "K005", format!("`{t}::{a}` has no field `{}`", f.0), format!("its fields are: {}", list.join(", ")), near(&f.0, &list).map_or("remove it here".into(), |y| format!("did you mean `{y}`?"))));
                }
                if let (false, Some(f)) = (rest, list.iter().find(|n| !fields.iter().any(|f| f.0 == **n))) {
                    return Err(Fail::new(*at, "K034", format!("the pattern `{t}::{a}` does not mention `{f}`"), "a field left out by mistake should show", "name it, or write `..` for the rest"));
                }
                if s.choice.len() > 1 {
                    when.push(yes(K::Bin(Op::Eq, Box::new(E::new(Type::Int, K::Field(Box::new(e.clone()), 0))), int(tag as i64), pos)));
                }
                for (n, p) in fields {
                    let k = list.iter().position(|x| x == n).unwrap();
                    self.test(p, E::new(all[k].1.clone(), K::Field(Box::new(e.clone()), alt.fields.start + k)), *at, when, names)?;
                }
            }
            Pat::Or(v) => {
                let mut any: Option<E> = None;
                for p in v {
                    let (mut w, mut n) = (Vec::new(), Vec::new());
                    self.test(p, e.clone(), pos, &mut w, &mut n)?;
                    if let Some((Pat::Name(n), ..)) = n.first() {
                        return Err(Fail::new(pos, "K043", format!("`{n}` is made on one side of `|`"), "patterns joined with `|` make no names", "write _ or .., or one arm for each"));
                    }
                    let one = all_of(w, pos);
                    any = Some(match any { None => one, Some(a) => yes(K::Bin(Op::Or, Box::new(a), Box::new(one), pos)) });
                }
                when.extend(any);
            }
        }
        Ok(())
    }
    fn alternative(&self, t: &str, a: &str, pos: Pos) -> R<(usize, usize)> {
        let choices: Vec<String> = self.c.shapes.iter().filter(|s| !s.choice.is_empty()).map(|s| s.name.clone()).collect();
        let Some(i) = self.c.shape_ix.get(t).copied().filter(|i| !self.c.shapes[*i].choice.is_empty()) else {
            return Err(Fail::new(pos, "K005", format!("there is no choice named `{t}`"), "`::` comes after a choice, written as value Name { One, Two }", near(t, &choices).map_or("write the choice first".into(), |y| format!("did you mean `{y}`?"))));
        };
        let all: Vec<String> = self.c.shapes[i].choice.iter().map(|a| a.name.clone()).collect();
        match all.iter().position(|x| x == a) {
            Some(k) => Ok((i, k)),
            None => Err(Fail::new(pos, "K005", format!("`{t}` has no alternative `{a}`"), format!("it has: {}", all.join(", ")), near(a, &all).map_or("add it to the choice".into(), |y| format!("did you mean `{y}`?")))),
        }
    }
    /// `Choice::Alternative { .. }`
    fn pick(&mut self, t: &str, a: &str, fill: &Fill, pos: Pos) -> R<E> {
        // a value of a shape, written in capitals
        let n = format!("{t}::{a}");
        if self.c.index.contains_key(&n) {
            match fill {
                Fill::Tuple(v) => return self.call(&n, v, false, pos, None),
                Fill::None => return self.name(&n, pos, None),
                Fill::Named(_) => {}
            }
        }
        let (i, tag) = self.alternative(t, a, pos)?;
        let s = self.c.shapes[i].clone();
        let alt = &s.choice[tag];
        let names: Vec<&str> = alt.fields.clone().map(|k| s.short(k)).collect();
        let given: Vec<(String, &Expr)> = match fill {
            Fill::None => Vec::new(),
            Fill::Tuple(v) => v.iter().enumerate().map(|(k, e)| (k.to_string(), e)).collect(),
            Fill::Named(v) => v.iter().map(|(n, e)| (n.clone(), e)).collect(),
        };
        let form = if names.is_empty() { format!("{t}::{a}") } else if alt.tuple { format!("{t}::{a}({})", vec![".."; names.len()].join(", ")) } else { format!("{t}::{a} {{ {} }}", names.iter().map(|n| format!("{n}: ..")).collect::<Vec<_>>().join(", ")) };
        let fits = given.len() == names.len() && names.iter().all(|n| given.iter().any(|g| g.0 == *n));
        if !fits {
            return Err(Fail::new(pos, "K034", format!("`{t}::{a}` is not filled as it is declared"), if names.is_empty() { "it has no fields".to_string() } else { format!("its fields are: {}", names.join(", ")) }, form));
        }
        let mut pre = Vec::new();
        let mut got = Vec::new();
        // in the order written, as for a shape
        for (n, e) in &given {
            let k = alt.fields.start + names.iter().position(|x| x == n).unwrap();
            let t = &s.fields[k].1;
            let v = self.expr(e, Some(t))?;
            let v = self.fit(v, t, e.pos)?;
            let v = self.own(v);
            got.push(self.early(v, &mut pre));
        }
        let got = self.in_order(got, &mut pre);
        let mut got: HashMap<String, E> = given.into_iter().map(|x| x.0).zip(got).collect();
        let (mut out, mut how) = (vec![E::new(Type::Int, K::I(tag as i64))], vec![From::Given]);
        for (k, (_, t)) in s.fields.iter().enumerate().skip(1) {
            let mine = alt.fields.contains(&k);
            how.push(if mine { From::Given } else { From::Default });
            out.push(if mine { got.remove(s.short(k)).unwrap() } else { zero(t, &self.c.shapes) });
        }
        let e = E::new(Type::Shape(i), K::Shape(out, how));
        if s.json() {
            if a == "U64" {
                return Err(Fail::new(pos, "K034", "`Json::U64` cannot be made", "it only holds a number read from a file that is too large for int", "Json::Int(x)"));
            }
            let e = self.number(e, pos);
            return Ok(wrap(pre, e));
        }
        Ok(wrap(pre, e))
    }
    fn matched(&mut self, e: &Expr, arms: &[Arm], want: Option<&Type>, pos: Pos) -> R<E> {
        let mut pre = Vec::new();
        let e = self.subject(e, &mut pre)?;
        let mut tests = Vec::new();
        for a in arms {
            let (mut when, mut names) = (Vec::new(), Vec::new());
            self.test(&a.pat, e.clone(), a.pos, &mut when, &mut names)?;
            tests.push((when, names));
        }
        let rows = |n: usize| arms[..n].iter().filter(|a| a.guard.is_none()).map(|a| vec![&a.pat]).collect::<Vec<_>>();
        if let Some(m) = self.c.missing(&rows(arms.len()), std::slice::from_ref(&e.ty)) {
            let m = if m[0] == "_" { "any other value".into() } else { format!("`{}`", m[0]) };
            return Err(Fail::new(pos, "K044", format!("this match does not say what to do with {m}"), "every value needs an arm. An arm with `if` may let a value through", "add the arm, or `_ => ..` at the end"));
        }
        if let Some(n) = (1..arms.len()).find(|n| !self.c.used(&rows(*n), &[&arms[*n].pat], std::slice::from_ref(&e.ty))) {
            return Err(Fail::new(arms[n].pos, "K045", "this arm is never used", "the arms before it match every value it could. A small name in a pattern matches anything", "remove it, or correct the arm before it"));
        }
        // an arm that is only None learns its type from the others
        let mut order: Vec<usize> = (0..arms.len()).collect();
        if want.is_none() {
            order.sort_by_key(|k| matches!(arms[*k].body.last.as_ref().map(|e| &e.kind), Some(Kind::None)));
        }
        let mut want = want.cloned();
        let mut out: Vec<Option<(E, E)>> = arms.iter().map(|_| None).collect();
        for k in order {
            let (a, (mut when, names)) = (&arms[k], std::mem::take(&mut tests[k]));
            if let Some(g) = &a.guard {
                let mark = self.scope.len();
                let mut lets = Vec::new();
                for (p, e, pos) in &names {
                    self.bind(p, false, e.clone(), *pos, &mut lets)?;
                }
                let c = self.expr(g, Some(&Type::Bool))?;
                let c = self.fit(c, &Type::Bool, g.pos)?;
                self.scope.truncate(mark);
                when.push(wrap(lets, c));
            }
            let b = self.block(&a.body, want.as_ref(), names)?;
            if want.is_none() && !matches!(b.ty, Type::Unit | Type::Never) {
                want = Some(if let Type::Ref(t) = &b.ty { (**t).clone() } else { b.ty.clone() });
            }
            out[k] = Some((all_of(when, a.pos), b));
        }
        let mut out: Vec<(E, E)> = out.into_iter().flatten().collect();
        // `&T` only when every arm is
        if out.iter().any(|x| !matches!(x.1.ty, Type::Ref(_) | Type::Never)) {
            out = out.into_iter().map(|(w, b)| (w, look(b))).collect();
        }
        let ty = out.iter().map(|x| &x.1.ty).find(|t| **t != Type::Never).cloned().unwrap_or(Type::Never);
        let mut all: Option<E> = None;
        for ((when, b), a) in out.into_iter().zip(arms).rev() {
            let b = self.fit(b, &ty, a.body.last.as_ref().map_or(a.pos, |e| e.pos))?;
            let b = if matches!(ty, Type::Unit | Type::Never) { b } else { self.own(b) };
            // every value has an arm, so the last one needs no question
            all = Some(match all {
                None => b,
                Some(rest) => E::new(ty.clone(), K::If(Box::new(when), Box::new(b), Box::new(rest))),
            });
        }
        let Some(all) = all else {
            return Err(Fail::new(pos, "K044", "this match has no arms", "every value needs an arm", "add `_ => ..`"));
        };
        Ok(wrap(pre, all))
    }
    fn name(&mut self, n: &str, pos: Pos, want: Option<&Type>) -> R<E> {
        let n = self.path(n);
        match self.find(n) {
            Some(Bind::Local(i, _)) => return Ok(E::local(&self.locals[i].ty.clone(), i)),
            Some(Bind::Lambda(_)) => return Err(Fail::new(pos, "K035", format!("`{n}` is a |x| expression and cannot be used as a value"), "it can only be called", format!("call it: {n}(..)"))),
            None => {}
        }
        let f = |x: f32| Ok(E::new(Type::F32, K::F(x)));
        match n {
            "PI" => return f(std::f32::consts::PI),
            "TAU" => return f(std::f32::consts::TAU),
            "FRAC_PI_2" => return f(std::f32::consts::FRAC_PI_2),
            "SQRT_2" => return f(std::f32::consts::SQRT_2),
            "MAX" => return f(f32::MAX),
            "MIN" => return f(f32::MIN),
            "INFINITY" => return f(f32::INFINITY),
            _ => {}
        }
        if let Some(k) = self.c.index.get(n).copied() {
            let s = &self.c.sigs[k];
            if let Some(e) = s.constant.as_ref().filter(|_| !self.c.plain) {
                let t = s.ret.clone();
                let e = self.expr(&e.clone(), Some(&t))?;
                return self.fit(e, &t, pos);
            }
            if s.params.is_empty() {
                if let Some(r) = &self.reads {
                    if !r.iter().any(|x| x == n) {
                        let have = if r.is_empty() { format!("reads {n};") } else { format!("reads {}, {n};", r.join(", ")) };
                        return Err(Fail::new(pos, "K022", format!("`{}` reads the value `{n}` without declaring it", self.name), format!("without `{n}` in reads, a change to it would not trigger recomputing"), have));
                    }
                }
                return Ok(E::new(s.ret.clone(), K::Call(k, Vec::new())));
            }
            return Err(Fail::new(pos, "K036", format!("`{n}` takes parameters"), "it is named but not called", format!("call it: {n}(..)")));
        }
        let _ = want;
        self.unknown(n, pos, false)
    }
    /// Of `f32::max` only the last name counts, unless the shape in front has it
    fn path<'a>(&self, n: &'a str) -> &'a str {
        match n.split_once("::") {
            Some((_, last)) if !self.c.index.contains_key(n) && n != "Arc::new" => last,
            _ => n,
        }
    }
    fn dot(&mut self, a: E, n: &str, pos: Pos) -> R<E> {
        match a.ty.clone() {
            Type::Shape(i) => {
                let s = &self.c.shapes[i];
                // written by `traits` after it looked which alternative it is
                if let Some(k) = s.fields.iter().position(|f| f.0 == n && n.contains('.')) {
                    return Ok(E::new(s.fields[k].1.clone(), K::Field(Box::new(a), k)));
                }
                if s.opaque() {
                    return Err(opaque(pos, &s.name));
                }
                if let Some(a) = s.choice.iter().find(|a| a.fields.clone().any(|k| s.short(k) == n)).or(s.choice.first()) {
                    return Err(Fail::new(pos, "K005", format!("`{}` is a choice, so `{n}` may not be there", s.name), "only one of its alternatives has it", format!("match x {{ {}::{} {{ {n}, .. }} => .., _ => .. }}", s.name, a.name)));
                }
                match s.fields.iter().position(|f| f.0 == n) {
                    Some(k) => Ok(E::new(s.fields[k].1.clone(), K::Field(Box::new(a), k))),
                    None => {
                        let all: Vec<String> = s.fields.iter().map(|f| f.0.clone()).collect();
                        Err(Fail::new(pos, "K005", format!("`{}` has no field `{n}`", s.name), format!("its fields are: {}", all.join(", ")), near(n, &all).map_or("add the field to the shape".into(), |y| format!("did you mean `{y}`?"))))
                    }
                }
            }
            Type::V2 | Type::V3 => match VECS.iter().position(|v| *v == n).filter(|k| *k < a.ty.parts()) {
                Some(k) => Ok(E::new(Type::F32, K::Comp(Box::new(a), k))),
                None => Err(Fail::new(pos, "K005", format!("{} has no field `{n}`", self.say(&a.ty)), "the fields of v2 and v3 are x, y, z or [0], [1], [2]", "correct the field name")),
            },
            Type::Tuple(t) => match n.parse::<usize>() {
                Ok(k) if k < t.len() => Ok(E::new(t[k].clone(), K::Field(Box::new(a), k))),
                _ => Err(Fail::new(pos, "K005", format!("the tuple has no field `{n}`"), format!("its fields are 0..={}", t.len() - 1), "correct the number")),
            },
            Type::Opt(t) if matches!(*t, Type::Shape(_)) => Err(Fail::new(pos, "K030", format!("{} may be missing, so its fields cannot be read directly", self.say(&a.ty)), "check first that there is a value", "if let Some(v) = x { v.field } or unwrap(x).field")),
            t => Err(Fail::new(pos, "K005", format!("{} has no fields", self.say(&t)), "only shapes, v2, v3 and tuples have fields", format!("if this was meant as a call, write .{n}()"))),
        }
    }
    fn bin(&mut self, op: Op, a: &Expr, b: &Expr, pos: Pos, want: Option<&Type>) -> R<E> {
        if matches!(op, Op::And | Op::Or) {
            let ea = self.expr(a, Some(&Type::Bool))?;
            let ea = self.fit(ea, &Type::Bool, a.pos)?;
            let eb = self.expr(b, Some(&Type::Bool))?;
            let eb = self.fit(eb, &Type::Bool, b.pos)?;
            return Ok(E::new(Type::Bool, K::Bin(op, Box::new(ea), Box::new(eb), pos)));
        }
        let compare = matches!(op, Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne);
        // an integer literal becomes f32 if the other side is f32. None follows the other side too
        let lit = |e: &Expr| matches!(e.kind, Kind::Int(_) | Kind::None);
        let hint = if compare { None } else { want.filter(|t| matches!(t, Type::V2 | Type::V3 | Type::F32)) };
        let vec_lit = |e: &Expr| matches!(e.kind, Kind::List(_));
        let (mut ea, mut eb);
        let small = |t: &Type| matches!(t, Type::Small(_));
        if let Some(w) = want.filter(|t| !compare && (small(t) || **t == Type::F64) && literal(a) && literal(b)) {
            ea = self.expr(a, Some(w))?;
            eb = self.expr(b, Some(w))?;
        } else if lit(a) && !lit(b) {
            eb = self.expr(b, None)?;
            ea = self.expr(a, Some(if matches!(eb.ty, Type::Int | Type::Small(_) | Type::F64 | Type::Opt(_)) { &eb.ty } else { &Type::F32 }))?;
        } else {
            ea = self.expr(a, if vec_lit(a) { hint } else { None })?;
            let w = if lit(b) && matches!(ea.ty, Type::V2 | Type::V3) { Type::F32 } else { ea.ty.clone() };
            eb = self.expr(b, (lit(b) || vec_lit(b) || matches!(b.kind, Kind::Call(..)) || matches!((&b.kind, &w), (Kind::Fill(..), Type::Array(..)))).then_some(&w))?;
        }
        // a decimal literal is read as f64 if the other side is f64
        if ea.ty == Type::F64 && eb.ty != Type::F64 && literal(b) {
            eb = self.expr(b, Some(&Type::F64))?;
        } else if eb.ty == Type::F64 && ea.ty != Type::F64 && literal(a) {
            ea = self.expr(a, Some(&Type::F64))?;
        }
        // so is a negative number beside an i32
        if small(&ea.ty) && eb.ty == Type::Int && literal(b) {
            eb = self.expr(b, Some(&ea.ty))?;
        } else if small(&eb.ty) && ea.ty == Type::Int && literal(a) {
            ea = self.expr(a, Some(&eb.ty))?;
        }
        if ea.ty == Type::F32 && matches!(eb.k, K::I(_)) {
            eb = self.fit(eb, &Type::F32, b.pos)?;
        }
        if eb.ty == Type::F32 && matches!(ea.k, K::I(_)) {
            ea = self.fit(ea, &Type::F32, a.pos)?;
        }
        if ea.ty == Type::Str && op == Op::Add {
            if eb.ty != Type::Str {
                return Err(Fail::new(b.pos, "K030", format!("{} cannot be added to a string", self.say(&eb.ty)), "only a string can", "format!(\"{}{}\", a, b)"));
            }
            return Ok(E::new(Type::Str, K::Format("{}{}".into(), vec![ea, eb])));
        }
        let num = |t: &Type| matches!(t, Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::V2 | Type::V3);
        let ty = if compare {
            let ordered = matches!(op, Op::Lt | Op::Le | Op::Gt | Op::Ge);
            if ea.ty != eb.ty && !self.c.traits.is_empty() {
                eb = self.risen(eb, &ea.ty, b.pos);
                ea = self.risen(ea, &eb.ty, a.pos);
            }
            if ea.ty != eb.ty {
                let (t, p, w) = if ea.ty.whole() && !(eb.ty.whole() && small(&ea.ty)) { (&ea.ty, a.pos, &eb.ty) } else { (&eb.ty, b.pos, &ea.ty) };
                return self.wrong(p, t, w);
            }
            if ordered && !matches!(ea.ty, Type::Str | Type::Int | Type::Small(_) | Type::F32 | Type::F64) {
                return Err(Fail::new(pos, "K030", format!("{} cannot be ordered", self.say(&ea.ty)), "only numbers and strings can be compared this way", "to compare lengths, use length(v)"));
            }
            if ea.ty.outside(&self.c.shapes) {
                return Err(opaque(pos, &self.say(&ea.ty)));
            }
            Type::Bool
        } else {
            match (&ea.ty, &eb.ty) {
                (Type::F64, Type::F64) if op == Op::Rem => return self.wrong(pos, &Type::F64, &Type::F32),
                (x, y) if x == y && num(x) => x.clone(),
                (v @ (Type::V2 | Type::V3), Type::F32) if matches!(op, Op::Mul | Op::Div) => v.clone(),
                (Type::F32, v @ (Type::V2 | Type::V3)) if op == Op::Mul => v.clone(),
                (x, y) if small(x) && y.whole() => return self.wrong(a.pos, x, y),
                (x, y) if x.whole() && num(y) => return self.wrong(a.pos, x, y),
                (x, y) if small(y) && num(x) => return self.wrong(b.pos, y, &if *x == Type::F64 { Type::F64 } else { Type::F32 }),
                (x, Type::Int) if num(x) => return self.wrong(b.pos, &Type::Int, &if *x == Type::F32 { Type::F32 } else { x.clone() }),
                (x, y) => {
                    return Err(Fail::new(pos, "K030", format!("{} and {} cannot be combined like this", self.say(x), self.say(y)), "both sides must have the same type, or a vector is multiplied or divided by a number", "convert one side"));
                }
            }
        };
        Ok(E::new(ty, K::Bin(op, Box::new(ea), Box::new(eb), pos)))
    }
    fn bind(&mut self, p: &Pat, var: bool, e: E, pos: Pos, out: &mut Vec<S>) -> R<()> {
        match p {
            Pat::Name(n) => {
                let id = self.local(n.trim_end_matches('!'), e.ty.clone());
                let e = match e.k {
                    // put together out of places: the key and the value of a map
                    K::Tuple(v) => E::new(e.ty, K::Tuple(v.into_iter().map(|e| self.own(e)).collect())),
                    k => E::new(e.ty, k),
                };
                let e = if matches!(e.ty, Type::Ref(_)) {
                    e
                } else if e.through() && !e.ty.flat() && !var {
                    // the way there may be given another end later, so this name has its own
                    let e = lent(e, pos);
                    self.locals[id].ty = e.ty.clone();
                    e
                } else if e.place() && !e.ty.flat() && !var && !self.can_change(&e) {
                    self.locals[id].alias = Some(false);
                    e
                } else {
                    self.own(e)
                };
                out.push(S::Let(id, e));
                self.scope.push((n.clone(), Bind::Local(id, var)));
            }
            Pat::Tuple(v) => {
                let parts: Vec<E> = match &e.ty {
                    Type::Tuple(t) if t.len() == v.len() && matches!(&e.k, K::Tuple(x) if x.iter().all(E::place)) => {
                        let K::Tuple(x) = e.k else { unreachable!() };
                        x
                    }
                    Type::Tuple(t) if t.len() == v.len() => {
                        let t = t.clone();
                        let e = self.once(e, out);
                        t.into_iter().enumerate().map(|(k, t)| E::new(t, K::Field(Box::new(e.clone()), k))).collect()
                    }
                    t if matches!(t, Type::V2 | Type::V3) && t.parts() == v.len() => {
                        let e = self.once(e, out);
                        (0..v.len()).map(|k| E::new(Type::F32, K::Comp(Box::new(e.clone()), k))).collect()
                    }
                    t => return Err(Fail::new(pos, "K030", format!("{} names cannot take apart {}", v.len(), self.say(t)), "the tuple must have as many fields as there are names", "match the number of names")),
                };
                for (p, e) in v.iter().zip(parts) {
                    self.bind(p, var, e, pos, out)?;
                }
            }
            _ => return Err(Fail::new(pos, "K044", "this pattern does not fit every value", "only names and tuples of names always fit", "use `if let`, `let .. else` or `match`")),
        }
        Ok(())
    }
    fn block(&mut self, b: &Block, want: Option<&Type>, names: Names) -> R<E> {
        let mark = self.scope.len();
        let mut out = Vec::new();
        for (p, e, pos) in names {
            self.bind(&p, false, e, pos, &mut out)?;
        }
        let mut never = false;
        for s in &b.stmts {
            // a loop writes its own
            if !matches!(s.kind, Do::For(_)) {
                self.line(s.pos, &mut out);
            }
            never |= self.stmt(s, &mut out)?;
        }
        let last = match &b.last {
            Some(e) => {
                // a bare name must stay a place, so it gets no line
                if !matches!(e.kind, Kind::Gather(..)) && !out.is_empty() || matches!(e.kind, Kind::Call(..) | Kind::Bin(..) | Kind::Shape(..)) {
                    self.line(e.pos, &mut out);
                }
                let e = self.held(e, want)?;
                // places of values made inside are gone when the body ends
                let e = if matches!(e.ty, Type::Unit) {
                    out.push(S::Expr(e));
                    None
                } else {
                    Some(Box::new(self.own(e)))
                };
                e
            }
            None => None,
        };
        self.scope.truncate(mark);
        let ty = last.as_ref().map_or(if never { Type::Never } else { Type::Unit }, |e| if never { Type::Never } else { e.ty.clone() });
        if out.is_empty() {
            if let Some(e) = last {
                return Ok(*e);
            }
        }
        Ok(E::new(ty, K::Block(None, out, last)))
    }
    fn line(&self, pos: Pos, out: &mut Vec<S>) {
        if self.c.lines {
            out.push(S::Line(pos));
        }
    }
    /// Whether control never goes past this line
    fn stmt(&mut self, s: &Stmt, out: &mut Vec<S>) -> R<bool> {
        let pos = s.pos;
        match &s.kind {
            Do::Let(p, var, t, e) => {
                if let (Kind::Lambda(v, body), Pat::Name(n)) = (&e.kind, p) {
                    let l = Lambda { pass: Vec::new(), act: self.act, params: v.iter().map(|n| Param { name: n.clone(), ty: Ty::Name("any".into()), inout: false }).collect(), typed: false, ret: None, body: (**body).clone(), scope: self.scope.clone() };
                    self.scope.push((n.clone(), Bind::Lambda(Rc::new(l))));
                    return Ok(false);
                }
                let t = t.as_ref().map(|t| self.c.ty(t, pos)).transpose()?;
                // `let x = &y` only gives `y` another name
                let e = if let (Kind::Ref(x), Pat::Name(_), false, None) = (&e.kind, p, *var, &t) { x } else { e };
                let mut v = self.held(e, t.as_ref())?;
                if let Some(t) = &t {
                    v = self.fit(v, t, e.pos)?;
                }
                if v.ty == Type::Unit {
                    return Err(Fail::new(e.pos, "K031", "a name is given to something that has no value", "this expression gives nothing", "remove the let and keep the expression"));
                }
                let never = v.ty == Type::Never;
                if never {
                    out.push(S::Expr(v));
                    return Ok(true);
                }
                self.bind(p, *var, v, pos, out)?;
            }
            Do::LetElse(p, e, b) => {
                let (c, names) = self.cond(&Cond::Let(p.clone(), e.clone()), out)?;
                let b2 = self.block(b, None, Vec::new())?;
                if b2.ty != Type::Never {
                    return Err(Fail::new(pos, "K031", "`else` runs through to its end", "without a value the rest cannot continue", "end the else with continue, break or return"));
                }
                out.push(S::Expr(E::new(Type::Unit, K::If(Box::new(c), Box::new(E::unit()), Box::new(b2)))));
                for (p, e, pos) in names {
                    self.bind(&p, false, e, pos, out)?;
                }
            }
            Do::Set(p, op, v) => {
                if let Kind::At(a, _) = &p.kind {
                    if self.loose(a)? {
                        return Err(Fail::new(pos, "K037", "a part of a `Json` cannot be assigned to", "it may not have that part", "take it apart: match j { Json::Map(m) => { var m = m; m[\"key\"] = x; Json::Map(m) } other => other }"));
                    }
                }
                let place = self.held(p, None)?;
                if !place.place() {
                    return Err(Fail::new(pos, "K037", "this cannot be assigned to", "the left side must be a var or a part of one", "make it first with var x = .."));
                }
                if place.through() {
                    return Err(Fail::new(pos, "K037", "what a `&T` leads to cannot be changed", "others look at the same thing", "change it where it is held, or keep a copy: var x = clone(y)"));
                }
                if !self.can_change(&place) {
                    let n = place.root().map_or(String::new(), |r| self.locals[r].name.clone());
                    return Err(Fail::new(pos, "K037", format!("`{n}` cannot be changed"), "a let and a plain parameter never change", format!("make it with var {n} = .., or take the parameter as {n}: &mut T. For list items: for mut x in xs")));
                }
                if let (K::Key(m, k, _), None) = (&place.k, op) {
                    // like insert(&mut m, k, v)
                    let e = self.expr(v, Some(&place.ty))?;
                    let e = self.fit(e, &place.ty, v.pos)?;
                    let give = Type::Opt(Box::new(place.ty.clone()));
                    out.push(S::Expr(E::new(give, K::Map(Keyed::Insert, vec![(**m).clone(), self.own((**k).clone()), self.own(e)]))));
                    return Ok(false);
                }
                if let (Type::Str, Some(Op::Add)) = (&place.ty, op) {
                    let e = self.expr(v, Some(&Type::Str))?;
                    let e = self.fit(e, &Type::Str, v.pos)?;
                    out.push(S::Expr(E::new(Type::Unit, K::Append(Box::new(place), Box::new(e)))));
                    return Ok(false);
                }
                let e = match op {
                    None => self.expr(v, Some(&place.ty.clone()))?,
                    Some(op) => {
                        let v2 = self.expr(v, Some(if matches!(op, Op::Mul | Op::Div) && matches!(place.ty, Type::V2 | Type::V3) { &Type::F32 } else { &place.ty }))?;
                        if v2.ty == Type::Int && !place.ty.whole() {
                            return self.wrong(v.pos, &v2.ty, &Type::F32);
                        }
                        let ok = v2.ty == place.ty || (v2.ty == Type::F32 && matches!(place.ty, Type::V2 | Type::V3) && matches!(op, Op::Mul | Op::Div));
                        if !ok {
                            return self.wrong(v.pos, &v2.ty, &place.ty);
                        }
                        E::new(place.ty.clone(), K::Bin(*op, Box::new(place.clone()), Box::new(v2), pos))
                    }
                };
                let e = self.fit(e, &place.ty, v.pos)?;
                let e = self.own(e);
                out.push(S::Set(place, e));
            }
            Do::For(l) if l.par => return Err(Fail::new(pos, "K040", "`for par` only makes lists", "a plain loop works by changing something outside it", "let xs = [for par x in .. { .. }];")),
            Do::For(l) => {
                let mut body = Vec::new();
                self.looped(l, pos, out, &mut body, |f, body| {
                    let b = f.block(&l.body, None, Vec::new())?;
                    body.push(S::Expr(b));
                    Ok(())
                })?;
                if l.unroll {
                    let Some(S::Range(i, E { k: K::I(_), .. }, E { k: K::I(_), .. }, _)) = out.last() else {
                        return Err(Fail::new(pos, "K040", "the rounds of this loop cannot be written out", "their number must be known without running it", "loop over numbers written here, such as 0..4, or over an array"));
                    };
                    self.unroll.push(*i);
                }
            }
            Do::While(c, b) => {
                let endless = matches!(c, Cond::Yes(Expr { kind: Kind::Bool(true), .. }));
                let mut pre = Vec::new();
                let (c, names) = self.cond(c, &mut pre)?;
                let mark = self.scope.len();
                let body = self.block(b, None, names)?;
                self.scope.truncate(mark);
                if pre.is_empty() {
                    out.push(S::While(c, vec![S::Expr(body)]));
                } else {
                    let mut v = pre;
                    v.push(S::Expr(E::new(Type::Unit, K::If(Box::new(c), Box::new(E::unit()), Box::new(E::new(Type::Never, K::Block(None, vec![S::Break], None)))))));
                    v.push(S::Expr(body));
                    out.push(S::While(E::new(Type::Bool, K::B(true)), v));
                }
                let _ = endless;
            }
            Do::Break => {
                out.push(S::Break);
                return Ok(true);
            }
            Do::Continue => {
                out.push(S::Continue);
                return Ok(true);
            }
            Do::Return(e) => {
                let exit = self.exits.last().cloned();
                let want = exit.as_ref().map_or(Some(self.ret.clone()), |x| x.1.clone());
                let v = match e {
                    None => None,
                    Some(e) => {
                        let v = self.expr(e, want.as_ref())?;
                        let v = match &want {
                            Some(w) => self.fit(v, w, e.pos)?,
                            None => v,
                        };
                        Some(self.own(v))
                    }
                };
                match exit {
                    None => {
                        if v.is_none() && self.ret != Type::Unit {
                            return Err(Fail::new(pos, "K031", "return has no value", format!("`{}` must give {}", self.name, self.say(&self.ret)), "return value;"));
                        }
                        out.push(S::Return(v));
                    }
                    Some((l, t)) => {
                        if t.is_none() {
                            let n = self.exits.len();
                            self.exits[n - 1].1 = Some(v.as_ref().map_or(Type::Unit, |v| v.ty.clone()));
                        }
                        out.push(S::Leave(l, v));
                    }
                }
                return Ok(true);
            }
            Do::Must(e, say) => {
                let c = self.expr(e, Some(&Type::Bool))?;
                let c = self.fit(c, &Type::Bool, e.pos)?;
                let (mut c, mut show) = (c, Vec::new());
                self.sides(&mut c, &mut show, out);
                self.shown(&c, &mut show);
                for (n, b) in self.scope.iter().rev() {
                    if let Bind::Local(i, _) = b {
                        if show.len() < 14 && (self.locals[*i].ty.flat() || self.locals[*i].ty == Type::Str) && !show.iter().any(|s: &(String, E)| s.0 == *n) {
                            show.push((n.clone(), E::local(&self.locals[*i].ty, *i)));
                        }
                    }
                }
                out.push(S::Must(c, show, pos, say.clone()));
            }
            Do::Expr(e) => {
                let v = self.expr(e, None)?;
                let never = v.ty == Type::Never;
                out.push(S::Expr(v));
                return Ok(never);
            }
        }
        Ok(false)
    }
    /// In a check, a side that calls something is computed before it is compared, so that its value can be told
    fn sides(&mut self, c: &mut E, show: &mut Vec<(String, E)>, out: &mut Vec<S>) {
        // the text for people keeps the condition as it was written
        if self.c.plain || self.ret != Type::Unit || !self.exits.is_empty() { return; }
        let K::Bin(op, a, b, _) = &mut c.k else { return };
        if matches!(op, Op::And | Op::Or) || !a.ty.flat() || !b.ty.flat() || a.ty == Type::Never || b.ty == Type::Never || pure(a) && pure(b) { return; }
        for (n, e) in [("left", a), ("right", b)] {
            if matches!(e.k, K::F(_) | K::D(_) | K::I(_) | K::B(_) | K::S(_) | K::Local(_)) { continue; }
            let ty = e.ty.clone();
            let i = self.local(n, ty.clone());
            let v = std::mem::replace(&mut **e, E::local(&ty, i));
            show.push((n.into(), E::local(&ty, i)));
            out.push(S::Let(i, v));
        }
    }
    /// Both sides of a failed condition. Only those that give the same value when computed again
    fn shown(&self, c: &E, out: &mut Vec<(String, E)>) {
        if let K::Bin(op, a, b, _) = &c.k {
            if matches!(op, Op::And | Op::Or) {
                self.shown(a, out);
                self.shown(b, out);
            } else if (a.ty.flat() || a.ty == Type::Str) && pure(a) && pure(b) {
                for (n, e) in [("left", a), ("right", b)] {
                    if !matches!(e.k, K::F(_) | K::I(_) | K::Local(_) | K::S(_)) {
                        out.push((n.into(), (**e).clone()));
                    }
                }
            }
        }
    }
    fn looped(&mut self, l: &Loop, pos: Pos, out: &mut Vec<S>, body: &mut Vec<S>, fill: impl FnOnce(&mut Self, &mut Vec<S>) -> R<()>) -> R<()> {
        let mark = self.scope.len();
        let i = self.local("i", Type::Int);
        let at = E::local(&Type::Int, i);
        let start = out.len();
        let (a, b);
        // where the items of a map are taken, and its name
        let mut maps: Vec<(usize, Option<Id>)> = Vec::new();
        match &l.over {
            Over::Range(x, y, closed) => {
                let fa = self.expr(x, Some(&Type::Int))?;
                a = self.fit(fa, &Type::Int, x.pos)?;
                let e = self.expr(y, Some(&Type::Int))?;
                let e = self.fit(e, &Type::Int, y.pos)?;
                b = if *closed { E::new(Type::Int, K::Bin(Op::Add, Box::new(e), Box::new(E::new(Type::Int, K::I(1))), pos)) } else { e };
                let Pat::Name(n) = &l.pat else {
                    return Err(Fail::new(pos, "K030", "a range takes one name", "it gives one number at a time", "for i in a..b"));
                };
                self.locals[i].name.clone_from(n);
                self.scope.push((n.clone(), Bind::Local(i, false)));
            }
            Over::List(x) => {
                a = E::new(Type::Int, K::I(0));
                let (kind, lists): (&str, &[Expr]) = match &x.kind {
                    Kind::Call(f, v, _) if f == "enumerate" && v.len() == 1 => ("enumerate", v),
                    Kind::Call(f, v, _) if f == "zip" && v.len() == 2 => ("zip", v),
                    Kind::Call(f, v, _) if f == "keys" && v.len() == 1 && !self.c.index.contains_key(f) => ("keys", v),
                    Kind::Call(f, v, _) if f == "values" && v.len() == 1 && !self.c.index.contains_key(f) => ("values", v),
                    _ => ("", std::slice::from_ref(x)),
                };
                let mut got: Vec<E> = Vec::new();
                for x in lists {
                    let e = self.expr(x, None)?;
                    if let Type::Map(..) = e.ty {
                        if l.inout {
                            return Err(Fail::new(pos, "K037", "a loop over a map cannot change its values", "the map is looked at as it was before the loop", "for (k, v) in m { m[k] = ..; }"));
                        }
                        let m = self.once(e, out);
                        let list = Type::List(Box::new(m.ty.pair()));
                        let id = self.local("items", list.clone());
                        maps.push((out.len(), m.root()));
                        out.push(S::Let(id, E::new(list.clone(), K::Map(Keyed::Items, vec![m]))));
                        got.push(E::local(&list, id));
                        continue;
                    }
                    if ["keys", "values"].contains(&kind) {
                        return self.wrong(x.pos, &e.ty, &Type::Map(Box::new(Type::Str), Box::new(Type::Int)));
                    }
                    if e.ty.item().is_none() {
                        let mut w = Fail::new(x.pos, "K030", format!("{} cannot be looped over", self.say(&e.ty)), "for goes over a range, a list or an array", "for i in 0..n or for x in xs");
                        if e.ty == Type::Int {
                            w.fix = "for i in 0..n".into();
                        }
                        return Err(w);
                    }
                    got.push(self.once(e, out));
                }
                let n = got.iter().map(length).reduce(|a, b| E::new(Type::Int, if let (K::I(a), K::I(b)) = (&a.k, &b.k) { K::I(*a.min(b)) } else { K::Math(Math::IntMin, vec![a, b]) })).unwrap();
                b = n;
                let items: Vec<E> = got.iter().map(|e| {
                    let x = E::new(e.ty.item().unwrap().clone(), K::At(Box::new(e.clone()), Box::new(at.clone()), pos));
                    let K::Local(id) = e.k else { return x };
                    if !out.iter().any(|s| matches!(s, S::Let(i, E { k: K::Map(Keyed::Items, v), .. }) if *i == id && !matches!(&v[0].ty, Type::Map(_, v) if **v == Type::Unit))) {
                        return x;
                    }
                    // the key and the value lie in the map, so they are only pointed at
                    let Type::Tuple(t) = x.ty.clone() else { unreachable!() };
                    let mut v: Vec<E> = t.iter().enumerate().map(|(k, t)| E::new(t.clone(), K::Field(Box::new(x.clone()), k))).collect();
                    match kind { "keys" => v.swap_remove(0), "values" => v.swap_remove(1), _ => E::new(x.ty, K::Tuple(v)) }
                }).collect();
                if l.inout {
                    let Pat::Name(n) = &l.pat else {
                        return Err(Fail::new(pos, "K030", "a loop that changes items takes one name", "only for mut x in xs is allowed", "loop over indices and change xs[i]"));
                    };
                    let item = items.into_iter().next().unwrap();
                    if !self.can_change(&item) {
                        let r = item.root().map_or(String::new(), |r| self.locals[r].name.clone());
                        return Err(Fail::new(pos, "K037", format!("`{r}` cannot be changed"), "to change items in a loop, the list must be a var", format!("make it with var {r} = ..")));
                    }
                    let id = self.local(n, item.ty.clone());
                    self.locals[id].alias = Some(true);
                    self.locals[id].addressed = true;
                    body.push(S::Let(id, item));
                    self.scope.push((n.clone(), Bind::Local(id, true)));
                } else {
                    let mut parts = items;
                    if kind == "enumerate" {
                        parts.insert(0, at.clone());
                    }
                    if parts.len() == 1 {
                        let e = parts.pop().unwrap();
                        self.bind(&l.pat, false, e, pos, body)?;
                    } else {
                        let Pat::Tuple(v) = &l.pat else {
                            return Err(Fail::new(pos, "K030", format!("{kind} takes two names"), "it gives two values together", "for (a, b) in .."));
                        };
                        if v.len() != 2 {
                            return Err(Fail::new(pos, "K030", format!("{kind} takes two names"), "it gives two values together", "for (a, b) in .."));
                        }
                        for (p, e) in v.iter().zip(parts) {
                            self.bind(p, false, e, pos, body)?;
                        }
                    }
                }
            }
        }
        fill(self, body)?;
        self.scope.truncate(mark);
        // a map that the body changes is copied before the loop
        for (at, m) in maps.into_iter().rev().filter(|x| x.1.is_some_and(|m| touches(body, m))) {
            let S::Let(_, E { k: K::Map(_, v), .. }) = &mut out[at] else { unreachable!() };
            let id = self.local("before", v[0].ty.clone());
            let map = std::mem::replace(&mut v[0], E::local(&self.locals[id].ty, id));
            debug_assert_eq!(map.root(), m);
            out.insert(at, S::Let(id, E::new(map.ty.clone(), K::Copy(Box::new(map)))));
        }
        self.line(pos, out);
        // the list it goes over is made on this line too. What a watched loop is given is looked at where it loops, so the list does
        // not follow the line directly
        if self.c.lines && out.len() > start + 1 {
            let l = out.pop().unwrap();
            out.splice(start..start, [l, S::Expr(E::unit())]);
        }
        out.push(S::Range(i, a, b, std::mem::take(body)));
        Ok(())
    }
    fn gather(&mut self, g: Gather, l: &Loop, pos: Pos, want: Option<&Type>) -> R<E> {
        let mut out = Vec::new();
        let mut body = Vec::new();
        let elem = match g {
            Gather::List => match want {
                Some(Type::List(t) | Type::Array(t, _)) => Some((**t).clone()),
                _ => None,
            },
            Gather::Any | Gather::All | Gather::Count => Some(Type::Bool),
            Gather::Min | Gather::Max => Some(want.filter(|t| t.whole() || **t == Type::F64).cloned().unwrap_or(Type::F32)),
            Gather::Sum => want.cloned(),
            Gather::First => match want {
                Some(Type::Opt(t)) => Some((**t).clone()),
                _ => None,
            },
        };
        let array = want.filter(|t| g == Gather::List && matches!(t, Type::Array(..))).cloned();
        let acc = self.local("acc", Type::Unit);
        self.looped(l, pos, &mut out, &mut body, |f, body| {
            // the body of this for gives a value
            let v = f.block(&l.body, elem.as_ref(), Vec::new())?;
            let vpos = l.body.last.as_ref().map_or(pos, |e| e.pos);
            if matches!(v.ty, Type::Unit | Type::Never) {
                return Err(Fail::new(pos, "K031", "the body of a gathering for gives no value", "it must give one value each time round. Use continue to skip", "end the body with a value and no `;`"));
            }
            let v = match (&elem, g) {
                (Some(t), Gather::Any | Gather::All | Gather::Count | Gather::List | Gather::First) => f.fit(v, t, vpos)?,
                _ => v,
            };
            let num = match g {
                Gather::Sum => matches!(v.ty, Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::V2 | Type::V3),
                Gather::Min | Gather::Max => matches!(v.ty, Type::Int | Type::Small(_) | Type::F32 | Type::F64),
                _ => true,
            };
            if !num {
                return f.wrong(vpos, &v.ty, &Type::F32);
            }
            let vt = v.ty.clone();
            let ty = match g {
                Gather::List => array.clone().unwrap_or(Type::List(Box::new(vt.clone()))),
                Gather::Any | Gather::All => Type::Bool,
                Gather::Count => Type::Int,
                Gather::First => Type::Opt(Box::new(vt.clone())),
                _ => vt.clone(),
            };
            f.locals[acc].ty = ty.clone();
            let a = E::local(&ty, acc);
            let set = |v: E| S::Set(a.clone(), v);
            let int = vt.whole();
            match g {
                Gather::List if array.is_some() => {
                    let to = E::new(vt, K::At(Box::new(a.clone()), Box::new(E::new(Type::Int, K::I(0))), pos));
                    body.push(S::Set(to, f.own(v)));
                }
                Gather::List => body.push(S::Expr(E::new(Type::Unit, K::Push(Box::new(a.clone()), Box::new(f.own(v)))))),
                Gather::Any | Gather::All => {
                    let hit = if g == Gather::Any { v } else { E::new(Type::Bool, K::Not(Box::new(v))) };
                    let stop = E::new(Type::Never, K::Block(None, vec![set(E::new(Type::Bool, K::B(g == Gather::Any))), S::Break], None));
                    body.push(S::Expr(E::new(Type::Unit, K::If(Box::new(hit), Box::new(stop), Box::new(E::unit())))));
                }
                Gather::Count => {
                    let more = E::new(Type::Unit, K::Block(None, vec![set(E::new(Type::Int, K::Bin(Op::Add, Box::new(a.clone()), Box::new(E::new(Type::Int, K::I(1))), pos)))], None));
                    body.push(S::Expr(E::new(Type::Unit, K::If(Box::new(v), Box::new(more), Box::new(E::unit())))));
                }
                Gather::Sum => body.push(set(E::new(vt, K::Bin(Op::Add, Box::new(a.clone()), Box::new(v), pos)))),
                Gather::Min | Gather::Max => {
                    let m = match (g, int) {
                        (Gather::Min, false) => Math::Min,
                        (Gather::Max, false) => Math::Max,
                        (Gather::Min, true) => Math::IntMin,
                        _ => Math::IntMax,
                    };
                    body.push(set(E::new(vt, K::Math(m, vec![a.clone(), v]))));
                }
                Gather::First => {
                    let v = f.own(v);
                    body.push(set(E::new(ty.clone(), K::Some(Box::new(v)))));
                    body.push(S::Break);
                }
            }
            Ok(())
        })?;
        if let Some(t) = &array {
            return self.arrayed(t, acc, out, l.par, pos);
        }
        let Some(S::Range(i, _, _, b)) = out.last() else { unreachable!() };
        let acts = (l.par || self.c.lines) && self.c.acts(&E::new(Type::Unit, K::Block(None, b.clone(), None)));
        if self.c.lines && !l.par && !acts && g == Gather::List && self.outer(b, acc).is_none() {
            self.could.push(*i);
        }
        if l.par {
            if let (Gather::List, Some(n)) = (g, self.outer(b, acc)) {
                return Err(Fail::new(pos, "K040", format!("`for par` {n}"), "the items are computed at the same time, so one must not depend on what another did", "give back what the item adds, and put it together after the loop"));
            }
            if acts {
                return Err(Fail::new(pos, "K040", "`for par` uses files or the clock", "the items are computed at the same time, in no order, and an act may depend on what another did", "read everything first with a plain loop, compute with `for par`, then write"));
            }
            if g != Gather::List {
                return Err(Fail::new(pos, "K040", "`for par` only makes lists", "adding up at the same time would depend on the order", "make a list with [for par ..], then gather it with a plain for"));
            }
            self.pars.push((*i, acc));
        }
        let ty = self.locals[acc].ty.clone();
        let start = match (g, &ty) {
            (Gather::List, _) => K::List(Vec::new()),
            (Gather::Any, _) => K::B(false),
            (Gather::All, _) => K::B(true),
            (Gather::First, _) => K::None,
            (Gather::Min, t) if t.whole() => K::I(t.ends().1),
            (Gather::Max, t) if t.whole() => K::I(t.ends().0),
            (Gather::Min, Type::F64) => K::D(f64::MAX),
            (Gather::Max, Type::F64) => K::D(f64::MIN),
            (Gather::Min, _) => K::F(f32::MAX),
            (Gather::Max, _) => K::F(f32::MIN),
            (_, t) if t.whole() => K::I(0),
            (_, Type::F32) => K::F(0.0),
            (_, Type::F64) => K::D(0.0),
            (_, t) => K::Vec(vec![E::new(Type::F32, K::F(0.0)); t.parts()]),
        };
        let mut all = vec![S::Let(acc, E::new(ty.clone(), start))];
        all.extend(out);
        Ok(E::new(ty.clone(), K::Block(None, all, Some(Box::new(E::local(&ty, acc))))))
    }
    /// `[for i in 0..n { .. }]` where an array is wanted: the item of every round has its place, so the rounds must be as many as the items
    fn arrayed(&mut self, t: &Type, acc: Id, mut out: Vec<S>, par: bool, pos: Pos) -> R<E> {
        let Type::Array(item, n) = t else { unreachable!() };
        let no = |what: &str, why: &str, fix: String| Err(Fail::new(pos, "K047", format!("{what} {}", self.say(t)), why, fix));
        let Some(S::Range(i, E { k: K::I(from), .. }, E { k: K::I(to), .. }, body)) = out.last_mut() else {
            return no("the number of rounds is not known here, so this cannot make", "the length is a part of the type", format!("loop over 0..{n} or over an array"));
        };
        if to.wrapping_sub(*from) != *n as i64 {
            return no(&format!("{} rounds cannot make", (*to - *from).max(0)), "the length is a part of the type", format!("loop over 0..{n}"));
        }
        let all = E::new(Type::Unit, K::Block(None, std::mem::take(body), None));
        if par || stops(&all, false) || stops(&all, true) || item.outside(&self.c.shapes) {
            return no("this loop cannot make", "every round must give its item: no `continue`, `break`, `for par` or outside things", "make a list and copy it, or give a value for the skipped rounds".into());
        }
        let K::Block(_, mut v, _) = all.k else { unreachable!() };
        let Some(S::Set(E { k: K::At(_, at, _), .. }, _)) = v.last_mut() else { unreachable!("the last line sets the item") };
        let count = E::local(&Type::Int, *i);
        **at = if *from == 0 { count } else { E::new(Type::Int, K::Bin(Op::Sub, Box::new(count), Box::new(E::new(Type::Int, K::I(*from))), pos)) };
        *body = v;
        let mut lines = vec![S::Let(acc, zero(t, &self.c.shapes))];
        lines.extend(out);
        Ok(E::new(t.clone(), K::Block(None, lines, Some(Box::new(E::local(t, acc))))))
    }
    /// `par(a, b, c)`: different things at the same time, as a tuple. It is `[for par i in 0..3 { .. }]` of tuples with one place filled
    fn together(&mut self, args: &[Expr], pos: Pos, want: Option<&Type>) -> R<E> {
        if args.len() < 2 {
            return Err(Fail::new(pos, "K036", format!("`par` is given {} argument(s)", args.len()), "it computes two or more different things at the same time", "par(a, b), or [for par x in xs { .. }] for the items of a list"));
        }
        let acc = self.local(SIDES, Type::Unit);
        let round = self.local("i", Type::Int);
        let mut made = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let want = match want { Some(Type::Tuple(t)) if t.len() == args.len() => Some(&t[k]), _ => None };
            let e = self.expr(a, want)?;
            if matches!(e.ty, Type::Unit | Type::Never) {
                return Err(Fail::new(a.pos, "K031", "this gives no value", "`par` puts together what its parts give", "give back what it makes"));
            }
            let body = [S::Expr(e.clone())];
            if let Some(n) = self.outer(&body, acc) {
                return Err(Fail::new(a.pos, "K040", format!("a part of `par` {n}"), "the parts are computed at the same time, so one must not depend on what another did", "give back what this part makes, and put it together afterwards"));
            }
            if self.c.acts(&e) {
                return Err(Fail::new(a.pos, "K040", "a part of `par` uses files or the clock", "the parts are computed at the same time, in no order, and an act may depend on what another did", "read everything first, compute with `par`, then write"));
            }
            made.push(self.own(e));
        }
        let types: Vec<Type> = made.iter().map(|e| e.ty.clone()).collect();
        let row = Type::Tuple(types.iter().map(|t| Type::Opt(Box::new(t.clone()))).collect());
        let list = Type::List(Box::new(row.clone()));
        let n = made.len();
        self.locals[acc].ty = list.clone();
        self.pars.push((round, acc));
        let int = |k: usize| E::new(Type::Int, K::I(k as i64));
        let mut one: Option<E> = None;
        for (k, e) in made.into_iter().enumerate().rev() {
            let mut e = Some(e);
            let v = types.iter().enumerate().map(|(j, t)| E::new(Type::Opt(Box::new(t.clone())), if j == k { K::Some(Box::new(e.take().unwrap())) } else { K::None })).collect();
            let this = E::new(row.clone(), K::Tuple(v));
            one = Some(match one {
                None => this,
                Some(rest) => E::new(row.clone(), K::If(Box::new(E::new(Type::Bool, K::Bin(Op::Eq, Box::new(E::local(&Type::Int, round)), Box::new(int(k)), pos))), Box::new(this), Box::new(rest))),
            });
        }
        let all = E::local(&list, acc);
        let push = S::Expr(E::new(Type::Unit, K::Push(Box::new(all.clone()), Box::new(one.unwrap()))));
        let parts = types.iter().enumerate().map(|(k, t)| {
            let at = E::new(row.clone(), K::At(Box::new(all.clone()), Box::new(int(k)), pos));
            let some = E::new(Type::Opt(Box::new(t.clone())), K::Field(Box::new(at), k));
            self.own(E::new(t.clone(), K::Unwrap(Box::new(some), pos)))
        }).collect();
        Ok(E::new(Type::Tuple(types.clone()), K::Block(None, vec![S::Let(acc, E::new(list, K::List(Vec::new()))), S::Range(round, int(0), int(n), vec![push])], Some(Box::new(E::new(Type::Tuple(types), K::Tuple(parts)))))))
    }
    /// What the body of a `for par` does to something made before it (the list `acc` is its own)
    fn outer(&self, body: &[S], acc: Id) -> Option<String> {
        let mut bad = None;
        let (mut left, mut inside) = (Vec::new(), Vec::new());
        let changes = |e: &E, bad: &mut Option<String>| if let Some(i) = e.root().filter(|i| *i < acc) {
            *bad = Some(format!("changes `{}`", self.locals[i].name));
        };
        let body = E::new(Type::Unit, K::Block(None, body.to_vec(), None));
        walk(&body, &mut |s| match s {
            S::Set(a, _) => changes(a, &mut bad),
            S::Let(i, e) if self.locals[*i].alias == Some(true) => changes(e, &mut bad),
            S::Return(_) => bad = Some("returns from the middle".into()),
            S::Leave(l, _) => left.push(*l),
            _ => {}
        });
        each(&body, &mut |e| {
            e.changed().iter().for_each(|a| changes(a, &mut bad));
            if let K::Block(Some(l), ..) = &e.k {
                inside.push(*l);
            }
        });
        // a `return` in a value written in place of its call leaves by a label
        if left.iter().any(|l| !inside.contains(l)) {
            bad = Some("returns from the middle".into());
        }
        if stops(&body, false) {
            bad = Some("stops at one item".into());
        }
        bad
    }
    /// Inlines the body at the call
    fn inline(&mut self, l: &Rc<Lambda>, name: &str, args: &[Expr], pos: Pos) -> R<E> {
        if l.act && l.typed {
            self.may(name, pos)?;
        }
        if args.len() != l.params.len() {
            return Err(Fail::new(pos, "K036", format!("`{name}` is given {} argument(s)", args.len()), format!("it takes {}: {}", l.params.len(), l.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(", ")), "match the count"));
        }
        if self.depth > 24 {
            return Err(Fail::new(pos, "K038", format!("`{name}` calls itself"), "|x| expressions and small values are inlined where they are called, so they cannot recurse", "use a loop"));
        }
        let mut out = Vec::new();
        let mut inner = l.scope.clone();
        // what this call may change. Another argument that reads the same thing is a copy from before the change
        let mut lent = Vec::new();
        // places to change are taken last, after everything that is only read
        let mut late = Vec::new();
        for a in args.iter().filter(|a| matches!(a.kind, Kind::Mut(_))) {
            lent.extend(self.lend(a, None)?.root());
        }
        // in `clamp(x, 0.0, 1.0)` the numbers are as wide as x
        let mut wide = false;
        for (n, (p, a)) in l.params.iter().zip(args).enumerate() {
            let mut t = if l.typed && p.ty != Ty::Name("any".into()) { Some(self.c.ty(&p.ty, pos)?) } else { (wide && literal(a)).then_some(Type::F64) };
            if let Some(shape) = t.as_ref().filter(|_| l.pass.get(n) == Some(&true)).and_then(|t| self.shaped(a, t)) {
                t = Some(shape);
            }
            // a |x| expression can change an argument if the caller writes &mut
            if p.inout || (!l.typed && matches!(a.kind, Kind::Mut(_))) {
                let e = self.lend(a, t.as_ref())?;
                if let K::Local(i) = e.k {
                    inner.push((p.name.clone(), Bind::Local(i, true)));
                    continue;
                }
                let id = self.local(&p.name, e.ty.clone());
                self.locals[id].alias = Some(true);
                self.locals[id].addressed = true;
                late.push(S::Let(id, e));
                inner.push((p.name.clone(), Bind::Local(id, true)));
                continue;
            }
            if let Kind::Lambda(v, body) = &a.kind {
                let l = Lambda { pass: Vec::new(), act: self.act, params: v.iter().map(|n| Param { name: n.clone(), ty: Ty::Name("any".into()), inout: false }).collect(), typed: false, ret: None, body: (**body).clone(), scope: self.scope.clone() };
                inner.push((p.name.clone(), Bind::Lambda(Rc::new(l))));
                continue;
            }
            // a named |x| expression can be passed on too: this is how a tactic is plugged into an expression
            if let Kind::Name(n) = &a.kind {
                if let Some(Bind::Lambda(l)) = self.find(n) {
                    inner.push((p.name.clone(), Bind::Lambda(l)));
                    continue;
                }
            }
            let e = self.expr(a, t.as_ref())?;
            let e = if let Some(t) = &t { self.fit(e, t, a.pos)? } else { e };
            wide |= l.typed && t.is_none() && e.ty == Type::F64;
            if let K::Local(i) = e.k {
                if !self.can_change(&e) {
                    inner.push((p.name.clone(), Bind::Local(i, false)));
                    continue;
                }
            }
            let id = self.local(&p.name, e.ty.clone());
            // outer values do not change while the body runs, so they are referred to directly
            let e = if e.through() && !e.ty.flat() {
                let e = self::lent(e, a.pos);
                self.locals[id].ty = e.ty.clone();
                e
            } else if e.place() && !e.ty.flat() && !e.root().is_some_and(|r| lent.contains(&r)) {
                self.locals[id].alias = Some(false);
                e
            } else {
                self.own(e)
            };
            out.push(S::Let(id, e));
            inner.push((p.name.clone(), Bind::Local(id, false)));
        }
        out.append(&mut late);
        let outer = std::mem::replace(&mut self.scope, inner);
        let label = self.labels;
        self.labels += 1;
        self.exits.push((label, l.ret.clone()));
        self.depth += 1;
        // a value stays one inside an act, and a |x| expression may do what the place where it was written may
        let act = std::mem::replace(&mut self.act, l.act);
        let by = l.typed.then(|| std::mem::replace(&mut self.name, name.into()));
        let v = self.held(&l.body, l.ret.as_ref());
        self.act = act;
        if let Some(n) = by {
            self.name = n;
        }
        self.depth -= 1;
        let (_, left) = self.exits.pop().unwrap();
        self.scope = outer;
        let mut v = v?;
        let ret = l.ret.clone().or(left.clone());
        if let Some(t) = &ret {
            if v.ty != Type::Never && *t != Type::Unit {
                v = self.fit(v, t, l.body.pos)?;
            }
        }
        let used = left.is_some() && leaves(&v, label);
        let ty = if v.ty == Type::Never { ret.unwrap_or(Type::Never) } else { v.ty.clone() };
        if !used && out.is_empty() {
            return Ok(v);
        }
        let v = self.own(v);
        if ty == Type::Unit || v.ty == Type::Never {
            out.push(S::Expr(v));
            return Ok(E::new(ty, K::Block(used.then_some(label), out, None)));
        }
        Ok(E::new(ty, K::Block(used.then_some(label), out, Some(Box::new(v)))))
    }
    /// `e` is a call written out. If all types in it are simple, a call of the value made for these types
    fn made(&mut self, l: &Rc<Lambda>, f: &str, args: &[Expr], pos: Pos, e: E) -> R<E> {
        let simple = |t: &Type| t.whole() || matches!(t, Type::Bool | Type::F32 | Type::F64 | Type::V2 | Type::V3);
        if !simple(&e.ty) || l.params.iter().any(|p| p.inout) || args.iter().any(|a| matches!(a.kind, Kind::Lambda(..) | Kind::Mut(_)) || matches!(&a.kind, Kind::Name(n) if matches!(self.find(n), Some(Bind::Lambda(_))))) {
            return Ok(e);
        }
        let mut v = Vec::new();
        let mut wide = false;
        for (p, a) in l.params.iter().zip(args) {
            let t = if p.ty != Ty::Name("any".into()) { Some(self.c.ty(&p.ty, pos)?) } else { (wide && literal(a)).then_some(Type::F64) };
            let x = self.expr(a, t.as_ref())?;
            wide |= t.is_none() && x.ty == Type::F64;
            v.push(if let Some(t) = &t { self.fit(x, t, a.pos)? } else { x });
        }
        if !v.iter().all(|x| simple(&x.ty)) {
            return Ok(e);
        }
        let types: Vec<(Type, bool)> = v.iter().map(|x| (x.ty.clone(), false)).collect();
        let mut made = self.c.made.borrow_mut();
        let k = made.iter().position(|m| m.of == f && m.params == types && m.ret == e.ty).unwrap_or_else(|| {
            let mut name = format!("{f}.:{}", self.say(&types[0].0));
            while made.iter().any(|m| m.name == name) { name.push('x'); }
            made.push(Made { of: f.into(), name, lambda: l.clone(), params: types, ret: e.ty.clone() });
            made.len() - 1
        });
        Ok(E::new(e.ty, K::Call(self.c.known + k, v)))
    }
    /// The type of what a method is called on, or of an argument, if it can be told
    fn seen(&mut self, x: &Expr) -> Option<Type> {
        let t = match &x.kind {
            Kind::Mut(a) | Kind::Ref(a) => self.seen(a)?,
            Kind::Name(n) => match self.find(n)? {
                Bind::Local(i, _) => self.locals[i].ty.clone(),
                Bind::Lambda(_) => return None,
            },
            // without this, a chain of calls would be read twice at every link
            Kind::Call(f, v, _) if self.c.methods.contains(f) => {
                let k = self.method(f, v)?;
                self.c.sigs[k].ret.clone()
            }
            _ => self.held(x, None).ok()?.ty,
        };
        let t = if let Type::Ref(t) = t { *t } else { t };
        Some(if let Type::Arc(t) = t { *t } else { t })
    }
    /// The value behind `x.f(..)`: what `x` is says which
    fn method(&mut self, f: &str, args: &[Expr]) -> Option<usize> {
        if !self.c.methods.contains(f) {
            return None;
        }
        let Type::Shape(i) = self.seen(args.first()?)? else { return None };
        let n = &self.c.shapes[i].name;
        self.c.index.get(&format!("{n}::{f}")).or_else(|| self.c.index.get(&format!("{n}.{f}")).filter(|_| self.c.traits.contains_key(&i))).copied()
    }
    /// The type of an argument that is one of the shapes of the trait wanted
    fn shaped(&mut self, a: &Expr, want: &Type) -> Option<Type> {
        self.c.of_trait(want)?;
        let t = self.seen(a)?;
        self.c.stands(&t, want).map(|_| if let Type::Ref(_) = want { Type::Ref(Box::new(t)) } else { t })
    }
    /// The place to pass as `&mut x`
    fn lend(&mut self, a: &Expr, t: Option<&Type>) -> R<E> {
        let inner = if let Kind::Mut(x) = &a.kind { x } else { a };
        let mut e = self.held(inner, None)?;
        if !matches!(t, Some(Type::Ref(_))) {
            e = look(e);
        }
        if !e.place() {
            return Err(Fail::new(a.pos, "K037", "this is not something that can be changed", "this parameter changes the caller's value", "make it with var x = .. and pass &mut x"));
        }
        if !self.can_change(&e) {
            if e.through() {
                return Err(Fail::new(a.pos, "K037", "what a `&T` leads to cannot be changed", "others look at the same thing", "change it where it is held, or keep a copy: var x = clone(y)"));
            }
            let n = e.root().map_or(String::new(), |r| self.locals[r].name.clone());
            return Err(Fail::new(a.pos, "K037", format!("`{n}` cannot be changed"), "a let and a plain parameter never change", format!("make it with var {n} = .., or take the parameter as {n}: &mut T")));
        }
        if let Some(t) = t {
            if e.ty != *t {
                return self.wrong(a.pos, &e.ty, t);
            }
        }
        if let Some(r) = e.root() {
            self.locals[r].addressed = true;
        }
        Ok(e)
    }
    fn call(&mut self, f: &str, args: &[Expr], dot: bool, pos: Pos, want: Option<&Type>) -> R<E> {
        let f = self.path(f);
        if let Some(b) = self.find(f) {
            if let Bind::Lambda(l) = b {
                return self.inline(&l, f, args, pos);
            }
            if !dot {
                return Err(Fail::new(pos, "K036", format!("`{f}` cannot be called"), format!("`{f}` is a value of type {}", if let Bind::Local(i, _) = b { self.say(&self.locals[i].ty.clone()) } else { String::new() }), "if the names clash, rename the value"));
            }
        }
        if let Some(k) = self.method(f, args) {
            let mut args = args.to_vec();
            // `x.f()` lends `x` for the change by itself
            if self.c.sigs[k].params.first().is_some_and(|p| p.1) && !matches!(args[0].kind, Kind::Mut(_)) {
                args[0] = Expr { pos: args[0].pos, kind: Kind::Mut(Box::new(args[0].clone())) };
            }
            return self.direct(k, f, &args, pos);
        }
        // `x.truth(..)` calls one particular way
        if let (true, Some(Kind::Name(v))) = (dot, args.first().map(|a| &a.kind)) {
            if self.find(v).is_none() {
                if let Some(k) = self.c.index.get(&format!("{v}.{f}")).copied() {
                    return self.invoke(k, &format!("{v}.{f}"), &args[1..], pos);
                }
            }
        }
        if let Some(k) = self.c.index.get(f).copied() {
            return self.direct(k, f, args, pos);
        }
        self.builtin(f, args, pos, want)
    }
    /// A call of a value of the program, written out if it is small
    fn direct(&mut self, k: usize, f: &str, args: &[Expr], pos: Pos) -> R<E> {
        // an answer that borrows from something made for this call needs it to stay until the end of the line, so it is not written out
        let lends = self.c.sigs[k].inline.is_some() && self.c.sigs[k].ret.borrows(&self.c.shapes) && self.c.sigs[k].params.iter().all(|p| p.0 != Type::Unit && !p.1) && args.len() == self.c.sigs[k].params.len();
        if lends && !args.iter().any(|a| matches!(a.kind, Kind::Lambda(..))) {
            let types: Vec<Type> = self.c.sigs[k].params.iter().map(|p| p.0.clone()).collect();
            for (a, t) in args.iter().zip(&types) {
                let e = self.expr(a, Some(t))?;
                if !e.place() && !e.ty.flat() && !matches!(e.k, K::S(_)) {
                    return self.invoke(k, f, args, pos);
                }
            }
        }
        if let Some(l) = self.c.sigs[k].inline.clone() {
            let e = self.inline(&l, f, args, pos)?;
            return if self.c.plain { self.made(&l, f, args, pos, e) } else { Ok(e) };
        }
        self.invoke(k, f, args, pos)
    }
    /// Whether files and the clock may be used here
    fn may(&self, f: &str, pos: Pos) -> R<()> {
        if self.act {
            return Ok(());
        }
        Err(Fail::new(pos, "K057", format!("`{}` is a value, and `{f}` uses something outside the program", self.name), "a value gives the same answer for the same arguments, so that it can be kept, skipped and played back. Files and the clock may only be used in an act", format!("write `act {}(..)`, or read first in an act and give what was read to the value", self.name)))
    }
    fn invoke(&mut self, k: usize, f: &str, args: &[Expr], pos: Pos) -> R<E> {
        let (mut params, ret) = (self.c.sigs[k].params.clone(), self.c.sigs[k].ret.clone());
        if self.c.sigs[k].act {
            self.may(f, pos)?;
        }
        let unseen = self.c.unseen.contains(&k);
        if unseen {
            params.clear();
        }
        if args.len() != params.len() {
            let say: Vec<String> = params.iter().map(|p| format!("{}{}", if p.1 { "&mut " } else { "" }, self.say(&p.0))).collect();
            return Err(Fail::new(pos, "K036", format!("`{f}` is given {} argument(s)", args.len()), format!("it takes {}: {}", params.len(), say.join(", ")), "match the count"));
        }
        let mut k = k;
        if let Some(l) = self.c.sigs[k].open.clone() {
            let mut names = String::new();
            for (n, a) in args.iter().enumerate().filter(|(n, _)| l.pass[*n]) {
                if let Some(t) = self.shaped(a, &params[n].0) {
                    names += &format!(".{}", self.say(if let Type::Ref(t) = &t { t } else { &t }));
                    params[n].0 = t;
                }
            }
            if !names.is_empty() {
                let mut made = self.c.made.borrow_mut();
                let at = made.iter().position(|m| m.of == f && m.params == params).unwrap_or_else(|| {
                    made.push(Made { of: f.into(), name: format!("{f}{names}"), lambda: l.clone(), params: params.clone(), ret: ret.clone() });
                    made.len() - 1
                });
                k = self.c.known + at;
            }
        }
        let mut v = Vec::new();
        for (a, (t, inout)) in args.iter().zip(&params) {
            v.push(if *inout {
                let e = self.lend(a, Some(t))?;
                E::new(t.clone(), K::Mut(Box::new(e)))
            } else {
                if let Kind::Mut(_) = &a.kind {
                    return Err(Fail::new(a.pos, "K037", format!("`{f}` does not change this argument"), "the parameter is not declared &mut", "remove &mut, or declare the parameter as x: &mut T"));
                }
                let e = self.expr(a, Some(t))?;
                self.fit(e, t, a.pos)?
            });
        }
        if unseen {
            v.push(E::new(Type::Int, K::I(0)));
        }
        Ok(E::new(ret, K::Call(k, v)))
    }
    /// `read_toml(text)`, `write_json(x)` and the like
    fn data(&mut self, d: Data, f: &str, a: &Expr, pos: Pos, want: Option<&Type>) -> R<E> {
        let shapes = &self.c.shapes;
        let json = self.c.shape_ix.get("Json").map(|i| Type::Shape(*i));
        if json.is_none() && matches!(d, Data::ToJson | Data::FromJson) { return self.unknown(f, pos, true); }
        let json = json.unwrap_or(Type::Never);
        let from = if d == Data::FromJson { json.clone() } else { Type::Str };
        let (x, held, ret) = if d.reads() {
            let Some(t @ Type::Shape(i)) = want.filter(|t| matches!(t, Type::Shape(i) if shapes[*i].tried())) else {
                return Err(Fail::new(pos, "K032", format!("{f} does not know what to read"), "the type wanted here says what the text holds, and reading may fail", format!("let x: T! = {f}(text); or, in a value that gives `T!`, let x: T = {f}(text)?;")));
            };
            let x = self.expr(a, Some(&from))?;
            let held = shapes[*i].fields[1].1.clone();
            if held.borrows(shapes) {
                return Err(Fail::new(pos, "K051", format!("{} cannot be read", self.say(&held)), "it borrows, and what is read has nowhere to borrow from", "read a shape that holds the values themselves"));
            }
            (self.fit(x, &from, a.pos)?, held, t.clone())
        } else {
            let x = self.expr(a, None)?;
            let t = x.ty.clone();
            if d == Data::ToJson {
                if let Some(e) = self.loosened(&x, pos)? {
                    return Ok(e);
                }
            }
            let ret = if d == Data::ToJson { json } else if d == Data::WriteToml { Type::Shape(self.c.shape_ix["str!"]) } else { Type::Str };
            (x, t, ret)
        };
        let shapes = &self.c.shapes;
        if let Err((what, why, fix)) = crate::serial::can(&held, shapes) {
            return Err(Fail::new(a.pos, "K051", what, why, fix));
        }
        let mut v = vec![x];
        for (i, k) in crate::serial::given(&held, shapes) {
            v.push(self.name(&format!("{}.{}", shapes[i].name, shapes[i].fields[k].0), pos, None)?);
        }
        Ok(E::new(ret, K::Data(d, v)))
    }
    fn builtin(&mut self, f: &str, args: &[Expr], pos: Pos, want: Option<&Type>) -> R<E> {
        if let ("Arc::new", [a]) = (f, args) {
            let want = want.map(|t| if let Type::Arc(t) = t { &**t } else { t });
            let e = self.expr(a, want)?;
            return Ok(self.shared(e));
        }
        if f == "par" {
            return self.together(args, pos, want);
        }
        let one = |k: Math| Some((k, 1));
        let math = match f {
            "sin" => one(Math::Sin),
            "cos" => one(Math::Cos),
            "tan" => one(Math::Tan),
            "asin" => one(Math::Asin),
            "acos" => one(Math::Acos),
            "atan" => one(Math::Atan),
            "exp" => one(Math::Exp),
            "exp2" => one(Math::Exp2),
            "ln_1p" => one(Math::Ln1p),
            "log2" => one(Math::Log2),
            "exp_m1" => one(Math::ExpM1),
            "ln" => one(Math::Ln),
            "sqrt" => one(Math::Sqrt),
            "floor" => one(Math::Floor),
            "ceil" => one(Math::Ceil),
            "round" => one(Math::Round),
            "trunc" => one(Math::Trunc),
            "signum" => one(Math::Signum),
            "fract" => one(Math::Fract),
            "atan2" => Some((Math::Atan2, 2)),
            "powf" => Some((Math::Powf, 2)),
            "hypot" => Some((Math::Hypot, 2)),
            _ => None,
        };
        let count = |n: usize| -> R<()> {
            if args.len() == n {
                return Ok(());
            }
            Err(Fail::new(pos, "K036", format!("`{f}` is given {} argument(s)", args.len()), format!("it takes {n}"), "match the count"))
        };
        if let Some((m, n)) = math {
            count(n)?;
            // if the first one is f64, all are f64
            let mut t = want.filter(|t| **t == Type::F64).cloned().unwrap_or(Type::F32);
            let mut v = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let e = self.expr(a, Some(&t))?;
                if i == 0 {
                    t = if e.ty == Type::F64 && !matches!(m, Math::Signum | Math::Fract) { Type::F64 } else { Type::F32 };
                }
                v.push(self.fit(e, &t, a.pos)?);
            }
            return Ok(E::new(t, K::Math(m, v)));
        }
        let int = |k| E::new(Type::Int, k);
        if let Some(d) = Data::named(f) {
            count(1)?;
            return self.data(d, f, &args[0], pos, want);
        }
        Ok(match f {
            "map" | "set" if matches!(args, [Expr { kind: Kind::List(_) | Kind::Gather(..) | Kind::Name(_) | Kind::Call(..), .. }]) => {
                let (set, w) = (f == "set", want.filter(|t| matches!(t, Type::Map(..))));
                let e = self.expr(&args[0], w.map(|t| Type::List(Box::new(t.pair()))).as_ref())?;
                let t = match e.ty.item() {
                    Some(k) if set => Type::Map(Box::new(k.clone()), Box::new(Type::Unit)),
                    Some(Type::Tuple(v)) if v.len() == 2 && !set => Type::Map(Box::new(v[0].clone()), Box::new(v[1].clone())),
                    _ => return Err(Fail::new(args[0].pos, "K030", format!("{f}(..) is given {}", self.say(&e.ty)), if set { "it is made from a list of keys" } else { "it is made from a list of (key, value)" }, if set { "set([a, b]) or set([for x in xs { x }])" } else { "map([(k, v), ..]) or map([for x in xs { (key, value) }])" })),
                };
                if let Type::Map(k, _) = &t {
                    if !k.keyed(&self.c.shapes) {
                        return Err(no_key(args[0].pos, k, &self.c.shapes));
                    }
                }
                E::new(t, K::Map(Keyed::Of, vec![self.own(e)]))
            }
            "map" | "set" if args.is_empty() => match want {
                Some(t @ Type::Map(..)) => zero(t, &self.c.shapes),
                _ => return Err(Fail::new(pos, "K032", format!("what {f}() holds is not known"), "the type wanted here says it", if f == "set" { "var s: set<int> = set();" } else { "var m: map<str, int> = map();" })),
            },
            "get" => {
                let way = std::mem::take(&mut self.way);
                count(2)?;
                let a = self.expr(&args[0], None)?;
                if self.is_json(&a.ty) {
                    let i = self.expr(&args[1], None)?;
                    let f = if i.ty == Type::Str { "json_key" } else { "json_item" };
                    return self.call(f, args, false, pos, want);
                }
                // the way to the value is enough
                let lend = |v: &Type| way && !v.flat() && !matches!(v, Type::Ref(_)) || want.is_some_and(|w| matches!(w, Type::Opt(w) if matches!(&**w, Type::Ref(w) if **w == *v)));
                if let Type::Map(k, v) = a.ty.clone() {
                    let k2 = self.expr(&args[1], Some(&k))?;
                    let k2 = self.fit(k2, &k, args[1].pos)?;
                    let v = if lend(&v) { Box::new(Type::Ref(v)) } else { v };
                    return Ok(E::new(Type::Opt(v), K::Map(Keyed::Get, vec![a, k2])));
                }
                let Some(t) = a.ty.item().cloned() else { return self.wrong(args[0].pos, &a.ty, &Type::Map(Box::new(Type::Str), Box::new(Type::Int))) };
                let mut pre = Vec::new();
                let a = self.once(a, &mut pre);
                let i = self.expr(&args[1], Some(&Type::Int))?;
                let i = self.fit(i, &Type::Int, args[1].pos)?;
                let i = self.once(i, &mut pre);
                let yes = |op, a: E, b: E| E::new(Type::Bool, K::Bin(op, Box::new(a), Box::new(b), pos));
                let there = all_of(vec![yes(Op::Ge, i.clone(), int(K::I(0))), yes(Op::Lt, i.clone(), length(&a))], pos);
                let (way, x) = (lend(&t), E::new(t, K::At(Box::new(a), Box::new(i), pos)));
                let x = if way { lent(x, pos) } else { self.own(x) };
                let t2 = Type::Opt(Box::new(x.ty.clone()));
                wrap(pre, E::new(t2.clone(), K::If(Box::new(there), Box::new(E::new(t2.clone(), K::Some(Box::new(x)))), Box::new(E::new(t2, K::None)))))
            }
            "insert" | "or_insert" => {
                let a = self.lend(&args[0], None)?;
                let Type::Map(k, v) = a.ty.clone() else { return self.wrong(args[0].pos, &a.ty, &Type::Map(Box::new(Type::Str), Box::new(Type::Int))) };
                let set = *v == Type::Unit;
                count(if set { 2 } else { 3 })?;
                let mut all = vec![a];
                for (x, t) in args[1..].iter().zip([&k, &v]) {
                    let e = self.expr(x, Some(t))?;
                    let e = self.fit(e, t, x.pos)?;
                    all.push(self.own(e));
                }
                if set {
                    all.push(E::unit());
                }
                if f == "insert" { E::new(if set { Type::Bool } else { Type::Opt(v) }, K::Map(Keyed::Insert, all)) } else { E::new(Type::Unit, K::Map(Keyed::OrInsert, all)) }
            }
            "remove" => {
                count(2)?;
                let a = self.lend(&args[0], None)?;
                let Type::Map(k, v) = a.ty.clone() else { return self.wrong(args[0].pos, &a.ty, &Type::Map(Box::new(Type::Str), Box::new(Type::Int))) };
                let e = self.expr(&args[1], Some(&k))?;
                let e = self.fit(e, &k, args[1].pos)?;
                E::new(if *v == Type::Unit { Type::Bool } else { Type::Opt(v) }, K::Map(Keyed::Remove, vec![a, e]))
            }
            "contains" | "contains_key" => {
                count(2)?;
                let a = self.expr(&args[0], None)?;
                if a.ty == Type::Str {
                    return self.text(crate::text::named("contains").unwrap(), Some(a), args, pos);
                }
                if let Type::Map(k, _) = a.ty.clone() {
                    let e = self.expr(&args[1], Some(&k))?;
                    let e = self.fit(e, &k, args[1].pos)?;
                    return Ok(E::new(Type::Bool, K::Map(Keyed::Has, vec![a, e])));
                }
                let Some(t) = a.ty.item().cloned() else { return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32))) };
                let mut pre = Vec::new();
                let e = self.expr(&args[1], Some(&t))?;
                let e = self.fit(e, &t, args[1].pos)?;
                let mark = self.scope.len();
                for (n, e) in [("in!", a), ("this!", e)] {
                    self.bind(&Pat::Name(n.into()), false, e, pos, &mut pre)?;
                }
                let name = |n: &str| Expr { pos, kind: Kind::Name(n.into()) };
                let same = Expr { pos, kind: Kind::Bin(Op::Eq, Box::new(name("one!")), Box::new(name("this!"))) };
                let l = Loop { par: false, unroll: false, pat: Pat::Name("one!".into()), inout: false, over: Over::List(name("in!")), body: Block { stmts: Vec::new(), last: Some(Box::new(same)) } };
                let e = self.gather(Gather::Any, &l, pos, None)?;
                self.scope.truncate(mark);
                wrap(pre, e)
            }
            "clear" => {
                count(1)?;
                let a = self.lend(&args[0], None)?;
                if let Type::Map(..) = a.ty {
                    let none = zero(&a.ty, &self.c.shapes);
                    return Ok(E::new(Type::Unit, K::Block(None, vec![S::Set(a, none)], None)));
                }
                if !matches!(a.ty, Type::List(_) | Type::Str) {
                    return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32)));
                }
                E::new(Type::Unit, K::Truncate(Box::new(a), Box::new(int(K::I(0)))))
            }
            "to_string" => {
                count(1)?;
                return self.format("{}", &[(None, args[0].clone())], pos);
            }
            "parse" => {
                count(1)?;
                let into = want.and_then(|t| self.either(t)).filter(|t| t.1 == Type::Str).map(|t| self.say(&t.0)).filter(|t| crate::text::PARSED.contains(&t.as_str()));
                let Some(t) = into else {
                    return Err(Fail::new(pos, "K032", "parse does not know what to read", "the type wanted here says it: int, u8, u16, u32, i32, f32, f64 or bool, and reading may fail", "let x: f32! = parse(s); or, in a value that gives `T!`, let x: f32 = parse(s)?;"));
                };
                return self.text(crate::text::named(&format!("parse_{t}")).unwrap(), None, args, pos);
            }
            "ok_or" | "ok_or_else" | "map_err" => {
                count(2)?;
                let x = |kind| Expr { pos, kind };
                let call = |n: &str, e: Expr| Block { stmts: Vec::new(), last: Some(Box::new(x(Kind::Call(n.into(), vec![e], false)))) };
                let arm = |pat, body| Arm { pos, pat, guard: None, body };
                let one = |a: &str, n: Pat| Pat::Pick(pos, String::new(), a.into(), vec![("0".into(), n)], false);
                let got = || Pat::Name("got!".into());
                let give = call("Ok", x(Kind::Name("got!".into())));
                let arms = match (f, &args[1].kind) {
                    ("ok_or", _) => [arm(Pat::Some(Box::new(got())), give), arm(Pat::None, call("Err", args[1].clone()))],
                    ("ok_or_else", Kind::Lambda(p, e)) if p.is_empty() => [arm(Pat::Some(Box::new(got())), give), arm(Pat::None, call("Err", (**e).clone()))],
                    ("map_err", Kind::Lambda(p, e)) if p.len() == 1 => [arm(one("Ok", got()), give), arm(one("Err", Pat::Name(p[0].clone())), call("Err", (**e).clone()))],
                    _ => return Err(Fail::new(args[1].pos, "K030", format!("the second argument of {f} is a |x| expression"), "it says why there is no answer", if f == "map_err" { "map_err(r, |e| format!(\"no size: {e}\"))" } else { "ok_or(x, \"why\")" })),
                };
                // where nothing says what is wanted, the reason is a string, or what is written for ok_or
                let into = if want.is_none() {
                    let of = self.expr(&args[0], None)?.ty;
                    let t = if let Type::Opt(t) = &of { Some((**t).clone()) } else { self.either(&of).map(|t| t.0) };
                    let e = if f == "ok_or" { self.expr(&args[1], None)?.ty } else { Type::Str };
                    t.and_then(|t| self.tried(&t, Some(&e)))
                } else { None };
                return self.matched(&args[0], &arms, into.as_ref().or(want), pos);
            }
            "ok" | "is_ok" | "is_err" => {
                count(1)?;
                let into = if let Some(Type::Opt(t)) = want.filter(|_| f == "ok") { self.tried(t, None) } else { None };
                let a = self.expr(&args[0], into.as_ref())?;
                let Some((t, _)) = self.either(&a.ty) else {
                    return Err(Fail::new(pos, "K030", format!("{} did not come from something that can fail", self.say(&a.ty)), format!("`{f}` is only for T!"), "use it as it is"));
                };
                let mut pre = Vec::new();
                let a = self.once(a, &mut pre);
                let is = |n| E::new(Type::Bool, K::Bin(Op::Eq, Box::new(int(K::Field(Box::new(a.clone()), 0))), Box::new(int(K::I(n))), pos));
                let e = match f {
                    "is_ok" => is(0),
                    "is_err" => is(1),
                    _ => {
                        let o = Type::Opt(Box::new(t.clone()));
                        let x = self.own(E::new(t, K::Field(Box::new(a.clone()), 1)));
                        E::new(o.clone(), K::If(Box::new(is(0)), Box::new(E::new(o.clone(), K::Some(Box::new(x)))), Box::new(E::new(o, K::None))))
                    }
                };
                wrap(pre, e)
            }
            "Ok" | "Err" => {
                count(1)?;
                let Some(Type::Shape(i)) = want.filter(|t| matches!(t, Type::Shape(i) if self.c.shapes[*i].tried())) else {
                    return Err(Fail::new(pos, "K032", format!("the type of this {f}(..) is unknown"), "nothing before it says that `T!` is wanted here", "write the type: let x: T! = Ok(..); or `-> T!` for the value it leaves"));
                };
                let name = self.c.shapes[*i].name.clone();
                return self.pick(&name, f, &Fill::Tuple(args.to_vec()), pos);
            }
            "f32" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                return self.convert(a, &Type::F32, pos);
            }
            "f64" => {
                count(1)?;
                let a = self.expr(&args[0], if literal(&args[0]) { Some(&Type::F64) } else { None })?;
                return self.convert(a, &Type::F64, pos);
            }
            "int" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                return self.convert(a, &Type::Int, pos);
            }
            "u8" | "u16" | "u32" | "i32" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                return self.convert(a, &Type::Small(Small::named(f).unwrap()), pos);
            }
            "from_bits" => {
                count(1)?;
                let t = Type::Small(Small::U32);
                let a = self.expr(&args[0], Some(&t))?;
                let a = self.fit(a, &t, args[0].pos)?;
                E::new(Type::F32, K::Math(Math::FromBits, vec![a]))
            }
            "is_finite" => {
                count(1)?;
                let a = self.expr(&args[0], Some(&Type::F32))?;
                if matches!(a.ty, Type::V2 | Type::V3) {
                    let mut pre = Vec::new();
                    let a = self.once(a, &mut pre);
                    let e = (0..a.ty.parts()).map(|k| E::new(Type::Bool, K::Math(Math::Finite, vec![E::new(Type::F32, K::Comp(Box::new(a.clone()), k))]))).reduce(|x, y| E::new(Type::Bool, K::Bin(Op::And, Box::new(x), Box::new(y), pos))).unwrap();
                    return Ok(wrap(pre, e));
                }
                let a = if a.ty == Type::F64 { a } else { self.fit(a, &Type::F32, args[0].pos)? };
                E::new(Type::Bool, K::Math(Math::Finite, vec![a]))
            }
            "bit_and" | "bit_or" | "bit_xor" | "shl" | "shr" | "trailing_zeros" | "reverse_bits" => {
                let (m, n) = match f {
                    "bit_and" => (Math::BitAnd, 2),
                    "bit_or" => (Math::BitOr, 2),
                    "bit_xor" => (Math::BitXor, 2),
                    "shl" => (Math::Shl, 2),
                    "shr" => (Math::Shr, 2),
                    "trailing_zeros" => (Math::TrailingZeros, 1),
                    _ => (Math::ReverseBits, 1),
                };
                count(n)?;
                // the type of the first one that is not just a number. How far to shift can have any whole type
                let shift = matches!(m, Math::Shl | Math::Shr);
                let mut t = want.filter(|t| t.whole() && m != Math::TrailingZeros).cloned();
                let first = args[..if shift { 1 } else { n }].iter().position(|a| !literal(a));
                let mut known = None;
                if let Some(i) = first {
                    let e = self.expr(&args[i], t.as_ref().or(Some(&Type::Int)))?;
                    t = Some(e.ty.clone());
                    known = Some(e);
                }
                let t = t.unwrap_or(Type::Int);
                if !t.whole() {
                    return self.wrong(args[0].pos, &t, &Type::Int);
                }
                let mut v = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let t = if shift && i == 1 { &Type::Int } else { &t };
                    let e = if first == Some(i) { known.take().unwrap() } else { self.expr(a, Some(t))? };
                    v.push(if shift && i == 1 && e.ty.whole() { e } else { self.fit(e, t, a.pos)? });
                }
                E::new(if m == Math::TrailingZeros { Type::Int } else { t }, K::Math(m, v))
            }
            "bits" => {
                count(1)?;
                let a = self.expr(&args[0], Some(&Type::F32))?;
                let a = self.fit(a, &Type::F32, pos)?;
                int(K::Math(Math::FloatBits, vec![a]))
            }
            "powi" => {
                count(2)?;
                let a = self.expr(&args[0], Some(&Type::F32))?;
                let a = self.fit(a, &Type::F32, args[0].pos)?;
                let b = self.expr(&args[1], Some(&Type::Int))?;
                let b = self.fit(b, &Type::Int, args[1].pos)?;
                E::new(Type::F32, K::Math(Math::Powi, vec![a, b]))
            }
            "abs" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                let m = if a.ty.whole() { Math::IntAbs } else { Math::Abs };
                if !matches!(a.ty, Type::Int | Type::Small(Small::I32) | Type::F32 | Type::F64) {
                    return self.wrong(args[0].pos, &a.ty, &Type::F32);
                }
                E::new(a.ty.clone(), K::Math(m, vec![a]))
            }
            "min" | "max" | "rem_euclid" => {
                if args.len() == 1 {
                    return Err(Fail::new(pos, "K036", format!("`{f}` is given 1 argument"), "it picks between two values, or gathers with for", format!("{f}(for x in xs {{ x }})")));
                }
                count(2)?;
                let lit = matches!(args[0].kind, Kind::Int(_)) && !literal(&args[1]);
                let (mut a, mut b);
                if lit {
                    b = self.expr(&args[1], None)?;
                    a = self.expr(&args[0], Some(&b.ty.clone()))?;
                } else {
                    a = self.expr(&args[0], want.filter(|t| matches!(t, Type::F32 | Type::Small(_)) && (**t == Type::F32 || literal(&args[0]))))?;
                    b = self.expr(&args[1], Some(&a.ty.clone()))?;
                }
                if matches!(a.ty, Type::F32 | Type::F64) {
                    b = self.fit(b, &a.ty.clone(), args[1].pos)?;
                } else {
                    let t = b.ty.clone();
                    a = self.fit(a, &t, args[0].pos)?;
                }
                let i = a.ty.whole();
                if !i && a.ty != Type::F32 && (a.ty != Type::F64 || f == "rem_euclid") {
                    return self.wrong(args[0].pos, &a.ty, &Type::F32);
                }
                let m = match (f, i) {
                    ("min", false) => Math::Min,
                    ("max", false) => Math::Max,
                    ("min", true) => Math::IntMin,
                    ("max", true) => Math::IntMax,
                    (_, false) => Math::RemEuclid,
                    _ => Math::IntRemEuclid,
                };
                E::new(a.ty.clone(), K::Math(m, vec![a, b]))
            }
            "len" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                if matches!(a.ty, Type::V2 | Type::V3) {
                    return Err(Fail::new(pos, "K030", "len is the number of items in a list", "the length of a vector has another name", "use length(v)"));
                }
                if a.ty.item().is_none() && !matches!(a.ty, Type::Str | Type::Map(..)) {
                    return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32)));
                }
                length(&a)
            }
            "is_empty" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                if !matches!(a.ty, Type::List(_) | Type::Str | Type::Map(..)) {
                    return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32)));
                }
                E::new(Type::Bool, K::Bin(Op::Eq, Box::new(int(K::Len(Box::new(a)))), Box::new(int(K::I(0))), pos))
            }
            "last" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                let Some(t) = a.ty.item().cloned() else { return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32))) };
                let mut pre = Vec::new();
                let a = self.once(a, &mut pre);
                if let Type::Array(_, n) = a.ty {
                    return Ok(wrap(pre, E::new(t, K::At(Box::new(a), Box::new(int(K::I(n as i64 - 1))), pos))));
                }
                let n = int(K::Bin(Op::Sub, Box::new(int(K::Len(Box::new(a.clone())))), Box::new(int(K::I(1))), pos));
                wrap(pre, E::new(t, K::At(Box::new(a), Box::new(n), pos)))
            }
            "push" => {
                count(2)?;
                let a = self.lend(&args[0], None)?;
                if a.ty == Type::Str {
                    let b = self.expr(&args[1], Some(&Type::Str))?;
                    let b = self.fit(b, &Type::Str, args[1].pos)?;
                    return Ok(E::new(Type::Unit, K::Append(Box::new(a), Box::new(b))));
                }
                let Type::List(t) = a.ty.clone() else { return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32))) };
                let b = self.expr(&args[1], Some(&t))?;
                let b = self.fit(b, &t, args[1].pos)?;
                E::new(Type::Unit, K::Push(Box::new(a), Box::new(self.own(b))))
            }
            "append" | "extend" | "push_str" => {
                count(2)?;
                let a = self.lend(&args[0], None)?;
                let t = a.ty.clone();
                let b = self.expr(&args[1], Some(&t))?;
                let b = self.fit(b, &t, args[1].pos)?;
                if !matches!(t, Type::List(_) | Type::Str) {
                    return self.wrong(args[0].pos, &t, &Type::List(Box::new(Type::F32)));
                }
                E::new(Type::Unit, K::Append(Box::new(a), Box::new(self.own(b))))
            }
            "truncate" => {
                count(2)?;
                let a = self.lend(&args[0], None)?;
                if !matches!(a.ty, Type::List(_)) {
                    return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32)));
                }
                let b = self.expr(&args[1], Some(&Type::Int))?;
                let b = self.fit(b, &Type::Int, args[1].pos)?;
                E::new(Type::Unit, K::Truncate(Box::new(a), Box::new(b)))
            }
            "reverse" => {
                count(1)?;
                let a = self.lend(&args[0], None)?;
                E::new(Type::Unit, K::Reverse(Box::new(a)))
            }
            // sort_by(&mut xs, |x| key): smallest first. For largest first, use -number
            "sort_by" | "sort" => {
                let a = self.lend(&args[0], None)?;
                let Type::List(t) = a.ty.clone() else { return self.wrong(args[0].pos, &a.ty, &Type::List(Box::new(Type::F32))) };
                let keys = if f == "sort" {
                    count(1)?;
                    if !ordered(&t) {
                        return Err(Fail::new(pos, "K030", format!("no order is known for {}", self.say(&t)), "sort takes lists of numbers, strings and tuples of them", "sort_by(&mut xs, |x| number)"));
                    }
                    E::new(a.ty.clone(), K::Copy(Box::new(a.clone())))
                } else {
                    count(2)?;
                    let Kind::Lambda(p, body) = &args[1].kind else {
                        return Err(Fail::new(args[1].pos, "K030", "the second argument of sort_by is |x| key", "it says which number, string or tuple of them to order by", "sort_by(&mut xs, |x| x.at)"));
                    };
                    let l = Loop { par: false, unroll: false, pat: Pat::Name(p.first().cloned().unwrap_or_default()), inout: false, over: Over::List(if let Kind::Mut(x) = &args[0].kind { (**x).clone() } else { args[0].clone() }), body: Block { stmts: Vec::new(), last: Some(body.clone()) } };
                    let k = self.gather(Gather::List, &l, pos, None)?;
                    let Type::List(t) = &k.ty else { unreachable!() };
                    if !ordered(t) {
                        return self.wrong(body.pos, t, &Type::F32);
                    }
                    k
                };
                E::new(Type::Unit, K::SortBy(Box::new(a), Box::new(keys)))
            }
            "Some" => {
                count(1)?;
                let w = if let Some(Type::Opt(t)) = want { Some((**t).clone()) } else { None };
                let a = self.held(&args[0], w.as_ref())?;
                let a = if let Some(w) = &w { self.fit(a, w, args[0].pos)? } else { a };
                let a = self.own(a);
                E::new(Type::Opt(Box::new(a.ty.clone())), K::Some(Box::new(a)))
            }
            "is_some" | "is_none" | "unwrap" => {
                count(1)?;
                let into = want.filter(|t| f == "unwrap" && matches!(t, Type::Ref(_))).map(|t| Type::Opt(Box::new(t.clone())));
                let a = self.expr(&args[0], into.as_ref())?;
                if let (Some((t, why)), "unwrap") = (self.either(&a.ty), f) {
                    let mut pre = Vec::new();
                    let a = self.once(a, &mut pre);
                    let ok = E::new(Type::Bool, K::Bin(Op::Eq, Box::new(int(K::Field(Box::new(a.clone()), 0))), Box::new(int(K::I(0))), pos));
                    pre.push(S::Must(ok, vec![("Err".into(), E::new(why, K::Field(Box::new(a.clone()), 2)))], pos, None));
                    return Ok(wrap(pre, self.own(E::new(t, K::Field(Box::new(a), 1)))));
                }
                let Type::Opt(t) = a.ty.clone() else {
                    return Err(Fail::new(pos, "K030", format!("{} always has a value", self.say(&a.ty)), format!("`{f}` is only for a value that may be missing (T?)"), "use it as it is"));
                };
                match f {
                    "unwrap" => {
                        let mut pre = Vec::new();
                        let a = self.once(a, &mut pre);
                        wrap(pre, E::new(*t, K::Unwrap(Box::new(a), pos)))
                    }
                    "is_some" => E::new(Type::Bool, K::IsSome(Box::new(a))),
                    _ => E::new(Type::Bool, K::Not(Box::new(E::new(Type::Bool, K::IsSome(Box::new(a)))))),
                }
            }
            "clone" | "copy" | "to_vec" => {
                count(1)?;
                let a = self.expr(&args[0], None)?;
                self.own(a)
            }
            "rng" => {
                count(2)?;
                let a = self.expr(&args[0], Some(&Type::Int))?;
                let a = self.fit(a, &Type::Int, args[0].pos)?;
                let b = self.expr(&args[1], Some(&Type::Int))?;
                let b = self.fit(b, &Type::Int, args[1].pos)?;
                E::new(Type::Tuple(vec![Type::Int, Type::Int]), K::Rng(Box::new(a), Box::new(b)))
            }
            "rand" => {
                count(1)?;
                let a = self.lend(&args[0], Some(&Type::Tuple(vec![Type::Int, Type::Int])))?;
                E::new(Type::F32, K::Rand(Box::new(a)))
            }
            _ => match crate::text::named(f).filter(|_| !f.starts_with("parse_")) {
                Some(n) => return self.text(n, None, args, pos),
                None => return self.unknown(f, pos, true),
            },
        })
    }
    fn is_json(&self, t: &Type) -> bool {
        matches!(t, Type::Shape(i) if self.c.shapes[*i].json())
    }
    /// Whether this is a `Json`. Only a name, a field or an item can be told so cheaply
    fn loose(&mut self, a: &Expr) -> R<bool> {
        let a = if let Kind::Ref(a) = &a.kind { a } else { a };
        Ok(match &a.kind {
            Kind::Name(n) => match self.find(n) {
                Some(Bind::Local(i, _)) => self.is_json(&self.locals[i].ty) || matches!(&self.locals[i].ty, Type::Ref(t) if self.is_json(t)),
                None => self.c.index.get(n).is_some_and(|k| self.is_json(&self.c.sigs[*k].ret)),
                _ => false,
            },
            Kind::Dot(..) | Kind::At(..) | Kind::Call(..) => {
                let t = self.expr(a, None)?.ty;
                self.is_json(&t)
            }
            _ => false,
        })
    }
    /// `j["key"]` and `j[2]`: `Json::Null` where there is none
    fn json_at(&mut self, a: &Expr, i: &Expr, pos: Pos) -> R<E> {
        let t = self.expr(i, None)?.ty;
        if t != Type::Str && !t.whole() {
            return self.wrong(i.pos, &t, &Type::Str);
        }
        self.call(if t == Type::Str { "json_at_key" } else { "json_at_item" }, &[a.clone(), i.clone()], false, pos, None)
    }
    /// A value whose `Json` is known without looking at the shape of anything
    fn loosened(&mut self, x: &E, pos: Pos) -> R<Option<E>> {
        let shape = self.c.shapes[self.c.shape_ix["Json"]].clone();
        let i = self.c.shape_ix["Json"];
        if self.is_json(&x.ty) {
            return Ok(Some(self.own(x.clone())));
        }
        let (name, x) = match &x.ty {
            Type::Bool => ("Bool", x.clone()),
            Type::Str => ("Str", self.own(x.clone())),
            t if t.whole() => ("Int", self.convert(x.clone(), &Type::Int, pos)?),
            Type::F32 | Type::F64 => ("Num", self.convert(x.clone(), &Type::F64, pos)?),
            _ => return Ok(None),
        };
        let tag = shape.choice.iter().position(|a| a.name == name).unwrap();
        let all: Vec<E> = shape.fields.iter().enumerate().map(|(k, f)| if k == 0 { E::new(Type::Int, K::I(tag as i64)) } else if k == shape.choice[tag].fields.start { x.clone() } else { zero(&f.1, &self.c.shapes) }).collect();
        let how = vec![From::Given; all.len()];
        Ok(Some(self.number(E::new(Type::Shape(i), K::Shape(all, how)), pos)))
    }
    /// A `Json::Num` that JSON has no number for is null, as in serde_json
    fn number(&mut self, e: E, pos: Pos) -> E {
        let Type::Shape(i) = e.ty else { return e };
        let s = &self.c.shapes[i];
        let tag = |n: &str| s.choice.iter().position(|a| a.name == n).unwrap();
        let (num, null) = (tag("Num"), tag("Null"));
        let at = s.choice[num].fields.start;
        let K::Shape(mut v, how) = e.k else { return e };
        if !matches!(v[0].k, K::I(t) if t == num as i64) || matches!(v[at].k, K::D(x) if x.is_finite()) {
            return E::new(e.ty, K::Shape(v, how));
        }
        let mut pre = Vec::new();
        v[at] = self.once(v[at].clone(), &mut pre);
        let ok = E::new(Type::Bool, K::Math(Math::Finite, vec![v[at].clone()]));
        let mut none = zero(&e.ty, &self.c.shapes);
        if let K::Shape(v, _) = &mut none.k {
            v[0].k = K::I(null as i64);
        }
        let _ = pos;
        wrap(pre, E::new(e.ty.clone(), K::If(Box::new(ok), Box::new(E::new(e.ty, K::Shape(v, how))), Box::new(none))))
    }
    /// Something a string can do. `first` is the first argument, if it was looked at already
    fn text(&mut self, n: usize, mut first: Option<E>, args: &[Expr], pos: Pos) -> R<E> {
        let o = &crate::text::OPS[n];
        if o.act {
            self.may(o.name, pos)?;
        }
        let ty = |s: &str| {
            let one = |s: &str| match s {
                "str" => Type::Str,
                "int" => Type::Int,
                "bool" => Type::Bool,
                "f64" => Type::F64,
                "()" => Type::Unit,
                "(str, str)" => Type::Tuple(vec![Type::Str, Type::Str]),
                "[str]" => Type::List(Box::new(Type::Str)),
                "[u8]" => Type::List(Box::new(Type::Small(Small::U8))),
                s => Type::Shape(self.c.shape_ix[s]),
            };
            s.strip_suffix('?').map_or_else(|| one(s), |s| Type::Opt(Box::new(one(s))))
        };
        let (takes, gives): (Vec<Type>, Type) = (o.takes.iter().map(|t| ty(t)).collect(), ty(o.gives));
        if args.len() != takes.len() {
            return Err(Fail::new(pos, "K036", format!("`{}` is given {} argument(s)", o.name, args.len()), format!("it takes {}: {}", takes.len(), o.takes.join(", ")), "match the count"));
        }
        let mut v = Vec::new();
        for (a, t) in args.iter().zip(&takes) {
            let e = match first.take() { Some(e) => e, None => self.expr(a, Some(t))? };
            v.push(self.fit(e, t, a.pos)?);
        }
        Ok(E::new(gives, K::Text(n, v)))
    }
}

/// What a list can be sorted by. A tuple is ordered by its first part, then by the next
fn ordered(t: &Type) -> bool {
    match t {
        Type::Int | Type::Small(_) | Type::F32 | Type::F64 | Type::Str | Type::Bool => true,
        Type::Tuple(v) => v.iter().all(ordered),
        _ => false,
    }
}

/// What `std.kin` has for `Json`. A program may use these names for its own
const LOOSE: [&str; 13] = ["as_str", "as_f64", "as_i64", "as_int", "as_u64", "as_bool", "as_array", "as_object", "is_null", "is_string", "is_number", "is_array", "is_object"];

const BUILTIN: &[&str] = &[
    "to_json", "from_json", "as_str", "as_f64", "as_int", "as_bool", "as_array", "as_object", "is_null",
    "map", "set", "get", "insert", "or_insert", "remove", "contains", "keys", "values", "clear", "push_str", "to_string", "parse", "ok_or", "map_err", "ok", "is_ok", "is_err",
    "trim", "split", "split_whitespace", "split_once", "lines", "chars", "bytes", "find", "replace", "join", "starts_with", "ends_with", "strip_prefix", "strip_suffix", "from_utf8", "to_lowercase", "to_uppercase", "repeat",
    "read_json", "read_toml", "write_json", "write_json_pretty", "write_toml", "Ok", "Err",
    "sin", "cos", "tan", "asin", "acos", "atan", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log2", "sqrt", "floor", "ceil", "round", "trunc", "signum", "fract", "atan2", "powf", "powi", "hypot", "f32", "int", "is_finite", "abs", "min", "max", "rem_euclid", "f64", "u8", "u16", "u32", "i32", "from_bits", "bit_and", "bit_or", "bit_xor", "shl", "shr", "trailing_zeros", "reverse_bits",
    "len", "is_empty", "last", "push", "append", "truncate", "reverse", "sort_by", "sort", "is_some", "is_none", "unwrap", "rng", "rand", "any", "all", "sum", "count", "first", "par", "Arc::new",
];

fn wrap(pre: Vec<S>, e: E) -> E {
    if pre.is_empty() {
        return e;
    }
    let ty = e.ty.clone();
    if ty == Type::Unit {
        let mut pre = pre;
        pre.push(S::Expr(e));
        return E::new(ty, K::Block(None, pre, None));
    }
    E::new(ty, K::Block(None, pre, Some(Box::new(e))))
}

/// No place in the text
pub const NOWHERE: Pos = Pos { file: u16::MAX, at: 0 };

/// How many items a list or an array has
fn length(e: &E) -> E {
    E::new(Type::Int, if let Type::Array(_, n) = e.ty { K::I(n as i64) } else { K::Len(Box::new(e.clone())) })
}

/// Whether all of these hold, looked at in order
fn all_of(v: Vec<E>, pos: Pos) -> E {
    v.into_iter().reduce(|a, b| E::new(Type::Bool, K::Bin(Op::And, Box::new(a), Box::new(b), pos))).unwrap_or(E::new(Type::Bool, K::B(true)))
}

/// What a field of an alternative that is not chosen holds. It is the same everywhere, so two choices are equal when their alternatives are
fn zero(t: &Type, shapes: &[Shape]) -> E {
    let all = |v: Vec<&Type>| v.into_iter().map(|t| zero(t, shapes)).collect::<Vec<_>>();
    E::new(t.clone(), match t {
        Type::Unit | Type::Never => return E::unit(),
        Type::Bool => K::B(false),
        Type::Int | Type::Small(_) => K::I(0),
        Type::F32 => K::F(0.0),
        Type::F64 => K::D(0.0),
        Type::V2 | Type::V3 => K::Vec(vec![E::new(Type::F32, K::F(0.0)); t.parts()]),
        Type::Str => K::S(String::new()),
        // never read, so it borrows from nothing
        Type::Ref(t) => K::Lend(Box::new(zero(t, shapes)), NOWHERE),
        Type::Arc(t) => K::Share(Box::new(zero(t, shapes))),
        Type::List(_) => K::List(Vec::new()),
        Type::Map(..) => K::Map(Keyed::Of, vec![E::new(Type::List(Box::new(t.pair())), K::List(Vec::new()))]),
        Type::Opt(_) => K::None,
        Type::Array(t, n) => K::Fill(Box::new(zero(t, shapes)), Box::new(E::new(Type::Int, K::I(*n as i64)))),
        Type::Tuple(v) => K::Tuple(all(v.iter().collect())),
        Type::Shape(i) => {
            let v = all(shapes[*i].fields.iter().map(|f| &f.1).collect());
            let how = vec![From::Given; v.len()];
            K::Shape(v, how)
        }
    })
}

/// What a `&T` or an `Arc<T>` leads to
fn look(e: E) -> E {
    let (Type::Ref(t) | Type::Arc(t)) = &e.ty else { return e };
    let t = (**t).clone();
    look(match e.k {
        K::Lend(x, _) => *x,
        k => E::new(t, K::Deref(Box::new(E::new(e.ty, k)))),
    })
}
/// The way to `e`
fn lent(e: E, pos: Pos) -> E {
    match e.k {
        K::Deref(x) if matches!(x.ty, Type::Ref(_)) => *x,
        k => E::new(Type::Ref(Box::new(e.ty.clone())), K::Lend(Box::new(E::new(e.ty, k)), pos)),
    }
}

fn strip(e: E) -> E {
    match e.k {
        K::Block(None, s, Some(l)) if s.is_empty() => *l,
        _ => e,
    }
}

/// Whether this expression contains an exit to that label
fn leaves(e: &E, l: usize) -> bool {
    let mut hit = false;
    walk(e, &mut |s| hit |= matches!(s, S::Leave(k, _) if *k == l));
    hit
}

/// Every line in an expression
pub fn walk<'a>(e: &'a E, f: &mut impl FnMut(&'a S)) {
    each(e, &mut |x| {
        if let K::Block(_, v, _) = &x.k {
            v.iter().for_each(|s| stmts(s, f));
        }
    });
    fn stmts<'a>(s: &'a S, f: &mut impl FnMut(&'a S)) {
        f(s);
        match s {
            S::Range(_, _, _, b) | S::While(_, b) => b.iter().for_each(|s| stmts(s, f)),
            _ => {}
        }
    }
}

/// Whether an expression changes a value made outside it
fn changes(e: &E) -> bool {
    let (mut made, mut changed) = (HashSet::new(), Vec::new());
    walk(e, &mut |s| match s {
        S::Let(id, _) | S::Range(id, ..) => {
            made.insert(*id);
        }
        S::Set(a, _) => changed.push(a.root()),
        _ => {}
    });
    each(e, &mut |x| {
        changed.extend(x.changed().map(E::root));
    });
    changed.iter().any(|id| id.is_none_or(|id| !made.contains(&id)))
}

/// Whether these lines change something in this name
fn touches(v: &[S], id: Id) -> bool {
    let e = E::new(Type::Unit, K::Block(None, v.to_vec(), None));
    let mut hit = false;
    walk(&e, &mut |s| if let S::Set(a, _) = s { hit |= a.root() == Some(id) });
    each(&e, &mut |x| hit |= x.changed().is_some_and(|a| a.root() == Some(id)));
    hit
}

/// Whether there is a `break` (or `continue`, if `next`) that belongs to the loop around this
fn stops(e: &E, next: bool) -> bool {
    let stops = |e: &E| stops(e, next);
    let K::Block(_, v, l) = &e.k else {
        let mut any = false;
        crate::key::parts(e, &mut |x| any |= stops(x));
        return any;
    };
    l.iter().any(|e| stops(e)) || v.iter().any(|s| match s {
        S::Break => !next,
        S::Continue => next,
        S::Let(_, e) | S::Expr(e) | S::Must(e, ..) => stops(e),
        S::Set(a, b) | S::Range(_, a, b, _) => stops(a) || stops(b),
        S::Return(e) | S::Leave(_, e) => e.iter().any(stops),
        S::While(..) | S::Line(_) => false,
    })
}

/// Every expression in a line
pub fn each_in<'a>(s: &'a S, f: &mut impl FnMut(&'a E)) {
    match s {
        S::Let(_, e) | S::Expr(e) => each(e, f),
        S::Set(a, b) => {
            each(a, f);
            each(b, f);
        }
        S::Range(_, a, b, v) => {
            each(a, f);
            each(b, f);
            v.iter().for_each(|s| each_in(s, f));
        }
        S::While(a, v) => {
            each(a, f);
            v.iter().for_each(|s| each_in(s, f));
        }
        S::Return(e) | S::Leave(_, e) => e.iter().for_each(|e| each(e, f)),
        S::Must(e, v, ..) => {
            each(e, f);
            v.iter().for_each(|x| each(&x.1, f));
        }
        S::Break | S::Continue | S::Line(_) => {}
    }
}

/// Every expression in an expression, including those inside lines
pub fn each<'a>(e: &'a E, f: &mut impl FnMut(&'a E)) {
    f(e);
    match &e.k {
        K::F(_) | K::D(_) | K::I(_) | K::B(_) | K::S(_) | K::Local(_) | K::None => {}
        K::Field(a, _) | K::Comp(a, _) | K::Neg(a) | K::Not(a) | K::Mut(a) | K::Some(a) | K::IsSome(a) | K::Unwrap(a, _) | K::Len(a) | K::Reverse(a) | K::Copy(a) | K::Rand(a) | K::Lend(a, _) | K::Deref(a) | K::Share(a) => each(a, f),
        K::CompAt(a, b, _) | K::At(a, b, _) | K::Key(a, b, _) | K::Bin(_, a, b, _) | K::Fill(a, b) | K::Push(a, b) | K::Append(a, b) | K::Truncate(a, b) | K::SortBy(a, b) | K::Rng(a, b) => {
            each(a, f);
            each(b, f);
        }
        K::Slice(a, i, j, _) => {
            each(a, f);
            i.iter().chain(j).for_each(|e| each(e, f));
        }
        K::Math(_, v) | K::Call(_, v) | K::Shape(v, _) | K::Tuple(v) | K::Vec(v) | K::List(v) | K::Data(_, v) | K::Text(_, v) | K::Format(_, v) | K::Map(_, v) => v.iter().for_each(|e| each(e, f)),
        K::If(a, b, c) => {
            each(a, f);
            each(b, f);
            each(c, f);
        }
        K::Block(_, v, l) => {
            v.iter().for_each(|s| each_in(s, f));
            l.iter().for_each(|e| each(e, f));
        }
    }
}
